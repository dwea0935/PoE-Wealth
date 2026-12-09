//! Account authentication (WebLogin POESESSID, OAuth 2.1 PKCE), settings persistence, and disconnect.

use chrono::Utc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::config::{history_path, save_config, save_oauth_tokens, save_poesessid, AppConfig};
use crate::login_window::spawn_and_await_login_window;

use super::character_service::{reload_gear_events_state, restore_cached_character_view};
use super::goals_service::spawn_goal_details_fetch;
use super::poe2_service::rebuild_poe2_available_leagues;
use super::pricing_service::rebuild_available_leagues;
use super::stash_service::{reload_valuation_from_db, set_busy};
use super::valuation::{detect_active_session_anchor, recompute_session_from_snapshots};
use super::{SnapshotArchiveLru, TrackerCommand, TrackerRuntime, MAX_LOADED_SNAPSHOT_HEADERS};

impl TrackerRuntime {
    pub(super) async fn handle_auth_command(&mut self, cmd: TrackerCommand) {
        match cmd {
        TrackerCommand::SaveSettings { mut config, new_poesessid } => {
            let (prev_log, prev_league, prev_account, prev_char, was_bound) = {
                let g = self.handle.state.lock();
                (
                    g.config.client_log_path.clone(),
                    g.config.league.clone(),
                    g.config.account_name.clone(),
                    g.config.character_name.clone(),
                    g.is_account_bound(),
                )
            };
            let account_changed = !config
                .account_name
                .trim()
                .eq_ignore_ascii_case(prev_account.trim());
            if account_changed {
                // Newly attached/switched account: uncheck all tabs before any tab queries run
                config.tracked_tab_ids.clear();
                config.sync_all_tabs = false;
            }
            if let Some(raw_sess) = new_poesessid {
                if let Err(err) = save_poesessid(&raw_sess) {
                    self.handle.state.lock().last_error =
                        Some(format!("Failed saving session key: {err}"));
                } else {
                    self.poesessid = raw_sess.trim().to_string();
                }
            }
            let mut stale_goals_after_switch: Vec<i64> = Vec::new();
            if let Err(err) = save_config(&config) {
                self.handle.state.lock().last_error =
                    Some(format!("Failed saving config: {err}"));
            } else {
                let mut g = self.handle.state.lock();
                let league_changed = config.league != prev_league;
                let snap_interval_changed =
                    config.auto_snapshot_mins != g.config.auto_snapshot_mins;
                let price_interval_changed =
                    config.auto_price_refresh_mins != g.config.auto_price_refresh_mins;
                g.config = config.clone();
                g.poesessid_configured = !self.poesessid.is_empty();
                if !was_bound && g.is_account_bound() {
                    g.onboarding_jump_to_stash_seq =
                        g.onboarding_jump_to_stash_seq.saturating_add(1);
                }
                if snap_interval_changed {
                    self.mins_since_auto_stash = 0;
                    g.next_auto_snapshot_at = (config.auto_snapshot_mins > 0).then(|| {
                        Utc::now()
                            + chrono::Duration::minutes(config.auto_snapshot_mins as i64)
                    });
                }
                if price_interval_changed {
                    self.mins_since_price_refresh = 0;
                    g.next_price_refresh_at =
                        (config.auto_price_refresh_mins > 0).then(|| {
                            Utc::now()
                                + chrono::Duration::minutes(
                                    config.auto_price_refresh_mins as i64,
                                )
                        });
                }
                if league_changed {
                    let db_p = PathBuf::from(&g.db_path);
                    g.price_spike_guards = Arc::new(
                        self.db.load_price_spike_guards(&config.league)
                            .unwrap_or_default(),
                    );
                    g.pending_price_spikes = Arc::new(Vec::new());
                    g.active_spike_badges = Arc::new(HashMap::new());
                    g.stash_tabs =
                        Arc::new(self.db.load_stash_tabs(&config.league).unwrap_or_default());
                    let _ = self.db
                        .backfill_and_repair_snapshot_build_characters(&config.league);
                    g.snapshots = Arc::new(
                        self.db.load_economy_snapshots(
                            &config.league,
                            MAX_LOADED_SNAPSHOT_HEADERS,
                        )
                        .unwrap_or_default(),
                    );
                    g.archived_detail_cache = Arc::new(SnapshotArchiveLru::default());
                    g.filtered_spikes_by_snapshot = Arc::new(
                        self.db.load_filtered_spikes_for_league(&config.league)
                            .unwrap_or_default(),
                    );
                    reload_gear_events_state(&mut g, &self.db, &config.league);
                    g.char_snapshot_queued = g.queued_gear_snapshot_events > 0;
                    let (anchor_ts, anchor_base) =
                        detect_active_session_anchor(&g.snapshots, Utc::now());
                    g.session_started_at = anchor_ts;
                    g.session_baseline_chaos = anchor_base;
                    recompute_session_from_snapshots(&mut g);
                    let loaded_goals =
                        self.db.load_goals(&config.league).unwrap_or_default();
                    stale_goals_after_switch = loaded_goals
                        .iter()
                        .filter(|goal| crate::goals::goal_needs_refresh(goal))
                        .map(|goal| goal.id)
                        .collect();
                    g.goals = Arc::new(loaded_goals);
                    g.last_stash_sync = self.db.last_stash_sync_time(&config.league);
                    g.db_stats = self.db.db_stats(&config.league, Some(&db_p));
                    rebuild_available_leagues(&mut g);
                }
                if league_changed
                    || !config.character_name.eq_ignore_ascii_case(&prev_char)
                {
                    self.handle.cancel_unique_estimates();
                    let _ = restore_cached_character_view(&mut g, &self.db, &self.unique_rolls);
                }
                reload_valuation_from_db(&mut g, &self.db);
                g.status_banner = "Settings saved locally.".to_string();
                g.last_error = None;
            }
            for gid in stale_goals_after_switch {
                spawn_goal_details_fetch(&self.handle, gid, &self.http_pool);
            }
            if config.client_log_path != prev_log {
                self.restart_client_log_watcher(
                    super::commands::GameEdition::Poe1,
                    &config.client_log_path,
                );
            }
            if config.league != prev_league || account_changed {
                self.handle.bump_epoch();
                self.handle.cancel_stash_sync();
                self.handle.cancel_unique_estimates();
                if config.league != prev_league {
                    let _ = self.handle
                        .cmd_tx
                        .send(TrackerCommand::RefreshPrices { force: false });
                }
                if !self.poesessid.is_empty() && !config.account_name.trim().is_empty() {
                    if account_changed {
                        let _ = self.handle.cmd_tx.send(TrackerCommand::FetchCharacters);
                    }
                    let _ = self.handle.cmd_tx.send(TrackerCommand::FetchStashTabList);
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::LaunchWebLogin => {
            if self.login_in_flight {
                return;
            }
            self.login_in_flight = true;
            {
                let mut g = self.handle.state.lock();
                g.last_error = None;
                g.busy_message = Some("Waiting for Path of Exile sign-in...".to_string());
            }
            self.handle.request_repaint();

            let tx = self.handle.cmd_tx.clone();
            tokio::spawn(async move {
                let res = spawn_and_await_login_window().await;
                let _ = tx.send(TrackerCommand::WebLoginCompleted(res));
            });
        }
        TrackerCommand::WebLoginCompleted(result) => {
            self.login_in_flight = false;
            if !self.handle.is_stash_sync_running() {
                set_busy(&self.handle, None);
            }
            match result {
                Ok(Some(login)) => {
                    if let Err(err) = save_poesessid(&login.poesessid) {
                        self.handle.state.lock().last_error =
                            Some(format!("Failed saving session key: {err}"));
                    } else {
                        self.poesessid = login.poesessid.trim().to_string();
                        let should_fetch = {
                            let mut g = self.handle.state.lock();
                            let was_bound = g.is_account_bound();
                            g.poesessid_configured = !self.poesessid.is_empty();
                            g.last_error = None;
                            let mut acct_changed = false;
                            if let Some(acct) = login.account_name {
                                if !acct.trim().is_empty() {
                                    acct_changed = g.config.account_name.trim().is_empty()
                                        || !g
                                            .config
                                            .account_name
                                            .eq_ignore_ascii_case(acct.trim());
                                    g.config.account_name = acct.trim().to_string();
                                    if acct_changed {
                                        self.handle.bump_epoch();
                                        self.handle.cancel_stash_sync();
                                        self.handle.cancel_unique_estimates();
                                        // Fresh account attach: list all tabs once and leave ALL unchecked
                                        // so we never burn GGG quota querying empty tabs automatically!
                                        g.config.tracked_tab_ids.clear();
                                        g.config.sync_all_tabs = false;
                                    }
                                    let _ = save_config(&g.config);
                                }
                            }
                            if (!was_bound || acct_changed) && g.is_account_bound() {
                                g.onboarding_jump_to_stash_seq =
                                    g.onboarding_jump_to_stash_seq.saturating_add(1);
                            }
                            let acct_disp = if g.config.account_name.is_empty() {
                                "Path of Exile".to_string()
                            } else {
                                g.config.account_name.clone()
                            };
                            g.status_banner = format!(
                                "Signed in as {acct_disp}. Select stash tabs to query."
                            );
                            if !g.oauth_connected {
                                g.poe2_status_banner = format!(
                                    "Shared GGG account linked ({acct_disp})."
                                );
                            }
                            !g.config.account_name.trim().is_empty()
                        };
                        if should_fetch {
                            let _ = self.handle.cmd_tx.send(TrackerCommand::FetchCharacters);
                            let _ =
                                self.handle.cmd_tx.send(TrackerCommand::FetchStashTabList);
                        }
                    }
                }
                Ok(None) => {
                    let mut g = self.handle.state.lock();
                    g.status_banner =
                        "Sign-in window closed without authenticating.".to_string();
                }
                Err(msg) => {
                    let mut g = self.handle.state.lock();
                    g.last_error = Some(msg);
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::DisconnectAccount => {
            self.handle.bump_epoch();
            self.handle.cancel_stash_sync();
            self.handle.cancel_unique_estimates();
            self.handle.cancel_oauth_login();
            self.poesessid.clear();
            self.oauth_tokens = None;
            let _ = save_poesessid("");
            let _ = save_oauth_tokens(None);
            let _ = self.db.clear_all_data();
            let _ = std::fs::remove_file(history_path());

            let mut fresh_cfg = AppConfig::default();
            {
                let mut g = self.handle.state.lock();
                if let Some(cur) = g.league_catalog.current_challenge.clone() {
                    fresh_cfg.league = cur;
                }
                if let Some(cur2) = g.poe2_league_catalog.current_challenge.clone() {
                    fresh_cfg.poe2_league = cur2;
                }
                let db_p = PathBuf::from(&g.db_path);
                g.config = fresh_cfg.clone();
                g.poesessid_configured = false;
                g.oauth_connected = false;
                g.oauth_in_flight = false;
                g.oauth_account_name.clear();
                g.oauth_error = None;
                g.poe2_account_leagues.clear();
                g.poe2_characters = Arc::new(Vec::new());
                g.poe2_characters_loading = false;
                g.poe2_goals = Arc::new(Vec::new());
                g.poe2_tabs = Arc::new(Vec::new());
                g.poe2_raw_items = Arc::new(Vec::new());
                g.poe2_priced_items = Arc::new(Vec::new());
                g.poe2_total_exalted = 0.0;
                g.poe2_category_totals = Arc::new(Vec::new());
                g.poe2_snapshots = Arc::new(Vec::new());
                g.poe2_net_worth_history = Arc::new(Vec::new());
                g.poe2_parsing_screenshot = false;
                g.poe2_pending_parse = None;
                g.poe2_parse_error = None;
                g.characters = Arc::new(Vec::new());
                g.character_gear = None;
                g.character_gear_loading = false;
                g.character_gear_error = None;
                g.character_unique_estimates = Arc::new(Vec::new());
                g.character_gem_estimates = Arc::new(Vec::new());
                g.character_viscera_estimates = Arc::new(Vec::new());
                g.pending_gear_upgrades = Arc::new(Vec::new());
                g.gear_upgrade_history = Arc::new(Vec::new());
                g.queued_gear_snapshot_events = 0;
                g.char_snapshot_queued = false;
                g.build_approx_chaos = 0.0;
                g.build_approx_priced = 0;
                g.build_approx_total = 0;
                g.build_gear_chaos = 0.0;
                g.build_gear_priced = 0;
                g.build_gear_total = 0;
                g.build_gems_chaos = 0.0;
                g.build_gems_priced = 0;
                g.build_gems_total = 0;
                g.build_viscera_chaos = 0.0;
                g.build_viscera_priced = 0;
                g.build_viscera_total = 0;
                g.character_unique_estimating = false;
                g.character_unique_progress = None;
                g.character_unique_error = None;
                g.viscera_import_busy = false;
                g.viscera_import_notice = None;
                g.stash_tabs = Arc::new(Vec::new());
                g.tab_item_counts = Arc::new(HashMap::new());
                g.price_spike_guards = Arc::new(HashMap::new());
                g.pending_price_spikes = Arc::new(Vec::new());
                g.active_spike_badges = Arc::new(HashMap::new());
                g.items = Arc::new(Vec::new());
                g.items_gen = g.items_gen.wrapping_add(1);
                g.category_totals = Arc::new(Vec::new());
                g.stash_chaos = 0.0;
                g.backpack_chaos = 0.0;
                g.total_chaos = 0.0;
                g.character_item_count = 0;
                g.net_worth_history = Arc::new(Vec::new());
                g.snapshots = Arc::new(Vec::new());
                g.snapshots_gen = g.snapshots_gen.wrapping_add(1);
                g.archived_detail_cache = Arc::new(SnapshotArchiveLru::default());
                g.filtered_spikes_by_snapshot = Arc::new(HashMap::new());
                g.goals = Arc::new(Vec::new());
                g.session_started_at = Utc::now();
                g.session_baseline_chaos = 0.0;
                g.session_profit_chaos = 0.0;
                g.session_elapsed_secs = 0;
                g.hourly_rate_chaos = 0.0;
                g.last_stash_sync = None;
                g.busy_message = None;
                g.sync_progress = None;
                g.last_error = None;
                g.db_stats = self.db.db_stats(&fresh_cfg.league, Some(&db_p));
                rebuild_available_leagues(&mut g);
                rebuild_poe2_available_leagues(&mut g);
                g.account_reset_seq = g.account_reset_seq.saturating_add(1);
                g.status_banner =
                    "Account disconnected. Sign in with Path of Exile to begin."
                        .to_string();
                g.poe2_status_banner =
                    "Account disconnected. Sign in with Path of Exile to begin."
                        .to_string();
            }
            let _ = save_config(&fresh_cfg);
            let _ = self.handle
                .cmd_tx
                .send(TrackerCommand::RefreshPrices { force: false });
            self.handle.request_repaint();
        }
        TrackerCommand::LaunchOAuthLogin => {
            if self.oauth_in_flight {
                return;
            }
            let cid = crate::oauth::effective_client_id();
            if cid.is_empty() {
                let mut g = self.handle.state.lock();
                g.oauth_error = Some(
                    "GGG OAuth 2.1 is not enabled in this build yet."
                        .to_string(),
                );
                drop(g);
                self.handle.request_repaint();
                return;
            }
            self.oauth_in_flight = true;
            self.handle.oauth_cancel.store(false, Ordering::Relaxed);
            {
                let mut g = self.handle.state.lock();
                g.oauth_in_flight = true;
                g.oauth_error = None;
                g.poe2_status_banner =
                    "Waiting for Path of Exile OAuth 2.1 sign-in in browser..."
                        .to_string();
            }
            self.handle.request_repaint();
            let cancel = Arc::clone(&self.handle.oauth_cancel);
            let tx = self.handle.cmd_tx.clone();
            let http_c = self.http_pool.clone();
            tokio::spawn(async move {
                let res =
                    crate::oauth::run_ggg_oauth_pkce_flow(&http_c, &cid, cancel)
                        .await
                        .map(Box::new)
                        .map_err(|e| format!("{e:#}"));
                let _ = tx.send(TrackerCommand::OAuthLoginCompleted(res));
            });
        }
        TrackerCommand::CancelOAuthLogin => {
            self.handle.cancel_oauth_login();
            let mut g = self.handle.state.lock();
            g.poe2_status_banner = "Cancelling Path of Exile OAuth sign-in...".to_string();
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::OAuthLoginCompleted(result) => {
            self.oauth_in_flight = false;
            match result {
                Ok(bundle_box) => {
                    let bundle = *bundle_box;
                    if let Err(err) = save_oauth_tokens(Some(&bundle)) {
                        let mut g = self.handle.state.lock();
                        g.oauth_in_flight = false;
                        g.oauth_error =
                            Some(format!("Failed saving OAuth token file: {err}"));
                    } else {
                        let acct_name = bundle.account_name.trim().to_string();
                        self.oauth_tokens = Some(bundle);
                        {
                            let mut g = self.handle.state.lock();
                            g.oauth_connected = true;
                            g.oauth_in_flight = false;
                            g.oauth_error = None;
                            if !acct_name.is_empty() {
                                g.oauth_account_name = acct_name.clone();
                                if g.config.account_name.trim().is_empty() {
                                    g.config.account_name = acct_name;
                                    let _ = save_config(&g.config);
                                }
                            }
                            g.poe2_status_banner =
                                "OAuth 2.1 connected. Fetching PoE 2 leagues and characters..."
                                    .to_string();
                        }
                        let _ = self.handle.cmd_tx.send(TrackerCommand::FetchPoe2Characters);
                    }
                }
                Err(msg) => {
                    let mut g = self.handle.state.lock();
                    g.oauth_in_flight = false;
                    g.oauth_error = Some(msg);
                    g.poe2_status_banner =
                        "OAuth 2.1 sign-in did not complete.".to_string();
                }
            }
            self.handle.request_repaint();
        }
            _ => unreachable!(),
        }
    }
}
