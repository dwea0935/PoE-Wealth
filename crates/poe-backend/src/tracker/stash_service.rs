//! Stash tab sync, economy snapshot lifecycle, SQLite compaction, and price-spike resolution.

use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crate::config::save_config;
use crate::db::{PriceSpikeGuardRow, WealthDb};
use crate::poe_api::{NormalizedItem, PoeApiClient, StashTabMeta, SYNC_CANCELLED_ERR};
use crate::pricing::format_chaos_or_div;

use super::character_service::reload_gear_events_state;
use super::goals_service::check_and_fire_goal_notifications;
use super::valuation::{
    auto_repair_historical_ceiling_spikes, build_raw_economy_baseline_guarded,
    collect_snapshot_filtered_spikes, diff_economy_price_changes, diff_economy_snapshots,
    is_legacy_baseline, raw_baseline_identity_and_label, recompute_session_from_snapshots,
    recompute_valuation, sync_price_spike_guards_for_stash,
};
use super::{
    EconomySnapshot, NetWorthPoint, SnapshotArchiveLru, SyncProgress, TrackerCommand,
    TrackerHandle, TrackerRuntime, TrackerState, MAX_LOADED_SNAPSHOT_HEADERS,
};

pub(super) fn refresh_snapshots_state_from_db(g: &mut TrackerState, db: &WealthDb) {
    let snaps = db
        .load_economy_snapshots(&g.config.league, MAX_LOADED_SNAPSHOT_HEADERS)
        .unwrap_or_default();
    let nw: Vec<NetWorthPoint> = snaps
        .iter()
        .map(EconomySnapshot::to_net_worth_point)
        .collect();
    g.snapshots = Arc::new(snaps);
    g.snapshots_gen = g.snapshots_gen.wrapping_add(1);
    g.net_worth_history = Arc::new(nw);
    g.archived_detail_cache = Arc::new(SnapshotArchiveLru::default());
    g.filtered_spikes_by_snapshot = Arc::new(
        db.load_filtered_spikes_for_league(&g.config.league)
            .unwrap_or_default(),
    );
    if g.snapshots.is_empty() {
        g.session_baseline_chaos = g.total_chaos;
        g.session_profit_chaos = 0.0;
        g.hourly_rate_chaos = 0.0;
    } else {
        recompute_session_from_snapshots(g);
    }
}

pub(super) fn reload_valuation_from_db(g: &mut TrackerState, db: &WealthDb) -> Vec<NormalizedItem> {
    // Valuate strictly the user-selected (checked) stash tabs so Overview, Stash,
    // and Snapshots all reflect the exact queried stash set (zero character inventory calls).
    g.tab_item_counts = Arc::new(
        db.load_tab_item_counts(&g.config.league)
            .unwrap_or_default(),
    );
    let allowed: HashSet<String> = g.config.tracked_tab_ids.iter().cloned().collect();
    let stash = db
        .load_stash_items_for_tabs(&g.config.league, Some(&allowed))
        .unwrap_or_default();
    let _ = auto_repair_historical_ceiling_spikes(g, db, &stash);
    let existing_base = db
        .load_snapshot_baseline(&g.config.league)
        .unwrap_or_default();
    let dirty_guards = sync_price_spike_guards_for_stash(g, &stash, Some(&existing_base));
    let _ = db.upsert_price_spike_guards(&g.config.league, &dirty_guards);
    recompute_valuation(g, &stash);
    if !stash.is_empty()
        && g.prices.total_entries > 0
        && (existing_base.is_empty() || is_legacy_baseline(&existing_base))
    {
        let _ = db.replace_snapshot_baseline(
            &g.config.league,
            &build_raw_economy_baseline_guarded(&stash, &g.prices, &g.price_spike_guards),
        );
    }
    check_and_fire_goal_notifications(g, db);
    stash
}


