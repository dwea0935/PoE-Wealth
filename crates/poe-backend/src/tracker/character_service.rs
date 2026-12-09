//! Character roster, gear/gem/viscera equipment pricing, PoB import, and Trade batch estimation.

use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::config::save_config;
use crate::db::WealthDb;
use crate::poe_api::CharacterGearSnapshot;
use crate::pricing::{resolve_pricing_league, PriceTable};
use crate::trade_pricing::{
    apply_gear_costs, apply_unique_roll_bounds, build_initial_character_estimates,
    build_initial_character_gem_estimates, build_initial_character_viscera_estimates,
    sort_gem_estimates, CharacterItemEstimate, UniqueRollIndex,
};

use super::pricing_service::rebuild_available_leagues;
use super::stash_service::set_busy;
use super::{TrackerCommand, TrackerHandle, TrackerRuntime, TrackerState};

pub(super) fn backfill_viscera_icons_from_prices(g: &mut TrackerState, db: &WealthDb) {
    let mut updated_manual: Vec<crate::poe_api::CharacterItem> = Vec::new();
    let mut snap_changed = false;
    let mut updated_snap: Option<CharacterGearSnapshot> = None;

    if let Some(snap_arc) = g.character_gear.as_ref() {
        if snap_arc.viscera.iter().any(|v| v.icon.trim().is_empty()) {
            let mut snap = (**snap_arc).clone();
            for v in &mut snap.viscera {
                if v.icon.trim().is_empty() {
                    resolve_viscera_icon(g, v);
                    if !v.icon.trim().is_empty() {
                        snap_changed = true;
                        if v.id.starts_with("manual_visc:") {
                            updated_manual.push(v.clone());
                        }
                    }
                }
            }
            if snap_changed {
                updated_snap = Some(snap);
            }
        }
    }

    if let Some(snap) = updated_snap {
        let league = if snap.league.trim().is_empty() {
            g.config.league.clone()
        } else {
            snap.league.clone()
        };
        let ch_name = if snap.character_name.trim().is_empty() {
            g.config.character_name.clone()
        } else {
            snap.character_name.clone()
        };
        if !updated_manual.is_empty() && !ch_name.trim().is_empty() {
            let _ = db.upsert_character_manual_viscera(&league, &ch_name, &updated_manual);
        }
        if !ch_name.trim().is_empty() {
            let _ = db.save_character_equipment_cache(&league, &ch_name, &snap);
        }
        let icon_map: HashMap<String, String> = snap
            .viscera
            .iter()
            .filter(|v| !v.icon.trim().is_empty())
            .map(|v| (v.id.clone(), v.icon.clone()))
            .collect();
        g.character_gear = Some(Arc::new(snap));
        if !icon_map.is_empty() {
            let ests = Arc::make_mut(&mut g.character_viscera_estimates);
            for row in ests.iter_mut() {
                if row.icon.trim().is_empty() {
                    if let Some(url) = icon_map.get(&row.item_id) {
                        row.icon = url.clone();
                    }
                }
            }
        }
    }

    // Also resolve any Viscera estimate rows whose icons can be matched directly from `prices`
    if g.character_viscera_estimates
        .iter()
        .any(|r| r.icon.trim().is_empty())
    {
        let prices = Arc::clone(&g.prices);
        let ests = Arc::make_mut(&mut g.character_viscera_estimates);
        for row in ests.iter_mut() {
            if row.icon.trim().is_empty() {
                let name_l = row.name.trim().to_ascii_lowercase();
                let (stripped, _) = crate::trade_pricing::split_viscera_trade_type(&row.name);
                let stripped_l = stripped.trim().to_ascii_lowercase();
                if let Some(url) = prices
                    .currency_icons
                    .get(&name_l)
                    .or_else(|| prices.currency_icons.get(&stripped_l))
                {
                    row.icon = url.clone();
                }
            }
        }
    }
}

pub(super) fn persist_gear_row_prefs(g: &TrackerState, db: &WealthDb, row: &CharacterItemEstimate) {
    let league = g
        .character_gear
        .as_ref()
        .map(|s| s.league.clone())
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| g.config.league.clone());
    let char_name = &g.config.character_name;
    let prefs = row.to_query_prefs();
    let _ = db.save_character_gear_query_prefs(&league, char_name, &row.item_id, &prefs);
}

pub(super) fn find_character_item_by_id(
    snap: &CharacterGearSnapshot,
    item_id: &str,
) -> Option<crate::poe_api::CharacterItem> {
    snap.equipped
        .iter()
        .chain(snap.passive_jewels.iter())
        .chain(snap.viscera.iter())
        .chain(snap.equipped.iter().flat_map(|i| i.socketed_items.iter()))
        .find(|i| i.id == item_id)
        .cloned()
}

pub(super) fn reload_gear_events_state(g: &mut TrackerState, db: &WealthDb, league: &str) {
    g.gear_upgrade_history = Arc::new(
        db.load_all_character_gear_events(league, 200)
            .unwrap_or_default(),
    );
    g.queued_gear_snapshot_events = db.count_queued_character_gear_events(league);
}

pub(super) fn resolve_viscera_icon(g: &TrackerState, item: &mut crate::poe_api::CharacterItem) {
    if !item.icon.trim().is_empty() {
        return;
    }
    let name_l = item.name.trim().to_ascii_lowercase();
    let (stripped, _) = crate::trade_pricing::split_viscera_trade_type(&item.name);
    let stripped_l = stripped.trim().to_ascii_lowercase();

    if let Some(hit) = g.items.iter().find(|it| {
        !it.icon.is_empty()
            && (it.name.eq_ignore_ascii_case(&item.name)
                || it.base_type.eq_ignore_ascii_case(&item.name))
    }) {
        item.icon = hit.icon.clone();
        return;
    }
    if let Some(hit) = g.items.iter().find(|it| {
        !it.icon.is_empty()
            && it.category == "Viscera"
            && crate::trade_pricing::split_viscera_trade_type(&it.name)
                .0
                .eq_ignore_ascii_case(stripped)
    }) {
        item.icon = hit.icon.clone();
        return;
    }
    if let Some(url) = g
        .prices
        .currency_icons
        .get(&name_l)
        .or_else(|| g.prices.currency_icons.get(&stripped_l))
    {
        item.icon = url.clone();
    }
}

pub(super) fn merge_manual_viscera_into_snapshot(
    snap: &mut CharacterGearSnapshot,
    manual: Vec<crate::poe_api::CharacterItem>,
) {
    for item in manual {
        let already_present = snap
            .viscera
            .iter()
            .any(|v| v.inventory_id.eq_ignore_ascii_case(&item.inventory_id));
        if !already_present {
            snap.viscera.push(item);
        }
    }
    snap.viscera.sort_by(|a, b| {
        crate::poe_api::viscera_slot_order(&a.inventory_id)
            .cmp(&crate::poe_api::viscera_slot_order(&b.inventory_id))
            .then_with(|| a.name.cmp(&b.name))
    });
}

pub(super) fn apply_manual_viscera_state(
    g: &mut TrackerState,
    db: &WealthDb,
    ledger_league: &str,
    character_name: &str,
    manual_items: Vec<crate::poe_api::CharacterItem>,
) {
    let mut snap = match g.character_gear.as_ref() {
        Some(existing) => (**existing).clone(),
        None => CharacterGearSnapshot {
            character_name: character_name.to_string(),
            league: ledger_league.to_string(),
            class: String::new(),
            level: 0,
            fetched_at: Utc::now(),
            equipped: Vec::new(),
            passive_jewels: Vec::new(),
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        },
    };
    // Preserve live non-manual API viscera (if any), and replace manual slots with the updated DB list
    snap.viscera
        .retain(|v| !v.id.starts_with("manual_visc:"));
    merge_manual_viscera_into_snapshot(&mut snap, manual_items);
    for v in &mut snap.viscera {
        resolve_viscera_icon(g, v);
    }

    let div_rate = g.divine_chaos();
    let (gear_costs, pending_upgrades, _) = db
        .sync_character_gear_ledger(ledger_league, character_name, &snap, div_rate)
        .unwrap_or_default();
    let prev_viscera = g.character_viscera_estimates.clone();
    let mut fresh_viscera = build_initial_character_viscera_estimates(&snap, &g.prices);
    merge_previous_estimates(&mut fresh_viscera, &prev_viscera, false);
    apply_gear_costs(&mut fresh_viscera, &gear_costs);
    let ninja_pairs: Vec<(String, Option<f64>)> = fresh_viscera
        .iter()
        .map(|r| (r.item_id.clone(), r.ninja_chaos))
        .collect();
    let _ = db.update_character_gear_ninja_baselines(ledger_league, character_name, &ninja_pairs);
    let _ = db.save_character_equipment_cache(ledger_league, character_name, &snap);

    g.character_gear = Some(Arc::new(snap));
    g.character_viscera_estimates = Arc::new(fresh_viscera);
    g.pending_gear_upgrades = Arc::new(pending_upgrades);
    reload_gear_events_state(g, db, ledger_league);
    refresh_build_approx(g, db);
}

pub(super) fn refresh_build_approx(g: &mut TrackerState, db: &WealthDb) {
    if !g.character_unique_estimates.is_empty()
        || !g.character_gem_estimates.is_empty()
        || !g.character_viscera_estimates.is_empty()
    {
        let mut gear_sum = 0.0_f64;
        let mut gear_priced = 0usize;
        for row in g.character_unique_estimates.iter() {
            if let Some(v) = row.effective_chaos().filter(|v| v.is_finite() && *v > 0.0) {
                gear_sum += v;
                gear_priced += 1;
            }
        }
        let mut gems_sum = 0.0_f64;
        let mut gems_priced = 0usize;
        for row in g.character_gem_estimates.iter() {
            if let Some(v) = row.effective_chaos().filter(|v| v.is_finite() && *v > 0.0) {
                gems_sum += v;
                gems_priced += 1;
            }
        }
        let mut viscera_sum = 0.0_f64;
        let mut viscera_priced = 0usize;
        for row in g.character_viscera_estimates.iter() {
            if let Some(v) = row.effective_chaos().filter(|v| v.is_finite() && *v > 0.0) {
                viscera_sum += v;
                viscera_priced += 1;
            }
        }
        g.build_gear_chaos = gear_sum;
        g.build_gear_priced = gear_priced;
        g.build_gear_total = g.character_unique_estimates.len();
        g.build_gems_chaos = gems_sum;
        g.build_gems_priced = gems_priced;
        g.build_gems_total = g.character_gem_estimates.len();
        g.build_viscera_chaos = viscera_sum;
        g.build_viscera_priced = viscera_priced;
        g.build_viscera_total = g.character_viscera_estimates.len();
        g.build_approx_chaos = gear_sum + gems_sum + viscera_sum;
        g.build_approx_priced = gear_priced + gems_priced + viscera_priced;
        g.build_approx_total = g.build_gear_total + g.build_gems_total + g.build_viscera_total;
    } else {
        let league = g.config.league.clone();
        let ch = g.config.character_name.clone();
        let b = db.compute_character_build_breakdown(&league, &ch);
        g.build_gear_chaos = b.gear_chaos;
        g.build_gear_priced = b.gear_priced;
        g.build_gear_total = b.gear_total;
        g.build_gems_chaos = b.gems_chaos;
        g.build_gems_priced = b.gems_priced;
        g.build_gems_total = b.gems_total;
        g.build_viscera_chaos = b.viscera_chaos;
        g.build_viscera_priced = b.viscera_priced;
        g.build_viscera_total = b.viscera_total;
        g.build_approx_chaos = b.total_chaos();
        g.build_approx_priced = b.total_priced();
        g.build_approx_total = b.total_items();
    }
}

pub(super) fn merge_previous_estimates(
    fresh: &mut [CharacterItemEstimate],
    prev: &[CharacterItemEstimate],
    preserve_checking: bool,
) {
    for row in fresh {
        let Some(old) = prev.iter().find(|p| p.item_id == row.item_id) else {
            continue;
        };
        for m in &mut row.mods {
            if let Some(om) = old.mods.iter().find(|om| om.id == m.id) {
                m.selected = om.selected;
                if m.has_exact_toggle() {
                    m.exact_roll = om.exact_roll;
                }
            }
        }
        row.include_non_corrupted = old.include_non_corrupted;
        row.match_base_type = old.match_base_type;
        row.user_customized = old.user_customized;
        if old.trade_chaos.is_some() || old.trade_query_url.is_some() {
            row.trade_chaos = old.trade_chaos;
            row.trade_listing_count = old.trade_listing_count;
            row.trade_query_url = old.trade_query_url.clone();
            row.last_queried_mods = old.last_queried_mods.clone();
            row.source = old.source;
            row.note = old.note.clone();
        }
        if preserve_checking {
            row.checking = old.checking;
            row.error = old.error.clone();
        }
        if row.paid_currency.is_none() && old.paid_currency.is_some() {
            row.paid_amount = old.paid_amount;
            row.paid_currency = old.paid_currency.clone();
            row.paid_chaos = old.paid_chaos;
        }
    }
}