pub(super) async fn refresh_tracked_stash_flow(
    handle: &TrackerHandle,
    api: &PoeApiClient,
    db: &WealthDb,
    poesessid: &str,
    is_auto: bool,
) {
    let start_epoch = handle.current_epoch();
    let (cfg, probe_index, pre_sync_baseline) = {
        let g = handle.state.lock();
        let cfg = g.config.clone();
        let selected: HashSet<&str> = cfg.tracked_tab_ids.iter().map(String::as_str).collect();
        let probe_index = g
            .stash_tabs
            .iter()
            .find(|t| !t.hidden && selected.contains(t.id.as_str()))
            .map(|t| t.index)
            .unwrap_or(0);
        let stored = db.load_snapshot_baseline(&cfg.league).unwrap_or_default();
        let baseline = if stored.is_empty() || is_legacy_baseline(&stored) {
            let allowed: HashSet<String> = cfg.tracked_tab_ids.iter().cloned().collect();
            let raw_stash = db
                .load_stash_items_for_tabs(&cfg.league, Some(&allowed))
                .unwrap_or_default();
            build_raw_economy_baseline_guarded(&raw_stash, &g.prices, &g.price_spike_guards)
        } else {
            stored
        };
        (cfg, probe_index, baseline)
    };
    if cfg.tracked_tab_ids.is_empty() {
        let mut g = handle.state.lock();
        g.status_banner =
            "No stash tabs checked. Select the tabs you want to query in Stash.".to_string();
        drop(g);
        set_sync_status(handle, None, None);
        return;
    }
    let cancel = handle.sync_cancel.as_ref();
    set_sync_status(
        handle,
        Some(format!(
            "Syncing 1/{} checked stash tabs...",
            cfg.tracked_tab_ids.len()
        )),
        Some(SyncProgress {
            completed: 0,
            total: cfg.tracked_tab_ids.len(),
        }),
    );

    // Fetch the FIRST checked tab with `include_tabs=true` so syncing K checked tabs costs
    // strictly K HTTP requests (zero wasted query on tab 0 when tab 0 is unchecked!).
    let (tabs, probe_items) = match api
        .fetch_stash_tab_cancellable(
            &cfg.account_name,
            &cfg.league,
            &cfg.realm,
            probe_index,
            None,
            true,
            poesessid,
            Some(cancel),
        )
        .await
    {
        Ok(res) => {
            if handle.current_epoch() != start_epoch {
                set_sync_status(handle, None, None);
                return;
            }
            res
        }
        Err(err) => {
            if handle.current_epoch() != start_epoch {
                set_sync_status(handle, None, None);
                return;
            }
            let msg = format!("{err:#}");
            let mut g = handle.state.lock();
            g.quota = api.limiter().snapshot();
            if msg.contains(SYNC_CANCELLED_ERR) {
                g.status_banner = "Stash sync cancelled.".to_string();
            } else {
                g.last_error = Some(msg);
            }
            drop(g);
            set_sync_status(handle, None, None);
            return;
        }
    };

    let _ = db.replace_stash_tabs(&cfg.league, &tabs);

    let targets: Vec<StashTabMeta> = {
        let mut g = handle.state.lock();
        g.quota = api.limiter().snapshot();
        let selected: HashSet<&str> = g
            .config
            .tracked_tab_ids
            .iter()
            .map(String::as_str)
            .collect();
        let matched: Vec<StashTabMeta> = tabs
            .iter()
            .filter(|t| {
                !t.hidden
                    && !t.tab_type.eq_ignore_ascii_case("Folder")
                    && selected.contains(t.id.as_str())
            })
            .cloned()
            .collect();
        g.stash_tabs = Arc::new(tabs);
        matched
    };

    let total_targets = targets.len();
    if total_targets == 0 {
        let mut g = handle.state.lock();
        g.status_banner =
            "No stash tabs checked. Select the tabs you want to query in Stash.".to_string();
        drop(g);
        set_sync_status(handle, None, None);
        return;
    }

    let mut synced_tabs = 0usize;
    let mut cancelled = false;
    let mut live_counts = db.load_tab_item_counts(&cfg.league).unwrap_or_default();
    let allowed_set: HashSet<String> = targets.iter().map(|t| t.id.clone()).collect();
    let mut tabs_cache: HashMap<String, Vec<NormalizedItem>> =
        HashMap::with_capacity(total_targets);
    for it in db
        .load_stash_items_for_tabs(&cfg.league, Some(&allowed_set))
        .unwrap_or_default()
    {
        tabs_cache.entry(it.tab_id.clone()).or_default().push(it);
    }
    fn flatten_cached_tabs<'a>(
        targets: &[StashTabMeta],
        cache: &'a HashMap<String, Vec<NormalizedItem>>,
    ) -> Vec<&'a NormalizedItem> {
        let total_len: usize = cache.values().map(Vec::len).sum();
        let mut flat = Vec::with_capacity(total_len);
        for t in targets {
            if let Some(v) = cache.get(&t.id) {
                flat.extend(v.iter());
            }
        }
        flat
    }
    let mut last_intermediate_eval = std::time::Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(std::time::Instant::now);

    for (idx, tab) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        if tab.index == probe_index {
            let _ = db.upsert_tab_items(&cfg.league, &tab.id, &probe_items);
            live_counts.insert(tab.id.clone(), probe_items.len());
            tabs_cache.insert(tab.id.clone(), probe_items.clone());
            synced_tabs += 1;
            let should_eval = synced_tabs == 1
                || last_intermediate_eval.elapsed() >= Duration::from_millis(350);
            {
                let mut g = handle.state.lock();
                g.quota = api.limiter().snapshot();
                g.tab_item_counts = Arc::new(live_counts.clone());
                if should_eval {
                    let flat = flatten_cached_tabs(&targets, &tabs_cache);
                    let dirty_guards =
                        sync_price_spike_guards_for_stash(&mut g, &flat, Some(&pre_sync_baseline));
                    let _ = db.upsert_price_spike_guards(&cfg.league, &dirty_guards);
                    recompute_valuation(&mut g, &flat);
                    check_and_fire_goal_notifications(&mut g, db);
                    last_intermediate_eval = std::time::Instant::now();
                }
                g.sync_progress = Some(SyncProgress {
                    completed: synced_tabs,
                    total: total_targets,
                });
                g.busy_message = Some(format!(
                    "Synced tab {}/{}: \"{}\"",
                    synced_tabs, total_targets, tab.name
                ));
            }
            handle.request_repaint();
            continue;
        }

        set_sync_status(
            handle,
            Some(format!(
                "Syncing tab {}/{}: \"{}\"",
                idx + 1,
                total_targets,
                tab.name
            )),
            Some(SyncProgress {
                completed: synced_tabs,
                total: total_targets,
            }),
        );

        match api
            .fetch_stash_tab_cancellable(
                &cfg.account_name,
                &cfg.league,
                &cfg.realm,
                tab.index,
                Some(&tab.name),
                false,
                poesessid,
                Some(cancel),
            )
            .await
        {
            Ok((_, items)) => {
                if handle.current_epoch() != start_epoch {
                    set_sync_status(handle, None, None);
                    return;
                }
                // Commit each tab immediately to SQLite and update in-memory valuation with zero deep clones!
                let _ = db.upsert_tab_items(&cfg.league, &tab.id, &items);
                live_counts.insert(tab.id.clone(), items.len());
                tabs_cache.insert(tab.id.clone(), items);
                synced_tabs += 1;
                let should_eval = synced_tabs == 1
                    || last_intermediate_eval.elapsed() >= Duration::from_millis(350);
                {
                    let mut g = handle.state.lock();
                    g.quota = api.limiter().snapshot();
                    g.last_error = None;
                    g.tab_item_counts = Arc::new(live_counts.clone());
                    if should_eval {
                        let flat = flatten_cached_tabs(&targets, &tabs_cache);
                        let dirty_guards = sync_price_spike_guards_for_stash(
                            &mut g,
                            &flat,
                            Some(&pre_sync_baseline),
                        );
                        let _ = db.upsert_price_spike_guards(&cfg.league, &dirty_guards);
                        recompute_valuation(&mut g, &flat);
                        check_and_fire_goal_notifications(&mut g, db);
                        last_intermediate_eval = std::time::Instant::now();
                    }
                    g.sync_progress = Some(SyncProgress {
                        completed: synced_tabs,
                        total: total_targets,
                    });
                }
                handle.request_repaint();
            }
            Err(err) => {
                if handle.current_epoch() != start_epoch {
                    set_sync_status(handle, None, None);
                    return;
                }
                let msg = format!("{err:#}");
                if msg.contains(SYNC_CANCELLED_ERR) {
                    cancelled = true;
                    break;
                }
                let mut g = handle.state.lock();
                g.quota = api.limiter().snapshot();
                g.last_error = Some(format!("Tab \"{}\" failed: {msg}", tab.name));
                drop(g);
                set_sync_status(handle, None, None);
                return;
            }
        }
    }

    if handle.current_epoch() != start_epoch {
        set_sync_status(handle, None, None);
        return;
    }

    if synced_tabs > 0 && cancelled {
        // Partial cancelled sync: keep the tabs already persisted to `stash_items` and live UI,
        // without recording a half-synced snapshot or mutating `snapshot_baseline_items` / queued gear!
        let flat = flatten_cached_tabs(&targets, &tabs_cache);
        let mut g = handle.state.lock();
        g.quota = api.limiter().snapshot();
        g.last_stash_sync = Some(Utc::now());
        g.last_error = None;
        g.tab_item_counts = Arc::new(live_counts);
        let dirty_guards =
            sync_price_spike_guards_for_stash(&mut g, &flat, Some(&pre_sync_baseline));
        let _ = db.upsert_price_spike_guards(&cfg.league, &dirty_guards);
        recompute_valuation(&mut g, &flat);
        check_and_fire_goal_notifications(&mut g, db);
        g.status_banner = format!(
            "Snapshot paused at {synced_tabs}/{total_targets} tabs ({synced_tabs} tabs saved)"
        );
    } else if synced_tabs > 0 {
        let now = Utc::now();
        let prev_baseline = pre_sync_baseline;
        let curr_raw_stash = flatten_cached_tabs(&targets, &tabs_cache);

        let (
            curr_baseline,
            snap_candidate,
            filtered_spikes,
            skip_idle_auto,
            db_path_buf,
            committed_char_queued,
            committed_gear_events,
        ) = {
            let mut g = handle.state.lock();
            g.quota = api.limiter().snapshot();
            g.last_stash_sync = Some(now);
            g.last_error = None;
            g.tab_item_counts = Arc::new(live_counts);
            let dirty_guards =
                sync_price_spike_guards_for_stash(&mut g, &curr_raw_stash, Some(&prev_baseline));
            let _ = db.upsert_price_spike_guards(&cfg.league, &dirty_guards);
            recompute_valuation(&mut g, &curr_raw_stash);
            check_and_fire_goal_notifications(&mut g, db);

            // Build current baseline directly from the synced raw stash stacks (never price-filtered!)
            // while enforcing unconfirmed spike quarantine (`safe_unit_chaos`) so neither `Divine/hr`
            // (`Item Flow`) nor `EconomySnapshot` SQLite history ever records unconfirmed spikes!
            let curr_base = build_raw_economy_baseline_guarded(
                &curr_raw_stash,
                &g.prices,
                &g.price_spike_guards,
            );
            let (deltas, price_deltas) = if prev_baseline.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                (
                    diff_economy_snapshots(&prev_baseline, &curr_base, g.config.min_item_chaos),
                    diff_economy_price_changes(&prev_baseline, &curr_base, g.config.min_item_chaos),
                )
            };

            let prev_snap = g.snapshots.last();
            let (duration_secs, delta_chaos) = match prev_snap {
                Some(p) => (
                    now.signed_duration_since(p.timestamp).num_seconds().max(0) as u64,
                    g.total_chaos - p.total_chaos,
                ),
                None => (0, 0.0),
            };

            // Snapshot the active character's latest synced build valuation (Gear + Gems) from SQLite/live
            // state strictly separately from Stash wealth, comparing build delta strictly against the last
            // snapshot recorded on that same character so switching characters never fakes a build loss!
            let build_character = cfg.character_name.trim().to_string();
            let build_bd = db.compute_character_build_breakdown(&cfg.league, &build_character);
            let build_chaos = build_bd.total_chaos();
            let prev_same_char_build = if !build_character.is_empty() {
                g.snapshots
                    .iter()
                    .rev()
                    .find(|p| p.build_character.eq_ignore_ascii_case(&build_character))
                    .map(|p| p.build_chaos)
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let build_delta_chaos = if prev_same_char_build > 0.0 && build_chaos > 0.0 {
                build_chaos - prev_same_char_build
            } else {
                0.0
            };
            let queued_ev_cnt = db.count_queued_character_gear_events(&cfg.league);
            let has_queued_char = queued_ev_cnt > 0 || g.char_snapshot_queued;

            // Avoid flooding the DB with duplicate zero-change rows when AFK overnight:
            // skip an automatic snapshot if nothing changed and the previous snapshot was < 60m ago.
            let skip_idle = is_auto
                && !has_queued_char
                && deltas.is_empty()
                && delta_chaos.abs() < 1.0
                && prev_snap.is_some_and(|p| {
                    p.deltas.is_empty() && now.signed_duration_since(p.timestamp).num_minutes() < 60
                });

            let snap = EconomySnapshot {
                id: 0,
                timestamp: now,
                duration_secs,
                total_chaos: g.total_chaos,
                delta_chaos,
                divine_chaos: g.divine_chaos(),
                stash_chaos: g.stash_chaos,
                backpack_chaos: g.backpack_chaos,
                item_count: g.items.len(),
                trigger_kind: if is_auto { "auto" } else { "manual" }.to_string(),
                archive_tier: 0,
                flow_count: deltas.len().min(120),
                price_count: price_deltas.len().min(120),
                deltas,
                price_deltas,
                build_character,
                build_chaos,
                build_delta_chaos,
                gear_chaos: build_bd.gear_chaos,
                gems_chaos: build_bd.gems_chaos,
                gear_events: Vec::new(),
            };
            let snap_spikes = collect_snapshot_filtered_spikes(
                &curr_raw_stash,
                &g.prices,
                &g.price_spike_guards,
                g.divine_chaos(),
            );
            (
                curr_base,
                snap,
                snap_spikes,
                skip_idle,
                PathBuf::from(&g.db_path),
                has_queued_char,
                queued_ev_cnt,
            )
        };

        if !cancelled {
            let _ = db.replace_snapshot_baseline(&cfg.league, &curr_baseline);
        }

        if !skip_idle_auto {
            if let Ok(snap_id) = db.insert_economy_snapshot(&cfg.league, &snap_candidate) {
                let _ = db.save_snapshot_filtered_spikes(snap_id, &filtered_spikes);
            }
        }

        let stats = db
            .maintain_snapshots(&cfg.league, now, Some(&db_path_buf), false)
            .unwrap_or_else(|_| db.db_stats(&cfg.league, Some(&db_path_buf)));
        let reloaded = db
            .load_economy_snapshots(&cfg.league, MAX_LOADED_SNAPSHOT_HEADERS)
            .unwrap_or_default();
        let reloaded_spikes = db
            .load_filtered_spikes_for_league(&cfg.league)
            .unwrap_or_default();

        let mut g = handle.state.lock();
        g.snapshots = Arc::new(reloaded);
        g.filtered_spikes_by_snapshot = Arc::new(reloaded_spikes);
        reload_gear_events_state(&mut g, db, &cfg.league);
        if !skip_idle_auto {
            g.char_snapshot_queued = g.queued_gear_snapshot_events > 0;
        }
        recompute_session_from_snapshots(&mut g);
        g.db_stats = stats;
        g.status_banner = if cancelled {
            format!(
                "Snapshot paused at {synced_tabs}/{total_targets} tabs ({synced_tabs} tabs saved)"
            )
        } else if skip_idle_auto {
            format!("Auto-snapshot checked {synced_tabs}/{total_targets} tabs (no economy changes)")
        } else {
            let sign = if snap_candidate.delta_chaos >= 0.0 {
                "+"
            } else {
                ""
            };
            let build_suffix = if committed_gear_events > 0 {
                format!(" · {committed_gear_events} build upgrade(s) committed")
            } else if committed_char_queued {
                " · character build snapshot committed".to_string()
            } else {
                String::new()
            };
            format!(
                "Snapshot saved ({synced_tabs}/{total_targets} tabs, {sign}{}, {} changes{build_suffix})",
                format_chaos_or_div(snap_candidate.delta_chaos, snap_candidate.divine_chaos),
                snap_candidate.deltas.len()
            )
        };
    } else {
        let mut g = handle.state.lock();
        g.status_banner = "Snapshot cancelled.".to_string();
    }
    set_sync_status(handle, None, None);
}