/// Restores a character's cached equipped paper-doll `CharacterGearSnapshot` and saved
/// Trade / `poe.ninja` / `Paid` estimates directly from SQLite in <1 ms with zero GGG API calls.
pub(super) fn restore_cached_character_view(
    g: &mut TrackerState,
    db: &WealthDb,
    unique_rolls: &UniqueRollIndex,
) -> bool {
    let ch_name = g.config.character_name.trim().to_string();
    let league = g.config.league.trim().to_string();
    if !ch_name.is_empty() && !league.is_empty() {
        if let Some(mut snap) = db.load_character_equipment_cache(&league, &ch_name) {
            let ledger_league = if snap.league.trim().is_empty() {
                league
            } else {
                snap.league.clone()
            };
            let manual_viscera =
                db.load_character_manual_viscera(&ledger_league, &snap.character_name);
            merge_manual_viscera_into_snapshot(&mut snap, manual_viscera);
            for v in &mut snap.viscera {
                resolve_viscera_icon(g, v);
            }
            let (gear_costs, pending_upgrades) = db
                .load_character_gear_costs(&ledger_league, &snap.character_name)
                .unwrap_or_default();
            let mut initial_items =
                build_initial_character_estimates(&snap, &g.prices, false, unique_rolls);
            apply_gear_costs(&mut initial_items, &gear_costs);
            let mut initial_gems = build_initial_character_gem_estimates(&snap, &g.prices, false);
            apply_gear_costs(&mut initial_gems, &gear_costs);
            sort_gem_estimates(&mut initial_gems);
            let mut initial_viscera = build_initial_character_viscera_estimates(&snap, &g.prices);
            apply_gear_costs(&mut initial_viscera, &gear_costs);

            g.character_gear = Some(Arc::new(snap));
            g.character_unique_estimates = Arc::new(initial_items);
            g.character_gem_estimates = Arc::new(initial_gems);
            g.character_viscera_estimates = Arc::new(initial_viscera);
            g.pending_gear_upgrades = Arc::new(pending_upgrades);
            g.character_gear_error = None;
            g.character_unique_estimating = false;
            g.character_unique_progress = None;
            g.character_unique_error = None;
            g.viscera_import_busy = false;
            g.viscera_import_notice = None;
            refresh_build_approx(g, db);
            return true;
        }
    }
    g.character_gear = None;
    g.character_gear_error = None;
    g.character_unique_estimates = Arc::new(Vec::new());
    g.character_gem_estimates = Arc::new(Vec::new());
    g.character_viscera_estimates = Arc::new(Vec::new());
    g.pending_gear_upgrades = Arc::new(Vec::new());
    g.character_unique_estimating = false;
    g.character_unique_progress = None;
    g.character_unique_error = None;
    g.viscera_import_busy = false;
    g.viscera_import_notice = None;
    refresh_build_approx(g, db);
    false
}


pub(super) fn mutate_character_estimate_row<T>(
    g: &mut TrackerState,
    item_id: &str,
    sort_gems_after: bool,
    f: impl FnOnce(&mut CharacterItemEstimate) -> Option<T>,
) -> Option<T> {
    if g.character_unique_estimates
        .iter()
        .any(|r| r.item_id == item_id)
    {
        let list = Arc::make_mut(&mut g.character_unique_estimates);
        if let Some(row) = list.iter_mut().find(|r| r.item_id == item_id) {
            return f(row);
        }
        return None;
    }
    if g.character_gem_estimates
        .iter()
        .any(|r| r.item_id == item_id)
    {
        let list = Arc::make_mut(&mut g.character_gem_estimates);
        let res = list.iter_mut().find(|r| r.item_id == item_id).and_then(f);
        if sort_gems_after {
            sort_gem_estimates(list);
        }
        return res;
    }
    if g.character_viscera_estimates
        .iter()
        .any(|r| r.item_id == item_id)
    {
        let list = Arc::make_mut(&mut g.character_viscera_estimates);
        return list.iter_mut().find(|r| r.item_id == item_id).and_then(f);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchEstimateKind {
    Gear,
    Gems,
    Viscera,
}

type BatchEstimateQueueItem = (
    crate::poe_api::CharacterItem,
    String,
    Vec<crate::trade_pricing::CheckableQueryMod>,
    bool,
    bool,
    bool,
);

pub(super) fn spawn_batch_character_estimates(
    handle: &TrackerHandle,
    tc: crate::trade_pricing::TradePriceClient,
    ch_name: String,
    trade_league: String,
    prices: Arc<PriceTable>,
    queue: Vec<BatchEstimateQueueItem>,
    kind: BatchEstimateKind,
) {
    let h_batch = handle.clone();
    let tx = handle.cmd_tx.clone();
    let cancel = Arc::clone(&handle.unique_est_cancel);
    let total = queue.len();
    let item_ids: Vec<String> = queue
        .iter()
        .map(|(it, _, _, _, _, _)| it.id.clone())
        .collect();
    tokio::spawn(async move {
        let mut cancelled = false;
        for (idx, (item, display_name, mods, non_corr, match_base, allow_relax)) in
            queue.into_iter().enumerate()
        {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            {
                let mut g = h_batch.state.lock();
                g.trade_busy_message = Some(format!(
                    "Checking Trade ({}/{}): {}...",
                    idx + 1,
                    total,
                    display_name
                ));
            }
            h_batch.request_repaint();
            let res = tc
                .estimate_item_from_selection(
                    &trade_league,
                    &item,
                    &mods,
                    non_corr,
                    match_base,
                    allow_relax,
                    &prices,
                    Some(cancel.as_ref()),
                )
                .await
                .map_err(|e| format!("{e:#}"));
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let _ = tx.send(TrackerCommand::CharacterUniqueEstimateUpdated {
                character_name: ch_name.clone(),
                item_id: item.id.clone(),
                progress: Some((idx + 1, total)),
                outcome: res,
            });
        }
        let _ = tx.send(TrackerCommand::CharacterUniqueEstimateFinished {
            character_name: ch_name,
            item_ids,
            cancelled,
            kind,
        });
    });
}

impl TrackerRuntime {
    fn mutate_item_prefs(
        &self,
        item_id: &str,
        mut f: impl FnMut(&mut CharacterItemEstimate) -> bool,
    ) {
        {
            let mut g = self.handle.state.lock();
            let updated_row = mutate_character_estimate_row(&mut g, item_id, false, |row| {
                if !f(row) {
                    return None;
                }
                row.user_customized = true;
                Some(row.clone())
            });
            if let Some(ref row) = updated_row {
                persist_gear_row_prefs(&g, &self.db, row);
            }
        }
        self.handle.request_repaint();
    }

    fn run_batch_character_estimate(&self, kind: BatchEstimateKind, weapon_set_two: bool) {
        let Some(tc) = self.trade_client.clone() else {
            let mut g = self.handle.state.lock();
            g.character_unique_error = Some("Trade HTTP client unavailable.".to_string());
            drop(g);
            self.handle.request_repaint();
            return;
        };
        let prep = {
            let mut g = self.handle.state.lock();
            if g.character_unique_estimating {
                None
            } else if let Some(snap) = g.character_gear.clone() {
                let trade_league = resolve_pricing_league(&g.config.league, &g.league_catalog);
                let prices = g.prices.clone();
                let (mut estimates, prev, empty_msg) = match kind {
                    BatchEstimateKind::Gear => (
                        build_initial_character_estimates(
                            &snap,
                            &prices,
                            weapon_set_two,
                            &self.unique_rolls,
                        ),
                        g.character_unique_estimates.clone(),
                        "All equipped gear already priced from poe.ninja.",
                    ),
                    BatchEstimateKind::Gems => (
                        build_initial_character_gem_estimates(&snap, &prices, weapon_set_two),
                        g.character_gem_estimates.clone(),
                        "All equipped gems already priced accurately via poe.ninja (expand any gem for live Trade check).",
                    ),
                    BatchEstimateKind::Viscera => (
                        build_initial_character_viscera_estimates(&snap, &prices),
                        g.character_viscera_estimates.clone(),
                        "No equipped Viscera loaded to estimate.",
                    ),
                };
                if let Ok((saved_costs, _)) = self
                    .db
                    .load_character_gear_costs(&g.config.league, &g.config.character_name)
                {
                    apply_gear_costs(&mut estimates, &saved_costs);
                }
                merge_previous_estimates(&mut estimates, &prev, true);
                if matches!(kind, BatchEstimateKind::Gems) {
                    sort_gem_estimates(&mut estimates);
                }
                let mut queue = Vec::new();
                for est in &mut estimates {
                    let skip_nobrainer = match kind {
                        BatchEstimateKind::Gear => {
                            est.is_unique()
                                && est.is_ninja_nobrainer
                                && est.ninja_chaos.is_some()
                                && !est.user_customized
                        }
                        BatchEstimateKind::Gems => {
                            est.is_ninja_nobrainer
                                && est.ninja_chaos.is_some()
                                && !est.user_customized
                        }
                        BatchEstimateKind::Viscera => false,
                    };
                    if !skip_nobrainer {
                        if let Some(it) = find_character_item_by_id(&snap, &est.item_id) {
                            est.checking = true;
                            est.error = None;
                            let allow_relax = matches!(kind, BatchEstimateKind::Gear)
                                && est.is_unique()
                                && !est.user_customized;
                            let label = if matches!(kind, BatchEstimateKind::Gear) {
                                it.name.clone()
                            } else {
                                est.name.clone()
                            };
                            queue.push((
                                it,
                                label,
                                est.mods.clone(),
                                est.include_non_corrupted,
                                est.match_base_type,
                                allow_relax,
                            ));
                        }
                    }
                }
                let total = queue.len();
                let est_arc = Arc::new(estimates);
                match kind {
                    BatchEstimateKind::Gear => g.character_unique_estimates = est_arc,
                    BatchEstimateKind::Gems => g.character_gem_estimates = est_arc,
                    BatchEstimateKind::Viscera => g.character_viscera_estimates = est_arc,
                }
                g.character_unique_error = None;
                if total > 0 {
                    g.character_unique_estimating = true;
                    g.character_unique_progress = Some((0, total));
                    self.handle.unique_est_cancel.store(false, Ordering::Relaxed);
                    Some((g.config.character_name.clone(), trade_league, prices, queue))
                } else {
                    g.character_unique_estimating = false;
                    g.character_unique_progress = None;
                    g.status_banner = empty_msg.to_string();
                    None
                }
            } else {
                None
            }
        };
        self.handle.request_repaint();
        if let Some((ch_name, trade_league, prices, queue)) = prep {
            spawn_batch_character_estimates(
                &self.handle,
                tc,
                ch_name,
                trade_league,
                prices,
                queue,
                kind,
            );
        }
    }

    pub(super) async fn handle_character_command(&mut self, cmd: TrackerCommand) {
        match cmd {
        TrackerCommand::FetchCharacters => {
            let cfg = self.handle.state.lock().config.clone();
            set_busy(&self.handle, Some("Fetching characters from GGG...".to_string()));
            let mut auto_switched_league = false;
            match self.api.fetch_characters(&cfg.account_name, &cfg.realm, &self.poesessid).await {
                Ok(chars) => {
                    let _ = self.db.replace_characters(&chars);
                    let mut g = self.handle.state.lock();
                    g.quota = self.api.limiter().snapshot();
                    g.characters = Arc::new(chars);
                    // Merge all leagues present on the player's characters (including SSF,
                    // Private Leagues, Standard, and outdated leagues) and sort by relevance.
                    rebuild_available_leagues(&mut g);

                    // If this is a fresh setup with zero characters in the default league
                    // (e.g. SSF or Private League player), automatically select the player's
                    // highest-relevance league that actually has characters!
                    let has_chars_in_current = g
                        .characters
                        .iter()
                        .any(|c| c.league.eq_ignore_ascii_case(&g.config.league));
                    if !has_chars_in_current
                        && g.snapshots.is_empty()
                        && g.config.tracked_tab_ids.is_empty()
                    {
                        if let Some(best_league) = g.available_leagues.iter().find(|l| {
                            g.characters
                                .iter()
                                .any(|c| c.league.eq_ignore_ascii_case(l))
                        }) {
                            g.config.league = best_league.clone();
                            let _ = save_config(&g.config);
                            rebuild_available_leagues(&mut g);
                            auto_switched_league = true;
                        }
                    }

                    let current_in_league = g.characters.iter().any(|c| {
                        c.name == g.config.character_name
                            && c.league.eq_ignore_ascii_case(&g.config.league)
                    });
                    if g.config.character_name.is_empty() || !current_in_league {
                        if let Some(best) = g
                            .characters
                            .iter()
                            .filter(|c| c.league.eq_ignore_ascii_case(&g.config.league))
                            .max_by_key(|c| c.level)
                            .or_else(|| g.characters.iter().max_by_key(|c| c.level))
                        {
                            g.config.character_name = best.name.clone();
                            let _ = save_config(&g.config);
                        }
                    }
                    let league_count = g
                        .characters
                        .iter()
                        .filter(|c| c.league.eq_ignore_ascii_case(&g.config.league))
                        .count();
                    g.status_banner = format!(
                        "Loaded {} characters in {} ({} total)",
                        league_count,
                        g.config.league,
                        g.characters.len()
                    );
                    g.last_error = None;
                }
                Err(err) => {
                    let mut g = self.handle.state.lock();
                    g.quota = self.api.limiter().snapshot();
                    g.last_error = Some(format!("{err:#}"));
                }
            }
            if auto_switched_league {
                self.handle.bump_epoch();
                let _ = self.handle
                    .cmd_tx
                    .send(TrackerCommand::RefreshPrices { force: false });
            }
            if !self.handle.is_stash_sync_running() {
                set_busy(&self.handle, None);
            }
        }
        TrackerCommand::FetchCharacterGear => {
            let (cfg, already_loading) = {
                let mut g = self.handle.state.lock();
                let loading = g.character_gear_loading;
                if !loading {
                    g.character_gear_loading = true;
                    g.character_gear_error = None;
                }
                (g.config.clone(), loading)
            };
            if already_loading {
                return;
            }
            if cfg.account_name.trim().is_empty()
                || cfg.character_name.trim().is_empty()
                || self.poesessid.trim().is_empty()
            {
                let mut g = self.handle.state.lock();
                g.character_gear_loading = false;
                g.character_gear_error = Some(
                    "Sign in and select a character in Settings to load equipped gear."
                        .to_string(),
                );
                drop(g);
                self.handle.request_repaint();
                return;
            }
            self.handle.request_repaint();
            let api_clone = self.api.clone();
            let tx = self.handle.cmd_tx.clone();
            let sess = self.poesessid.clone();
            let acct = cfg.account_name.clone();
            let ch = cfg.character_name.clone();
            let realm = cfg.realm.clone();
            tokio::spawn(async move {
                let res = api_clone
                    .fetch_character_gear(&acct, &ch, &realm, &sess)
                    .await
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(TrackerCommand::CharacterGearLoaded {
                    character_name: ch,
                    result: res,
                });
            });
        }
        TrackerCommand::CharacterGearLoaded {
            character_name,
            result,
        } => {
            {
                let mut g = self.handle.state.lock();
                g.quota = self.api.limiter().snapshot();
                g.character_gear_loading = false;
                // Ignore stale response if the user switched characters mid-flight
                if g.config
                    .character_name
                    .eq_ignore_ascii_case(&character_name)
                {
                    match result {
                        Ok((mut snap, passive_warn)) => {
                            let ledger_league = if snap.league.trim().is_empty() {
                                g.config.league.clone()
                            } else {
                                snap.league.clone()
                            };
                            let manual_viscera = self.db.load_character_manual_viscera(
                                &ledger_league,
                                &character_name,
                            );
                            merge_manual_viscera_into_snapshot(
                                &mut snap,
                                manual_viscera,
                            );
                            for v in &mut snap.viscera {
                                resolve_viscera_icon(&g, v);
                            }
                            let gear_n = snap.gear_count();
                            let flask_n = snap.flask_count();
                            let jewel_n = snap.total_jewels();
                            let gem_n = snap.total_socketed_gems();
                            let viscera_n = snap.viscera_count();
                            let div_rate = g.divine_chaos();
                            let (gear_costs, pending_upgrades, newly_queued) = self.db
                                .sync_character_gear_ledger(
                                    &ledger_league,
                                    &character_name,
                                    &snap,
                                    div_rate,
                                )
                                .unwrap_or_default();
                            let prev_gear = g.character_unique_estimates.clone();
                            let mut initial_items = build_initial_character_estimates(
                                &snap,
                                &g.prices,
                                false,
                                &self.unique_rolls,
                            );
                            merge_previous_estimates(
                                &mut initial_items,
                                &prev_gear,
                                false,
                            );
                            apply_gear_costs(&mut initial_items, &gear_costs);

                            let prev_gems = g.character_gem_estimates.clone();
                            let mut initial_gems =
                                build_initial_character_gem_estimates(
                                    &snap,
                                    &g.prices,
                                    false,
                                );
                            merge_previous_estimates(
                                &mut initial_gems,
                                &prev_gems,
                                false,
                            );
                            apply_gear_costs(&mut initial_gems, &gear_costs);
                            sort_gem_estimates(&mut initial_gems);

                            let prev_viscera = g.character_viscera_estimates.clone();
                            let mut initial_viscera =
                                build_initial_character_viscera_estimates(
                                    &snap,
                                    &g.prices,
                                );
                            merge_previous_estimates(
                                &mut initial_viscera,
                                &prev_viscera,
                                false,
                            );
                            apply_gear_costs(&mut initial_viscera, &gear_costs);

                            let mut ninja_pairs: Vec<(String, Option<f64>)> =
                                initial_items
                                    .iter()
                                    .map(|r| (r.item_id.clone(), r.ninja_chaos))
                                    .collect();
                            ninja_pairs.extend(
                                initial_gems
                                    .iter()
                                    .map(|r| (r.item_id.clone(), r.ninja_chaos)),
                            );
                            ninja_pairs.extend(
                                initial_viscera
                                    .iter()
                                    .map(|r| (r.item_id.clone(), r.ninja_chaos)),
                            );
                            let _ = self.db.update_character_gear_ninja_baselines(
                                &ledger_league,
                                &character_name,
                                &ninja_pairs,
                            );
                            let upgrade_n = pending_upgrades.len();
                            let first_upgrade_name = pending_upgrades
                                .first()
                                .map(|u| u.name.clone())
                                .unwrap_or_default();
                            let _ = self.db.save_character_equipment_cache(
                                &ledger_league,
                                &character_name,
                                &snap,
                            );
                            g.character_gear = Some(Arc::new(snap));
                            g.character_unique_estimates = Arc::new(initial_items);
                            g.character_gem_estimates = Arc::new(initial_gems);
                            g.character_viscera_estimates = Arc::new(initial_viscera);
                            g.pending_gear_upgrades = Arc::new(pending_upgrades);
                            reload_gear_events_state(&mut g, &self.db, &ledger_league);
                            g.char_snapshot_queued = true;
                            refresh_build_approx(&mut g, &self.db);
                            g.character_unique_estimating = false;
                            g.character_unique_progress = None;
                            g.character_unique_error = None;
                            g.character_gear_error = passive_warn;
                            g.status_banner = if upgrade_n == 1 {
                                format!(
                                    "Synced {character_name}: 1 upgrade detected ({first_upgrade_name}) · character sync snapshot queued for next global snapshot."
                                )
                            } else if upgrade_n > 1 {
                                format!(
                                    "Synced {character_name}: {upgrade_n} upgrades detected · character sync snapshot queued for next global snapshot."
                                )
                            } else if newly_queued > 0 {
                                format!(
                                    "Synced {character_name}: {newly_queued} build change(s) · character sync snapshot queued for next global snapshot."
                                )
                            } else if viscera_n > 0 {
                                format!(
                                    "Synced {character_name}: {gear_n} gear · {flask_n} flasks · {jewel_n} jewels · {gem_n} gems · {viscera_n} viscera · character sync snapshot queued for next global snapshot."
                                )
                            } else {
                                format!(
                                    "Synced {character_name}: {gear_n} gear · {flask_n} flasks · {jewel_n} jewels · {gem_n} gems · character sync snapshot queued for next global snapshot."
                                )
                            };
                        }
                        Err(err) => {
                            g.character_gear_error = Some(err.clone());
                            g.status_banner =
                                format!("Character sync failed for {character_name}.");
                        }
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::SyncCharacterUniqueBaselines { weapon_set_two } => {
            {
                let mut g = self.handle.state.lock();
                if let Some(ref snap) = g.character_gear {
                    let prev_gear = g.character_unique_estimates.clone();
                    let prev_gems = g.character_gem_estimates.clone();
                    let prev_viscera = g.character_viscera_estimates.clone();
                    let mut fresh_gear = build_initial_character_estimates(
                        snap,
                        &g.prices,
                        weapon_set_two,
                        &self.unique_rolls,
                    );
                    let mut fresh_gems = build_initial_character_gem_estimates(
                        snap,
                        &g.prices,
                        weapon_set_two,
                    );
                    let mut fresh_viscera =
                        build_initial_character_viscera_estimates(snap, &g.prices);
                    if let Ok((saved_costs, _)) = self.db.load_character_gear_costs(
                        &g.config.league,
                        &g.config.character_name,
                    ) {
                        apply_gear_costs(&mut fresh_gear, &saved_costs);
                        apply_gear_costs(&mut fresh_gems, &saved_costs);
                        apply_gear_costs(&mut fresh_viscera, &saved_costs);
                    }
                    merge_previous_estimates(&mut fresh_gear, &prev_gear, true);
                    merge_previous_estimates(&mut fresh_gems, &prev_gems, true);
                    merge_previous_estimates(&mut fresh_viscera, &prev_viscera, true);
                    sort_gem_estimates(&mut fresh_gems);
                    g.character_unique_estimates = Arc::new(fresh_gear);
                    g.character_gem_estimates = Arc::new(fresh_gems);
                    g.character_viscera_estimates = Arc::new(fresh_viscera);
                    refresh_build_approx(&mut g, &self.db);
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::UniqueRollsLoaded(idx) => {
            self.unique_rolls_fetching = false;
            self.unique_rolls = idx;
            {
                let mut g = self.handle.state.lock();
                if let Some(snap) = g.character_gear.clone() {
                    let list = Arc::make_mut(&mut g.character_unique_estimates);
                    for row in list.iter_mut() {
                        if !row.is_unique() {
                            continue;
                        }
                        if let Some(item) = snap
                            .equipped
                            .iter()
                            .chain(snap.passive_jewels.iter())
                            .find(|i| i.id == row.item_id)
                        {
                            apply_unique_roll_bounds(
                                item,
                                &mut row.mods,
                                &self.unique_rolls,
                                !row.user_customized && row.trade_chaos.is_none(),
                            );
                        }
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::ToggleCharacterItemMod { item_id, mod_id } => {
            self.mutate_item_prefs(&item_id, |row| {
                let Some(m) = row.mods.iter_mut().find(|m| m.id == mod_id) else {
                    return false;
                };
                m.selected = !m.selected;
                true
            });
        }
        TrackerCommand::ToggleCharacterItemModExact { item_id, mod_id } => {
            self.mutate_item_prefs(&item_id, |row| {
                let Some(m) = row.mods.iter_mut().find(|m| m.id == mod_id) else {
                    return false;
                };
                if !m.has_exact_toggle() {
                    return false;
                }
                m.exact_roll = !m.exact_roll;
                true
            });
        }
        TrackerCommand::SetCharacterItemAllExact { item_id, exact } => {
            self.mutate_item_prefs(&item_id, |row| {
                for m in &mut row.mods {
                    if m.has_exact_toggle() {
                        m.exact_roll = exact;
                    }
                }
                true
            });
        }
        TrackerCommand::RecordCharacterGearCost {
            item_id,
            amount,
            currency,
        } => {
            {
                let mut g = self.handle.state.lock();
                let league = g
                    .character_gear
                    .as_ref()
                    .map(|s| s.league.clone())
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| g.config.league.clone());
                let char_name = g.config.character_name.clone();
                let div_rate = g.divine_chaos();
                let clean_amt = amount.filter(|v| v.is_finite() && *v > 0.0);
                let paid_chaos = match currency.as_str() {
                    "divine" => clean_amt.map(|a| a * div_rate),
                    "chaos" => clean_amt,
                    _ => None,
                };
                let _ = self.db.set_character_gear_cost(
                    &league,
                    &char_name,
                    &item_id,
                    clean_amt,
                    &currency,
                    paid_chaos,
                );
                let pending = Arc::make_mut(&mut g.pending_gear_upgrades);
                pending.retain(|u| u.item_id != item_id);

                let status_msg =
                    mutate_character_estimate_row(&mut g, &item_id, true, |row| {
                        row.paid_amount = clean_amt;
                        row.paid_currency = Some(currency.clone());
                        row.paid_chaos = paid_chaos;
                        Some(match currency.as_str() {
                            "divine" | "chaos" => {
                                let disp = row
                                    .formatted_paid()
                                    .unwrap_or_else(|| "recorded".to_string());
                                format!("Recorded cost for {}: {disp}.", row.name)
                            }
                            "self_found" => {
                                format!("Marked {} as Self-Found / Crafted.", row.name)
                            }
                            _ => format!("Skipped cost prompt for {}.", row.name),
                        })
                    });
                if let Some(msg) = status_msg {
                    g.status_banner = msg;
                }
                reload_gear_events_state(&mut g, &self.db, &league);
                if g.snapshots.iter().any(|s| {
                    s.gear_events.iter().any(|e| e.new_item_id == item_id)
                }) {
                    g.snapshots = Arc::new(
                        self.db.load_economy_snapshots(&league, 1000).unwrap_or_default(),
                    );
                }
                refresh_build_approx(&mut g, &self.db);
            }
            self.handle.request_repaint();
        }
        TrackerCommand::ToggleCharacterItemOption {
            item_id,
            include_non_corrupted,
            match_base_type,
        } => {
            self.mutate_item_prefs(&item_id, |row| {
                if let Some(v) = include_non_corrupted {
                    row.include_non_corrupted = v;
                }
                if let Some(v) = match_base_type {
                    row.match_base_type = v;
                }
                true
            });
        }
        TrackerCommand::EstimateSingleCharacterItem { item_id } => {
            let Some(tc) = self.trade_client.clone() else {
                let mut g = self.handle.state.lock();
                g.character_unique_error =
                    Some("Trade HTTP client unavailable.".to_string());
                drop(g);
                self.handle.request_repaint();
                return;
            };
            let job = {
                let mut g = self.handle.state.lock();
                if let Some(snap) = g.character_gear.clone() {
                    let trade_league =
                        resolve_pricing_league(&g.config.league, &g.league_catalog);
                    let prices = g.prices.clone();
                    let ch_name = g.config.character_name.clone();
                    let found_item = find_character_item_by_id(&snap, &item_id);
                    let found_row_snap = mutate_character_estimate_row(
                        &mut g,
                        &item_id,
                        false,
                        |row| {
                            if row.checking {
                                Some(Err(()))
                            } else {
                                row.checking = true;
                                row.error = None;
                                Some(Ok(row.clone()))
                            }
                        },
                    );
                    if let (Some(it), Some(Ok(row_snap))) = (found_item, found_row_snap)
                    {
                        let mods = row_snap.mods.clone();
                        let non_corr = row_snap.include_non_corrupted;
                        let match_base = row_snap.match_base_type;
                        let display_name = if row_snap.name.is_empty() {
                            it.name.clone()
                        } else {
                            row_snap.name.clone()
                        };
                        g.character_unique_error = None;
                        g.trade_busy_message =
                            Some(format!("Checking Trade: {display_name}..."));
                        persist_gear_row_prefs(&g, &self.db, &row_snap);
                        Some((
                            ch_name,
                            trade_league,
                            prices,
                            it,
                            mods,
                            non_corr,
                            match_base,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            self.handle.request_repaint();
            if let Some((
                ch_name,
                trade_league,
                prices,
                item,
                mods,
                non_corr,
                match_base,
            )) = job
            {
                let tx = self.handle.cmd_tx.clone();
                tokio::spawn(async move {
                    let res = tc
                        .estimate_item_from_selection(
                            &trade_league,
                            &item,
                            &mods,
                            non_corr,
                            match_base,
                            false,
                            &prices,
                            None,
                        )
                        .await
                        .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TrackerCommand::CharacterUniqueEstimateUpdated {
                        character_name: ch_name,
                        item_id: item.id,
                        progress: None,
                        outcome: res,
                    });
                });
            }
        }
        TrackerCommand::CancelEstimateCharacterUniques => {
            self.handle.cancel_unique_estimates();
        }
        TrackerCommand::EstimateCharacterUniques { weapon_set_two } => {
            self.run_batch_character_estimate(BatchEstimateKind::Gear, weapon_set_two);
        }
        TrackerCommand::EstimateCharacterGems { weapon_set_two } => {
            self.run_batch_character_estimate(BatchEstimateKind::Gems, weapon_set_two);
        }
        TrackerCommand::EstimateCharacterViscera => {
            self.run_batch_character_estimate(BatchEstimateKind::Viscera, false);
        }
        TrackerCommand::AddManualViscera(item_box) => {
            let mut item = *item_box;
            {
                let mut g = self.handle.state.lock();
                let ch_name = g.config.character_name.trim().to_string();
                let ledger_league = g
                    .character_gear
                    .as_ref()
                    .map(|s| s.league.clone())
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| g.config.league.clone());
                if ch_name.is_empty() || ledger_league.trim().is_empty() {
                    g.viscera_import_notice = Some((
                        "Select a character and league first.".to_string(),
                        true,
                    ));
                } else {
                    resolve_viscera_icon(&g, &mut item);
                    let slot_lbl =
                        crate::trade_pricing::friendly_slot_label(&item.inventory_id);
                    let item_name = item.name.clone();
                    match self.db.upsert_character_manual_viscera(
                        &ledger_league,
                        &ch_name,
                        &[item],
                    ) {
                        Ok(manual_list) => {
                            apply_manual_viscera_state(
                                &mut g,
                                &self.db,
                                &ledger_league,
                                &ch_name,
                                manual_list,
                            );
                            g.viscera_import_notice = Some((
                                format!("Added {item_name} ({slot_lbl})."),
                                false,
                            ));
                            g.status_banner = format!(
                                "Equipped Viscera {item_name} ({slot_lbl}) for {ch_name}."
                            );
                        }
                        Err(err) => {
                            g.viscera_import_notice =
                                Some((format!("Could not save Viscera: {err}"), true));
                        }
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::RemoveManualViscera { slot_id } => {
            {
                let mut g = self.handle.state.lock();
                let ch_name = g.config.character_name.trim().to_string();
                let ledger_league = g
                    .character_gear
                    .as_ref()
                    .map(|s| s.league.clone())
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| g.config.league.clone());
                if !ch_name.is_empty() && !ledger_league.trim().is_empty() {
                    match self.db.remove_character_manual_viscera(
                        &ledger_league,
                        &ch_name,
                        &slot_id,
                    ) {
                        Ok(manual_list) => {
                            apply_manual_viscera_state(
                                &mut g,
                                &self.db,
                                &ledger_league,
                                &ch_name,
                                manual_list,
                            );
                            let slot_lbl =
                                crate::trade_pricing::friendly_slot_label(&slot_id);
                            g.viscera_import_notice = Some((
                                format!("Removed {slot_lbl} Viscera slot."),
                                false,
                            ));
                        }
                        Err(err) => {
                            g.viscera_import_notice = Some((
                                format!("Could not remove Viscera: {err}"),
                                true,
                            ));
                        }
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::ImportVisceraFromPob(raw_input) => {
            let trimmed = raw_input.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let (ch_name, ledger_league) = {
                let mut g = self.handle.state.lock();
                let ch = g.config.character_name.trim().to_string();
                let lg = g
                    .character_gear
                    .as_ref()
                    .map(|s| s.league.clone())
                    .filter(|l| !l.trim().is_empty())
                    .unwrap_or_else(|| g.config.league.clone());
                if ch.is_empty() || lg.trim().is_empty() {
                    g.viscera_import_notice = Some((
                        "Select a character and league first.".to_string(),
                        true,
                    ));
                    drop(g);
                    self.handle.request_repaint();
                    return;
                }
                g.viscera_import_busy = true;
                g.viscera_import_notice = Some(("Importing Viscera from PoB...".to_string(), false));
                (ch, lg)
            };
            self.handle.request_repaint();

            let tx = self.handle.cmd_tx.clone();
            let http_c = self.http_pool.clone();
            tokio::spawn(async move {
                let res = async move {
                    let code = if let Some(raw_url) =
                        crate::viscera::extract_pobb_in_raw_url(&trimmed)
                    {
                        let resp = http_c
                            .get(&raw_url)
                            .header(
                                reqwest::header::USER_AGENT,
                                crate::app_info::GGG_USER_AGENT,
                            )
                            .timeout(std::time::Duration::from_secs(15))
                            .send()
                            .await
                            .map_err(|e| format!("Failed fetching pobb.in: {e}"))?;
                        if !resp.status().is_success() {
                            return Err(format!(
                                "pobb.in returned HTTP {}",
                                resp.status().as_u16()
                            ));
                        }
                        resp.text()
                            .await
                            .map_err(|e| format!("Failed reading pobb.in body: {e}"))?
                    } else {
                        trimmed
                    };
                    crate::viscera::parse_pob_viscera_from_code(&code)
                        .map_err(|e| format!("{e:#}"))
                }
                .await;
                let _ = tx.send(TrackerCommand::PobVisceraImportFinished {
                    character_name: ch_name,
                    league: ledger_league,
                    result: res,
                });
            });
        }
        TrackerCommand::PobVisceraImportFinished {
            character_name,
            league,
            result,
        } => {
            {
                let mut g = self.handle.state.lock();
                g.viscera_import_busy = false;
                if g.config
                    .character_name
                    .eq_ignore_ascii_case(&character_name)
                {
                    match result {
                        Ok(mut items) => {
                            if items.is_empty() {
                                g.viscera_import_notice = Some((
                                    "No equipped Wickerman Viscera found in that PoB build."
                                        .to_string(),
                                    true,
                                ));
                            } else {
                                let count = items.len();
                                for it in &mut items {
                                    resolve_viscera_icon(&g, it);
                                }
                                match self.db.upsert_character_manual_viscera(
                                    &league,
                                    &character_name,
                                    &items,
                                ) {
                                    Ok(manual_list) => {
                                        apply_manual_viscera_state(
                                            &mut g,
                                            &self.db,
                                            &league,
                                            &character_name,
                                            manual_list,
                                        );
                                        g.viscera_import_notice = Some((
                                            format!(
                                                "Imported {count} Viscera from PoB."
                                            ),
                                            false,
                                        ));
                                        g.status_banner = format!(
                                            "Imported {count} equipped Viscera from PoB for {character_name}."
                                        );
                                    }
                                    Err(err) => {
                                        g.viscera_import_notice = Some((
                                            format!(
                                                "Could not save imported Viscera: {err}"
                                            ),
                                            true,
                                        ));
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            g.viscera_import_notice =
                                Some((format!("PoB import failed: {err}"), true));
                        }
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::CharacterUniqueEstimateUpdated {
            character_name,
            item_id,
            progress,
            outcome,
        } => {
            {
                let mut g = self.handle.state.lock();
                if g.config
                    .character_name
                    .eq_ignore_ascii_case(&character_name)
                {
                    if let Some((completed, total)) = progress {
                        g.character_unique_progress = Some((completed, total));
                    }
                    let ledger_league = g
                        .character_gear
                        .as_ref()
                        .map(|s| s.league.clone())
                        .filter(|l| !l.trim().is_empty())
                        .unwrap_or_else(|| g.config.league.clone());
                    let rate_err = mutate_character_estimate_row(
                        &mut g,
                        &item_id,
                        true,
                        |row| {
                            row.checking = false;
                            match &outcome {
                                Ok(out) => {
                                    let had_saved = row.trade_chaos.is_some();
                                    if out.trade_chaos.is_some() || !had_saved {
                                        row.trade_chaos = out.trade_chaos;
                                        row.trade_listing_count = out.listing_count;
                                        row.trade_query_url = out.query_url.clone();
                                        row.last_queried_mods =
                                            out.matched_mods.clone();
                                        row.source = out.source;
                                        row.note = out.note.clone();
                                    } else {
                                        row.trade_query_url = out.query_url.clone();
                                        row.note = "0 listings for strict filter · kept saved estimate".to_string();
                                    }
                                    row.error = None;
                                    let _ = self.db.save_character_gear_trade_estimate(
                                        &ledger_league,
                                        &character_name,
                                        &item_id,
                                        out.trade_chaos,
                                        out.listing_count,
                                        out.query_url.as_deref(),
                                        &out.note,
                                    );
                                    None
                                }
                                Err(err) => {
                                    row.error = Some(err.clone());
                                    row.note = if row.ninja_chaos.is_some() {
                                        "Trade lookup failed · using poe.ninja"
                                            .to_string()
                                    } else {
                                        "Trade lookup failed".to_string()
                                    };
                                    if err.contains("429")
                                        || err.contains("rate limit")
                                    {
                                        Some(err.clone())
                                    } else {
                                        None
                                    }
                                }
                            }
                        },
                    );
                    if let Some(err) = rate_err {
                        g.status_banner = err;
                    }
                    if outcome.is_ok() {
                        reload_gear_events_state(&mut g, &self.db, &ledger_league);
                    }
                    refresh_build_approx(&mut g, &self.db);
                    let still_checking = g.character_unique_estimating
                        || g.character_unique_estimates.iter().any(|r| r.checking)
                        || g.character_gem_estimates.iter().any(|r| r.checking)
                        || g.character_viscera_estimates.iter().any(|r| r.checking);
                    if !still_checking {
                        g.trade_busy_message = None;
                    }
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::CharacterUniqueEstimateFinished {
            character_name,
            item_ids,
            cancelled,
            kind,
        } => {
            {
                let mut g = self.handle.state.lock();
                if g.config
                    .character_name
                    .eq_ignore_ascii_case(&character_name)
                {
                    g.character_unique_estimating = false;
                    g.character_unique_progress = None;
                    {
                        let list = Arc::make_mut(&mut g.character_unique_estimates);
                        for row in list.iter_mut() {
                            if item_ids.iter().any(|id| id == &row.item_id) {
                                row.checking = false;
                            }
                        }
                    }
                    {
                        let list = Arc::make_mut(&mut g.character_gem_estimates);
                        for row in list.iter_mut() {
                            if item_ids.iter().any(|id| id == &row.item_id) {
                                row.checking = false;
                            }
                        }
                    }
                    {
                        let list = Arc::make_mut(&mut g.character_viscera_estimates);
                        for row in list.iter_mut() {
                            if item_ids.iter().any(|id| id == &row.item_id) {
                                row.checking = false;
                            }
                        }
                    }
                    if !g.character_unique_estimates.iter().any(|r| r.checking)
                        && !g.character_gem_estimates.iter().any(|r| r.checking)
                        && !g.character_viscera_estimates.iter().any(|r| r.checking)
                    {
                        g.trade_busy_message = None;
                    }
                    let (kind_lbl, cap_lbl) = match kind {
                        BatchEstimateKind::Gear => ("gear", "Gear"),
                        BatchEstimateKind::Gems => ("gem", "Gem"),
                        BatchEstimateKind::Viscera => ("viscera", "Viscera"),
                    };
                    g.status_banner = if cancelled {
                        format!("{cap_lbl} Trade estimation cancelled.")
                    } else {
                        format!(
                            "Finished Trade {kind_lbl} price estimates for {character_name}."
                        )
                    };
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::SelectCharacter(char_name) => {
            let trimmed = char_name.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let cfg_to_save = {
                let mut g = self.handle.state.lock();
                let changed = !g.config.character_name.eq_ignore_ascii_case(&trimmed);
                g.config.character_name = trimmed.clone();
                let mut restored_from_cache = false;
                if changed {
                    self.handle.cancel_unique_estimates();
                    restored_from_cache =
                        restore_cached_character_view(&mut g, &self.db, &self.unique_rolls);
                }
                g.status_banner = if restored_from_cache {
                    format!(
                        "Switched active character to {trimmed} (loaded saved equipment & price estimates)."
                    )
                } else {
                    format!("Switched active character to {trimmed}.")
                };
                g.config.clone()
            };
            let _ = save_config(&cfg_to_save);
            self.handle.request_repaint();
        }
            _ => unreachable!(),
        }
    }
}