pub(super) fn set_busy(handle: &TrackerHandle, msg: Option<String>) {
    handle.state.lock().busy_message = msg;
    handle.request_repaint();
}

pub(super) fn set_sync_status(handle: &TrackerHandle, msg: Option<String>, progress: Option<SyncProgress>) {
    let mut g = handle.state.lock();
    g.busy_message = msg;
    g.sync_progress = progress;
    drop(g);
    handle.request_repaint();
}


impl TrackerRuntime {
    pub(super) async fn handle_stash_command(&mut self, cmd: TrackerCommand) {
        match cmd {
        TrackerCommand::FetchStashTabList => {
            let cfg = self.handle.state.lock().config.clone();
            set_busy(&self.handle, Some("Fetching stash tab list (1 request)...".to_string()));
            match self.api
                .fetch_stash_tab(&cfg.account_name, &cfg.league, &cfg.realm, 0, None, true, &self.poesessid)
                .await
            {
                Ok((tabs, _first_items)) => {
                    // Only persist tab metadata on discovery — never pre-populate tab 0's
                    // items before the user selects tabs and runs Sync Stash!
                    let _ = self.db.replace_stash_tabs(&cfg.league, &tabs);
                    let mut g = self.handle.state.lock();
                    g.quota = self.api.limiter().snapshot();
                    let playable_tabs: Vec<&StashTabMeta> = tabs
                        .iter()
                        .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
                        .collect();
                    let valid_ids: HashSet<&str> =
                        playable_tabs.iter().map(|t| t.id.as_str()).collect();
                    // Drop stale IDs from other accounts/leagues, and NEVER auto-check all tabs
                    // on account attach so zero wasted tab queries are sent before user selection!
                    let prev_len = g.config.tracked_tab_ids.len();
                    g.config
                        .tracked_tab_ids
                        .retain(|id| valid_ids.contains(id.as_str()));
                    if g.config.tracked_tab_ids.len() != prev_len {
                        let _ = save_config(&g.config);
                    }
                    g.status_banner = if g.config.tracked_tab_ids.is_empty() {
                        format!(
                            "Loaded {} stash tabs in {} (all unchecked). Select tabs to query in Stash.",
                            playable_tabs.len(),
                            g.config.league
                        )
                    } else {
                        format!(
                            "Loaded {} stash tabs in {} ({} selected to query).",
                            playable_tabs.len(),
                            g.config.league,
                            g.config.tracked_tab_ids.len()
                        )
                    };
                    g.stash_tabs = Arc::new(tabs);
                    g.last_error = None;
                    reload_valuation_from_db(&mut g, &self.db);
                }
                Err(err) => {
                    let mut g = self.handle.state.lock();
                    g.quota = self.api.limiter().snapshot();
                    g.last_error = Some(format!("{err:#}"));
                }
            }
            if !self.handle.is_stash_sync_running() {
                set_busy(&self.handle, None);
            }
        }
        TrackerCommand::RefreshTrackedStash | TrackerCommand::TakeAutoSnapshot => {
            let is_auto = matches!(cmd, TrackerCommand::TakeAutoSnapshot);
            if self.handle
                .sync_running
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            self.mins_since_auto_stash = 0;
            self.handle.sync_cancel.store(false, Ordering::Relaxed);
            let h = self.handle.clone();
            let api_c = self.api.clone();
            let db_c = self.db.clone();
            let sess_c = self.poesessid.clone();
            tokio::spawn(async move {
                refresh_tracked_stash_flow(&h, &api_c, &db_c, &sess_c, is_auto).await;
                h.sync_running.store(false, Ordering::SeqCst);
                let mut g = h.state.lock();
                let mins = g.config.auto_snapshot_mins;
                g.next_auto_snapshot_at = (mins > 0)
                    .then(|| Utc::now() + chrono::Duration::minutes(mins as i64));
                drop(g);
                h.request_repaint();
            });
        }
        TrackerCommand::DeleteSnapshot(snap_id) => {
            let _ = self.db.delete_economy_snapshot(snap_id);
            let mut g = self.handle.state.lock();
            let league = g.config.league.clone();
            let db_p = PathBuf::from(&g.db_path);
            g.snapshots = Arc::new(
                self.db.load_economy_snapshots(&league, MAX_LOADED_SNAPSHOT_HEADERS)
                    .unwrap_or_default(),
            );
            Arc::make_mut(&mut g.archived_detail_cache).remove(snap_id);
            reload_gear_events_state(&mut g, &self.db, &league);
            recompute_session_from_snapshots(&mut g);
            g.db_stats = self.db.db_stats(&league, Some(&db_p));
            g.status_banner = "Deleted snapshot from SQLite history.".to_string();
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::CompactDatabase => {
            if self.compact_running
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            let (league, db_p) = {
                let mut g = self.handle.state.lock();
                g.status_banner = "Compacting SQLite database...".to_string();
                (g.config.league.clone(), PathBuf::from(&g.db_path))
            };
            self.handle.request_repaint();
            let db_c = self.db.clone();
            let h_c = self.handle.clone();
            let flag = Arc::clone(&self.compact_running);
            tokio::spawn(async move {
                let lg_bg = league.clone();
                let db_bg = db_c.clone();
                let res = tokio::task::spawn_blocking(move || {
                    let stats =
                        db_bg.maintain_snapshots(&lg_bg, Utc::now(), Some(&db_p), true)?;
                    let snaps = db_bg
                        .load_economy_snapshots(&lg_bg, MAX_LOADED_SNAPSHOT_HEADERS)
                        .unwrap_or_default();
                    Ok::<_, anyhow::Error>((stats, snaps))
                })
                .await;
                match res {
                    Ok(Ok((stats, snaps))) => {
                        let mut g = h_c.state.lock();
                        if g.config.league == league {
                            g.snapshots = Arc::new(snaps);
                            g.snapshots_gen = g.snapshots_gen.wrapping_add(1);
                            recompute_session_from_snapshots(&mut g);
                        }
                        let hot_mb = stats.hot_size_bytes as f64 / (1024.0 * 1024.0);
                        let arch_mb =
                            stats.archive_size_bytes as f64 / (1024.0 * 1024.0);
                        g.status_banner = format!(
                            "Compacted SQLite DB (Hot: {hot_mb:.2} MB, Archives: {arch_mb:.2} MB | {} total / {} archived snapshots; promoted {}).",
                            stats.total_snapshots,
                            stats.archived_snapshots,
                            stats.promoted_snapshots,
                        );
                        g.db_stats = stats;
                    }
                    Ok(Err(err)) => {
                        h_c.state.lock().last_error =
                            Some(format!("DB compaction error: {err}"));
                    }
                    Err(err) => {
                        h_c.state.lock().last_error =
                            Some(format!("DB compaction worker error: {err}"));
                    }
                }
                flag.store(false, Ordering::SeqCst);
                h_c.request_repaint();
            });
        }
        TrackerCommand::RequestArchivedSnapshotDetails { req_seq, requests } => {
            // Drop immediately if a newer click/scroll request already superseded this one
            if req_seq < self.handle.archive_req_seq.load(Ordering::Acquire) {
                return;
            }
            let needed: Vec<(i64, u8)> = {
                let g = self.handle.state.lock();
                requests
                    .into_iter()
                    .filter(|(sid, _)| !g.archived_detail_cache.contains(*sid))
                    .take(8)
                    .collect()
            };
            if needed.is_empty() {
                return;
            }
            let db_cl = self.db.clone();
            let h_cl = self.handle.clone();
            let epoch = self.handle.current_epoch();
            tokio::task::spawn_blocking(move || {
                if req_seq < h_cl.archive_req_seq.load(Ordering::Acquire) {
                    return;
                }
                if let Ok(loaded) = db_cl.load_archived_snapshot_payloads(&needed) {
                    if !loaded.is_empty()
                        && req_seq == h_cl.archive_req_seq.load(Ordering::Acquire)
                    {
                        h_cl.send(TrackerCommand::ArchivedSnapshotDetailsLoaded {
                            req_seq,
                            epoch,
                            loaded,
                        });
                    }
                }
            });
        }
        TrackerCommand::ArchivedSnapshotDetailsLoaded {
            req_seq,
            epoch,
            loaded,
        } => {
            if epoch != self.handle.current_epoch()
                || req_seq < self.handle.archive_req_seq.load(Ordering::Acquire)
            {
                return;
            }
            {
                let mut g = self.handle.state.lock();
                let cache = Arc::make_mut(&mut g.archived_detail_cache);
                for (sid, payload) in loaded {
                    cache.insert(sid, Arc::new(payload));
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::ResetSession => {
            let mut g = self.handle.state.lock();
            g.session_started_at = Utc::now();
            g.session_baseline_chaos = g
                .snapshots
                .last()
                .map(|s| s.total_chaos)
                .unwrap_or(g.total_chaos);
            g.session_profit_chaos = 0.0;
            g.session_elapsed_secs = 0;
            g.hourly_rate_chaos = 0.0;
            g.status_banner = "Session profit & div/hr timer reset.".to_string();
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::UpdateTrackedTabs(tab_ids) => {
            let cfg_to_save = {
                let mut g = self.handle.state.lock();
                g.config.tracked_tab_ids = tab_ids;
                g.config.sync_all_tabs = false;
                let raw_stash = reload_valuation_from_db(&mut g, &self.db);
                // Re-align the rolling economy baseline strictly to the newly checked tabs
                // so unchecking/rechecking tabs never creates fake item losses or gains!
                let _ = self.db.replace_snapshot_baseline(
                    &g.config.league,
                    &build_raw_economy_baseline_guarded(
                        &raw_stash,
                        &g.prices,
                        &g.price_spike_guards,
                    ),
                );
                let playable_cnt = g
                    .stash_tabs
                    .iter()
                    .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
                    .count();
                g.status_banner = format!(
                    "Selected {}/{} stash tabs to query & value.",
                    g.config.tracked_tab_ids.len(),
                    playable_cnt
                );
                g.config.clone()
            };
            let _ = save_config(&cfg_to_save);
            self.handle.request_repaint();
        }
        TrackerCommand::ResolvePriceSpike {
            item_key,
            confirm_organic,
        } => {
            {
                let mut g = self.handle.state.lock();
                let league = g.config.league.clone();
                let div_rate = g.divine_chaos();
                let pending_info = g
                    .pending_price_spikes
                    .iter()
                    .find(|p| p.item_key == item_key)
                    .map(|p| {
                        (
                            p.name.clone(),
                            p.category.clone(),
                            p.historic_unit_chaos,
                            p.spiked_unit_chaos,
                        )
                    })
                    .or_else(|| {
                        g.price_spike_guards.get(&item_key).map(|gr| {
                            (
                                gr.item_name.clone(),
                                gr.category.clone(),
                                gr.safe_unit_chaos,
                                gr.decided_chaos.max(gr.safe_unit_chaos),
                            )
                        })
                    });
                if let Some((item_name, category, hist_c, spiked_c)) = pending_info {
                    let (new_safe_c, decision_str) = if confirm_organic {
                        (spiked_c, "confirmed")
                    } else {
                        (hist_c, "rejected")
                    };
                    let guard_row = PriceSpikeGuardRow {
                        item_key: item_key.clone(),
                        item_name: item_name.clone(),
                        category,
                        safe_unit_chaos: new_safe_c,
                        decision: decision_str.to_string(),
                        decided_chaos: spiked_c,
                        updated_at: Utc::now(),
                    };
                    let _ = self.db.set_price_spike_decision(&league, &guard_row);
                    Arc::make_mut(&mut g.price_spike_guards)
                        .insert(item_key.clone(), guard_row);
                    reload_valuation_from_db(&mut g, &self.db);
                    g.status_banner = if confirm_organic {
                        format!(
                            "Confirmed organic growth for {item_name} ({}), included in Net Worth & future Snapshots.",
                            format_chaos_or_div(spiked_c, div_rate)
                        )
                    } else {
                        format!(
                            "Kept historic price for {item_name} ({}). {} spike excluded from Net Worth & Snapshots.",
                            format_chaos_or_div(hist_c, div_rate),
                            format_chaos_or_div(spiked_c, div_rate)
                        )
                    };
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::RevertSnapshotPriceSpike {
            snapshot_id,
            item_name,
        } => {
            {
                let mut g = self.handle.state.lock();
                let league = g.config.league.clone();
                let div_rate = g.divine_chaos();
                let allowed: HashSet<String> =
                    g.config.tracked_tab_ids.iter().cloned().collect();
                let stash = self.db
                    .load_stash_items_for_tabs(&league, Some(&allowed))
                    .unwrap_or_default();
                let mut sample_card = stash.iter().find(|it| {
                    it.frame_type == 6
                        && it.display_name.trim().eq_ignore_ascii_case(&item_name)
                });
                let all_cards_fallback;
                if sample_card.is_none() {
                    all_cards_fallback = self.db
                        .load_divination_card_samples(&league)
                        .unwrap_or_default();
                    sample_card =
                        all_cards_fallback.get(&item_name.trim().to_ascii_lowercase());
                }
                let ceiling_details = g
                    .prices
                    .deterministic_item_ceiling_details(&item_name, sample_card);
                let ceiling_opt = ceiling_details.as_ref().map(|(c, _, _)| *c);
                let audit_opt = ceiling_details
                    .as_ref()
                    .map(|(_, k, r)| (*k, r.as_str()))
                    .or(Some((
                        "reverted",
                        "Manually reverted price spike from snapshot history",
                    )));

                if let Ok(Some((anchor_c, spiked_c, cat))) = self.db
                    .revert_historical_price_spike(
                        &league,
                        snapshot_id,
                        &item_name,
                        ceiling_opt,
                        audit_opt,
                    )
                {
                    // Lock any matching held stash item variants to `"rejected"` so an active
                    // live spike cannot re-inflate Net Worth or the next snapshot.
                    let matching_keys: Vec<(String, String)> = stash
                        .iter()
                        .filter(|it| {
                            it.display_name.trim().eq_ignore_ascii_case(&item_name)
                        })
                        .map(raw_baseline_identity_and_label)
                        .collect();
                    let mut seen_k = HashSet::new();
                    for (k, _) in matching_keys {
                        if seen_k.insert(k.clone()) {
                            let guard_row = PriceSpikeGuardRow {
                                item_key: k.clone(),
                                item_name: item_name.clone(),
                                category: cat.clone(),
                                safe_unit_chaos: anchor_c,
                                decision: "rejected".to_string(),
                                decided_chaos: spiked_c,
                                updated_at: Utc::now(),
                            };
                            let _ = self.db.set_price_spike_decision(&league, &guard_row);
                            Arc::make_mut(&mut g.price_spike_guards)
                                .insert(k, guard_row);
                        }
                    }
                    refresh_snapshots_state_from_db(&mut g, &self.db);
                    reload_valuation_from_db(&mut g, &self.db);
                    g.status_banner = format!(
                        "Reverted {} price spike on {item_name} (restored to {}).",
                        format_chaos_or_div(spiked_c, div_rate),
                        format_chaos_or_div(anchor_c, div_rate)
                    );
                }
            }
            self.handle.request_repaint();
        }
            _ => unreachable!(),
        }
    }
}
