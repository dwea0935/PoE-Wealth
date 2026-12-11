//! Reactive background tracker runtime (`TrackerHandle`, `TrackerRuntime`) coordinating
//! PoE 1 & PoE 2 stash sync, pricing, goals, character gear estimation, auth, and `Client.txt` watching.

mod auth_service;
mod character_service;
mod commands;
mod goals_service;
mod poe2_service;
mod pricing_service;
mod stash_service;
mod state;
mod valuation;

#[cfg(any(test, feature = "test-fixtures"))]
mod test_fixtures;
#[cfg(test)]
mod tests;

use anyhow::Result;
use chrono::Utc;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot, Notify};

use crate::client_log::{spawn_client_log_watcher, ZoneEvent};
use crate::config::{
    database_path, history_path, load_config, load_oauth_tokens, load_poesessid,
    load_screenshot_consent, load_window_ini, save_config, GameMode,
};
use crate::db::WealthDb;
pub use poe_core::models::snapshot::*;
use crate::goals::poe2_goal_db_league_key;
use crate::oauth::OAuthTokenBundle;
use crate::poe2_api::{build_poe2_sorted_league_list, Poe2LeagueCatalog};
use crate::poe2_pricing::{resolve_poe2_pricing_league, Poe2PriceTable};
use crate::poe_api::PoeApiClient;
use crate::pricing::{build_sorted_league_list, resolve_pricing_league, LeagueCatalog, PriceTable};
use crate::rate_limit::GggRateLimiter;
use crate::trade_pricing::{TradePriceClient, UniqueRollIndex};
use crate::updater::UpdateInstallStatus;

pub use character_service::BatchEstimateKind;
pub use commands::TrackerCommand;
pub use state::{
    analyze_snapshot_divergence, spike_badge_lookup_key, ItemSpikeBadge, PendingPriceSpike,
    Poe2PricedRow, PricedItemRow, SnapshotWatchdogNotice, SyncProgress, TrackerState,
};
pub use valuation::{
    build_raw_economy_baseline_guarded, diff_economy_price_changes, diff_economy_snapshots,
};
#[cfg(test)]
pub use valuation::{build_economy_baseline, build_raw_economy_baseline};

#[cfg(test)]
pub(crate) use valuation::collect_snapshot_filtered_spikes;
pub(crate) use valuation::auto_repair_historical_ceiling_spikes;

#[allow(unused_imports)]
use character_service::{
    apply_manual_viscera_state, backfill_viscera_icons_from_prices, find_character_item_by_id,
    merge_manual_viscera_into_snapshot, merge_previous_estimates, mutate_character_estimate_row,
    persist_gear_row_prefs, refresh_build_approx, reload_gear_events_state, resolve_viscera_icon,
    restore_cached_character_view, spawn_batch_character_estimates,
};
#[allow(unused_imports)]
use goals_service::{
    check_and_fire_goal_notifications, check_and_fire_poe2_goal_notifications,
    spawn_goal_details_fetch, spawn_poe2_goal_details_fetch, stale_poe2_goal_ids_for_prices,
};
#[allow(unused_imports)]
use poe2_service::{
    build_poe2_snapshot_entries, pick_default_poe2_character, rebuild_poe2_available_leagues,
    reload_poe2_items_only_from_db, reload_poe2_snapshots_only_from_db, reload_poe2_stash_from_db,
};
#[allow(unused_imports)]
use pricing_service::rebuild_available_leagues;
#[allow(unused_imports)]
use stash_service::{
    refresh_snapshots_state_from_db, refresh_tracked_stash_flow, reload_valuation_from_db,
    set_busy, set_sync_status,
};
#[allow(unused_imports)]
use valuation::{
    detect_active_session_anchor, is_legacy_baseline, raw_baseline_identity_and_label,
    recompute_session_from_snapshots, recompute_valuation, sync_price_spike_guards_for_stash,
};

pub type RepaintCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
pub struct TrackerHandle {
    pub state: Arc<Mutex<TrackerState>>,
    pub cmd_tx: mpsc::UnboundedSender<TrackerCommand>,
    pub limiter: GggRateLimiter,
    pub trade_search_limiter: GggRateLimiter,
    pub trade_fetch_limiter: GggRateLimiter,
    repaint_fn: Arc<Mutex<Option<RepaintCallback>>>,
    sync_cancel: Arc<AtomicBool>,
    sync_running: Arc<AtomicBool>,
    unique_est_cancel: Arc<AtomicBool>,
    oauth_cancel: Arc<AtomicBool>,
    account_epoch: Arc<AtomicU64>,
    archive_req_seq: Arc<AtomicU64>,
    active_game_mode: Arc<AtomicU8>,
    game_mode_notify: Arc<Notify>,
}

impl TrackerHandle {
    pub fn active_game_mode(&self) -> GameMode {
        if self.active_game_mode.load(Ordering::Relaxed) == 1 {
            GameMode::Poe2
        } else {
            GameMode::Poe1
        }
    }

    pub fn set_active_game_mode(&self, mode: GameMode) {
        let next = match mode {
            GameMode::Poe1 => 0u8,
            GameMode::Poe2 => 1u8,
        };
        let prev = self.active_game_mode.swap(next, Ordering::AcqRel);
        if prev != next {
            self.game_mode_notify.notify_one();
        }
    }
    pub fn set_repaint_callback(&self, cb: impl Fn() + Send + Sync + 'static) {
        *self.repaint_fn.lock() = Some(Arc::new(cb));
    }

    pub fn request_repaint(&self) {
        let cb = self.repaint_fn.lock().clone();
        if let Some(f) = cb {
            f();
        }
    }

    pub fn send(&self, cmd: TrackerCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn is_stash_sync_running(&self) -> bool {
        self.sync_running.load(Ordering::Relaxed)
    }

    pub fn cancel_stash_sync(&self) {
        self.sync_cancel.store(true, Ordering::Relaxed);
        self.request_repaint();
    }

    pub fn cancel_unique_estimates(&self) {
        self.unique_est_cancel.store(true, Ordering::Relaxed);
        self.request_repaint();
    }

    pub fn cancel_oauth_login(&self) {
        self.oauth_cancel.store(true, Ordering::Relaxed);
        self.request_repaint();
    }

    pub fn current_epoch(&self) -> u64 {
        self.account_epoch.load(Ordering::SeqCst)
    }

    pub fn bump_epoch(&self) -> u64 {
        self.account_epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Dispatches a latest-wins background decompression request for up to 8 archived snapshots,
    /// automatically invalidating any older in-flight scrollbar prefetch requests.
    pub fn request_archived_snapshots(&self, mut requests: Vec<(i64, u8)>) -> u64 {
        requests.truncate(8);
        let seq = self.archive_req_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self
            .cmd_tx
            .send(TrackerCommand::RequestArchivedSnapshotDetails {
                req_seq: seq,
                requests,
            });
        seq
    }

}

pub fn spawn_tracker() -> Result<TrackerHandle> {
    let config = load_config();
    let sess = load_poesessid();
    let oauth_tokens = load_oauth_tokens();
    let db_file = database_path();
    let db = WealthDb::open(&db_file)?;
    db.migrate_legacy_jsonl(&config.league, &history_path());
    let db_stats = db
        .maintain_snapshots(&config.league, Utc::now(), Some(&db_file), false)
        .unwrap_or_else(|_| db.db_stats(&config.league, Some(&db_file)));

    let init_catalog = LeagueCatalog::default();
    let fallback_init_league = resolve_pricing_league(&config.league, &init_catalog);
    let cached_prices = PriceTable::load_cached(&config.league, 60)
        .or_else(|| PriceTable::load_cached(&fallback_init_league, 60))
        .unwrap_or_else(|| PriceTable {
            league: config.league.clone(),
            ..PriceTable::default()
        });
    let characters = db.load_characters().unwrap_or_default();
    let poe2_characters = db.load_poe2_characters().unwrap_or_default();
    let init_oauth_connected = oauth_tokens
        .as_ref()
        .map(|b| b.is_access_valid() || b.can_refresh())
        .unwrap_or(false);
    let init_oauth_account = oauth_tokens
        .as_ref()
        .map(|b| b.account_name.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    let init_poe2_catalog = Poe2LeagueCatalog::default();
    let init_poe2_price_league =
        resolve_poe2_pricing_league(&config.poe2_league, &init_poe2_catalog);
    let cached_poe2_prices = Poe2PriceTable::load_cached(&init_poe2_price_league, 60)
        .unwrap_or_else(|| Poe2PriceTable {
            league: init_poe2_price_league.clone(),
            ..Poe2PriceTable::default()
        });
    let init_poe2_available_leagues = build_poe2_sorted_league_list(
        &init_poe2_catalog,
        &poe2_characters,
        &[],
        &config.poe2_league,
    );
    let init_poe2_banner = if init_oauth_connected {
        if !poe2_characters.is_empty() {
            format!(
                "OAuth 2.1 connected ({} cached PoE 2 characters).",
                poe2_characters.len()
            )
        } else {
            "OAuth 2.1 connected. Loading PoE 2 leagues and characters...".to_string()
        }
    } else if !sess.is_empty() && !config.account_name.trim().is_empty() {
        format!(
            "Shared GGG account linked ({}). Loading live PoE 2 leagues...",
            config.account_name
        )
    } else {
        "Ready. Open PoE 2 Settings to sign in with Path of Exile.".to_string()
    };
    let stash_tabs = db.load_stash_tabs(&config.league).unwrap_or_default();
    let tab_item_counts = db.load_tab_item_counts(&config.league).unwrap_or_default();
    let allowed_tabs: HashSet<String> = config.tracked_tab_ids.iter().cloned().collect();
    let stash_items = db
        .load_stash_items_for_tabs(&config.league, Some(&allowed_tabs))
        .unwrap_or_default();
    let _ = db.backfill_and_repair_snapshot_build_characters(&config.league);
    let snapshots = db
        .load_economy_snapshots(&config.league, MAX_LOADED_SNAPSHOT_HEADERS)
        .unwrap_or_default();
    let net_worth_history: Vec<NetWorthPoint> = snapshots
        .iter()
        .map(EconomySnapshot::to_net_worth_point)
        .collect();
    let goals = db.load_goals(&config.league).unwrap_or_default();
    let stale_goal_ids: Vec<i64> = goals
        .iter()
        .filter(|g| crate::goals::goal_needs_refresh(g))
        .map(|g| g.id)
        .collect();
    let poe2_goals = db
        .load_goals(&poe2_goal_db_league_key(&config.poe2_league))
        .unwrap_or_default();
    let init_screenshot_consent = load_screenshot_consent();
    let init_poe2_tabs = db.load_poe2_tabs(&config.poe2_league).unwrap_or_default();
    let init_poe2_items = db.load_poe2_items(&config.poe2_league).unwrap_or_default();
    let init_poe2_snapshots = db
        .load_poe2_snapshots(&config.poe2_league)
        .unwrap_or_default();
    let stale_poe2_goal_ids: Vec<i64> = poe2_goals
        .iter()
        .filter(|g| crate::goals::goal_needs_refresh(g))
        .map(|g| g.id)
        .collect();
    let last_stash_sync = db
        .last_stash_sync_time(&config.league)
        .or_else(|| snapshots.last().map(|p| p.timestamp));

    let limiter = GggRateLimiter::new();
    let api = PoeApiClient::new(limiter.clone())?;

    let should_bootstrap_chars =
        !sess.is_empty() && !config.account_name.trim().is_empty() && characters.is_empty();
    let should_bootstrap_tabs =
        !sess.is_empty() && !config.account_name.trim().is_empty() && stash_tabs.is_empty();

    let now_init = Utc::now();
    let next_auto_snapshot_at = (config.auto_snapshot_mins > 0)
        .then(|| now_init + chrono::Duration::minutes(config.auto_snapshot_mins as i64));
    let next_price_refresh_at = (config.auto_price_refresh_mins > 0)
        .then(|| now_init + chrono::Duration::minutes(config.auto_price_refresh_mins as i64));
    // Anchor session to the start of the active contiguous play session (consecutive gaps <= 2h,
    // newest snapshot within 2h of now) so restarting the app preserves live session stats, while
    // `Reset Session` zeroes cleanly on demand.
    let (initial_session_start, initial_session_baseline) =
        detect_active_session_anchor(&snapshots, now_init);

    let init_char_leagues: Vec<String> = characters.iter().map(|c| c.league.clone()).collect();
    let init_available_leagues =
        build_sorted_league_list(&init_catalog, &init_char_leagues, &config.league);

    let trade_search_limiter = GggRateLimiter::new_trade_search();
    let trade_fetch_limiter = GggRateLimiter::new_trade_fetch();
    let init_build = db.compute_character_build_breakdown(&config.league, &config.character_name);
    let init_gear_history = db
        .load_all_character_gear_events(&config.league, 200)
        .unwrap_or_default();
    let init_queued_events = db.count_queued_character_gear_events(&config.league);
    let init_spike_guards = db
        .load_price_spike_guards(&config.league)
        .unwrap_or_default();
    let init_filtered_spikes = db
        .load_filtered_spikes_for_league(&config.league)
        .unwrap_or_default();
    let init_rolls = Arc::new(UniqueRollIndex::load_cached_sync());
    let should_auto_check_updates = config.auto_check_updates;
    let mut init_state = TrackerState {
        poesessid_configured: !sess.is_empty(),
        league_catalog: init_catalog,
        available_leagues: init_available_leagues,
        characters: Arc::new(characters),
        character_gear: None,
        character_gear_loading: false,
        character_gear_error: None,
        character_unique_estimates: Arc::new(Vec::new()),
        character_gem_estimates: Arc::new(Vec::new()),
        character_viscera_estimates: Arc::new(Vec::new()),
        pending_gear_upgrades: Arc::new(Vec::new()),
        gear_upgrade_history: Arc::new(init_gear_history),
        queued_gear_snapshot_events: init_queued_events,
        char_snapshot_queued: init_queued_events > 0,
        build_approx_chaos: init_build.total_chaos(),
        build_approx_priced: init_build.total_priced(),
        build_approx_total: init_build.total_items(),
        build_gear_chaos: init_build.gear_chaos,
        build_gear_priced: init_build.gear_priced,
        build_gear_total: init_build.gear_total,
        build_gems_chaos: init_build.gems_chaos,
        build_gems_priced: init_build.gems_priced,
        build_gems_total: init_build.gems_total,
        build_viscera_chaos: init_build.viscera_chaos,
        build_viscera_priced: init_build.viscera_priced,
        build_viscera_total: init_build.viscera_total,
        character_unique_estimating: false,
        character_unique_progress: None,
        character_unique_error: None,
        viscera_import_busy: false,
        viscera_import_notice: None,
        stash_tabs: Arc::new(stash_tabs),
        tab_item_counts: Arc::new(tab_item_counts),
        prices: Arc::new(cached_prices),
        price_spike_guards: Arc::new(init_spike_guards),
        pending_price_spikes: Arc::new(Vec::new()),
        active_spike_badges: Arc::new(HashMap::new()),
        items: Arc::new(Vec::new()),
        category_totals: Arc::new(Vec::new()),
        stash_chaos: 0.0,
        backpack_chaos: 0.0,
        total_chaos: 0.0,
        character_item_count: 0,
        net_worth_history: Arc::new(net_worth_history),
        snapshots: Arc::new(snapshots),
        archived_detail_cache: Arc::new(SnapshotArchiveLru::default()),
        filtered_spikes_by_snapshot: Arc::new(init_filtered_spikes),
        goals: Arc::new(goals),
        session_started_at: initial_session_start,
        session_baseline_chaos: initial_session_baseline,
        session_profit_chaos: 0.0,
        session_elapsed_secs: 0,
        hourly_rate_chaos: 0.0,
        current_zone: "Waiting for Client.txt...".to_string(),
        in_safe_zone: true,
        next_auto_snapshot_at,
        next_price_refresh_at,
        last_stash_sync,
        busy_message: None,
        sync_progress: None,
        status_banner: if sess.is_empty() {
            "Ready. Open Settings to sign in with Path of Exile".to_string()
        } else if !stash_items.is_empty() {
            format!(
                "Loaded {} cached items from SQLite. Updating poe.ninja prices...",
                stash_items.len()
            )
        } else {
            "Ready. Loading poe.ninja prices...".to_string()
        },
        last_error: None,
        quota: limiter.snapshot(),
        trade_quota: trade_search_limiter.snapshot(),
        trade_busy_message: None,
        db_path: db_file.to_string_lossy().into_owned(),
        db_stats,
        onboarding_jump_to_stash_seq: 0,
        account_reset_seq: 0,
        oauth_connected: init_oauth_connected,
        oauth_in_flight: false,
        oauth_account_name: init_oauth_account,
        oauth_error: None,
        poe2_league_catalog: init_poe2_catalog,
        poe2_account_leagues: Vec::new(),
        poe2_available_leagues: init_poe2_available_leagues,
        poe2_characters: Arc::new(poe2_characters),
        poe2_characters_loading: false,
        poe2_prices: Arc::new(cached_poe2_prices),
        poe2_prices_loading: false,
        poe2_goals: Arc::new(poe2_goals),
        poe2_current_zone: "Waiting for PoE 2 Client.txt...".to_string(),
        poe2_in_safe_zone: true,
        poe2_status_banner: init_poe2_banner,
        screenshot_consent: init_screenshot_consent,
        poe2_tabs: Arc::new(init_poe2_tabs),
        poe2_raw_items: Arc::new(init_poe2_items),
        poe2_priced_items: Arc::new(Vec::new()),
        poe2_total_exalted: 0.0,
        poe2_category_totals: Arc::new(Vec::new()),
        poe2_snapshots: Arc::new(init_poe2_snapshots),
        poe2_net_worth_history: Arc::new(Vec::new()),
        poe2_parsing_screenshot: false,
        poe2_pending_parse: None,
        poe2_parse_seq: 0,
        poe2_last_created_tab: None,
        poe2_parse_error: None,
        poe2_tab_item_counts: Arc::new(HashMap::new()),
        items_gen: 1,
        prices_gen: 1,
        poe2_prices_gen: 1,
        poe2_items_gen: 1,
        snapshots_gen: 1,
        update_status: UpdateInstallStatus::Idle,
        config,
    };
    init_state.recompute_poe2_valuation();

    if !stash_items.is_empty() {
        let _ = auto_repair_historical_ceiling_spikes(&mut init_state, &db, &stash_items);
        let existing_base = db
            .load_snapshot_baseline(&init_state.config.league)
            .unwrap_or_default();
        let dirty_guards =
            sync_price_spike_guards_for_stash(&mut init_state, &stash_items, Some(&existing_base));
        let _ = db.upsert_price_spike_guards(&init_state.config.league, &dirty_guards);
        recompute_valuation(&mut init_state, &stash_items);
        // Only seed/migrate the rolling baseline when non-empty prices are loaded so cold-cache
        // startups never write `unit_chaos = 0.0` across `snapshot_baseline_items`.
        if init_state.prices.total_entries > 0
            && (existing_base.is_empty() || is_legacy_baseline(&existing_base))
        {
            let _ = db.replace_snapshot_baseline(
                &init_state.config.league,
                &build_raw_economy_baseline_guarded(
                    &stash_items,
                    &init_state.prices,
                    &init_state.price_spike_guards,
                ),
            );
        }
    } else if let Some(last_pt) = init_state.net_worth_history.last() {
        init_state.stash_chaos = last_pt.stash_chaos;
        init_state.backpack_chaos = 0.0;
        init_state.total_chaos = last_pt.total_chaos;
    }
    if init_state.snapshots.is_empty() {
        init_state.session_baseline_chaos = init_state.total_chaos;
    } else {
        recompute_session_from_snapshots(&mut init_state);
    }
    let _ = restore_cached_character_view(&mut init_state, &db, &init_rolls);

    let state = Arc::new(Mutex::new(init_state));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let repaint_fn = Arc::new(Mutex::new(None));
    let sync_cancel = Arc::new(AtomicBool::new(false));
    let sync_running = Arc::new(AtomicBool::new(false));
    let unique_est_cancel = Arc::new(AtomicBool::new(false));
    let oauth_cancel = Arc::new(AtomicBool::new(false));
    let account_epoch = Arc::new(AtomicU64::new(0));

    let initial_game_mode = load_window_ini().game_mode;
    let initial_mode_u8 = match initial_game_mode {
        GameMode::Poe1 => 0u8,
        GameMode::Poe2 => 1u8,
    };

    let handle = TrackerHandle {
        state: Arc::clone(&state),
        cmd_tx: cmd_tx.clone(),
        limiter,
        trade_search_limiter,
        trade_fetch_limiter,
        repaint_fn: Arc::clone(&repaint_fn),
        sync_cancel: Arc::clone(&sync_cancel),
        sync_running: Arc::clone(&sync_running),
        unique_est_cancel: Arc::clone(&unique_est_cancel),
        oauth_cancel: Arc::clone(&oauth_cancel),
        account_epoch: Arc::clone(&account_epoch),
        archive_req_seq: Arc::new(AtomicU64::new(0)),
        active_game_mode: Arc::new(AtomicU8::new(initial_mode_u8)),
        game_mode_notify: Arc::new(Notify::new()),
    };

    let worker_handle = handle.clone();
    tokio::spawn(async move {
        TrackerRuntime::run_loop(
            worker_handle,
            api,
            db,
            cmd_rx,
            sess,
            oauth_tokens,
            init_rolls,
        )
        .await;
    });

    // Startup bootstrap: unified leagues catalog (1 shared cached call for both games) + prices
    // strictly for the currently active game edition (inactive game lazy-loads on mode switch).
    let _ = cmd_tx.send(TrackerCommand::FetchLeagues);
    let _ = cmd_tx.send(TrackerCommand::FetchPoe2Leagues);
    match initial_game_mode {
        GameMode::Poe1 => {
            let _ = cmd_tx.send(TrackerCommand::RefreshPrices { force: false });
        }
        GameMode::Poe2 => {
            let _ = cmd_tx.send(TrackerCommand::RefreshPoe2Prices { force: false });
        }
    }
    if init_oauth_connected {
        let _ = cmd_tx.send(TrackerCommand::FetchPoe2Characters);
    }
    if should_bootstrap_chars {
        let _ = cmd_tx.send(TrackerCommand::FetchCharacters);
    }
    if should_bootstrap_tabs {
        let _ = cmd_tx.send(TrackerCommand::FetchStashTabList);
    }
    for gid in stale_goal_ids {
        let _ = cmd_tx.send(TrackerCommand::RefreshGoalDetails(gid));
    }
    for gid in stale_poe2_goal_ids {
        let _ = cmd_tx.send(TrackerCommand::RefreshPoe2GoalDetails(gid));
    }
    if should_auto_check_updates {
        let _ = cmd_tx.send(TrackerCommand::CheckForUpdates);
    }

    Ok(handle)
}


const AUTO_UPDATE_CHECK_INTERVAL_MINS: u32 = 30;

/// Writes a concise update notice into both PoE 1 and PoE 2 top-right status banners whenever
/// a newer release is discovered or a Linux atomic update finishes staging and is ready to restart.
pub(super) fn notify_update_status_banner(g: &mut TrackerState) {
    match &g.update_status {
        UpdateInstallStatus::Available(info) => {
            let msg = format!(
                "Update v{} available! Click Update in the header or Settings.",
                info.version
            );
            g.status_banner = msg.clone();
            g.poe2_status_banner = msg;
        }
        UpdateInstallStatus::ReadyToRestart { version, .. } => {
            let msg = format!(
                "Update v{version} installed and ready! Click Restart to finish."
            );
            g.status_banner = msg.clone();
            g.poe2_status_banner = msg;
        }
        _ => {}
    }
}

pub(super) struct TrackerRuntime {
    pub(super) handle: TrackerHandle,
    pub(super) api: PoeApiClient,
    pub(super) db: WealthDb,
    pub(super) poesessid: String,
    pub(super) oauth_tokens: Option<OAuthTokenBundle>,
    pub(super) unique_rolls: Arc<UniqueRollIndex>,
    pub(super) http_pool: reqwest::Client,
    pub(super) trade_client: Option<TradePriceClient>,
    pub(super) zone_tx: mpsc::UnboundedSender<ZoneEvent>,
    pub(super) watcher_stop: Option<oneshot::Sender<()>>,
    pub(super) poe2_zone_tx: mpsc::UnboundedSender<ZoneEvent>,
    pub(super) poe2_watcher_stop: Option<oneshot::Sender<()>>,
    pub(super) mins_since_auto_stash: u32,
    pub(super) mins_since_price_refresh: u32,
    pub(super) mins_since_update_check: u32,
    pub(super) login_in_flight: bool,
    pub(super) oauth_in_flight: bool,
    pub(super) compact_running: Arc<AtomicBool>,
    pub(super) unique_rolls_fetching: bool,
    pub(super) last_poe1_price_check: Option<(String, Instant)>,
    pub(super) last_poe2_price_check: Option<(String, Instant)>,
}

impl TrackerRuntime {
    async fn run_loop(
        handle: TrackerHandle,
        api: PoeApiClient,
        db: WealthDb,
        mut cmd_rx: mpsc::UnboundedReceiver<TrackerCommand>,
        poesessid: String,
        oauth_tokens: Option<OAuthTokenBundle>,
        unique_rolls: Arc<UniqueRollIndex>,
    ) {
        let (zone_tx, mut zone_rx) = mpsc::unbounded_channel::<ZoneEvent>();
        let (poe2_zone_tx, mut poe2_zone_rx) = mpsc::unbounded_channel::<ZoneEvent>();
        let (initial_log_path, initial_poe2_log_path) = {
            let g = handle.state.lock();
            (
                g.config.client_log_path.clone(),
                g.config.poe2_client_log_path.clone(),
            )
        };
        let watcher_stop = (!initial_log_path.trim().is_empty())
            .then(|| spawn_client_log_watcher(PathBuf::from(&initial_log_path), zone_tx.clone()));
        let poe2_watcher_stop = (!initial_poe2_log_path.trim().is_empty())
            .then(|| spawn_client_log_watcher(PathBuf::from(&initial_poe2_log_path), poe2_zone_tx.clone()));

        let http_pool = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(crate::app_info::USER_AGENT)
            .build()
            .unwrap_or_default();
        let trade_client = TradePriceClient::with_limiters(
            handle.trade_search_limiter.clone(),
            handle.trade_fetch_limiter.clone(),
        )
        .ok();
        let mut unique_rolls_fetching = false;
        if handle.active_game_mode() == GameMode::Poe1 {
            if let Some(ref tc) = trade_client {
                if !UniqueRollIndex::is_cache_fresh() {
                    unique_rolls_fetching = true;
                    let tc_c = tc.clone();
                    let tx_c = handle.cmd_tx.clone();
                    let lg = {
                        let g = handle.state.lock();
                        resolve_pricing_league(&g.config.league, &g.league_catalog)
                    };
                    tokio::spawn(async move {
                        let idx = tc_c.load_or_fetch_unique_rolls(&lg).await;
                        let _ = tx_c.send(TrackerCommand::UniqueRollsLoaded(idx));
                    });
                }
            }
        }

        let mode_notify = Arc::clone(&handle.game_mode_notify);
        let mut rt = Self {
            handle,
            api,
            db,
            poesessid,
            oauth_tokens,
            unique_rolls,
            http_pool,
            trade_client,
            zone_tx,
            watcher_stop,
            poe2_zone_tx,
            poe2_watcher_stop,
            mins_since_auto_stash: 0,
            mins_since_price_refresh: 0,
            mins_since_update_check: 0,
            login_in_flight: false,
            oauth_in_flight: false,
            compact_running: Arc::new(AtomicBool::new(false)),
            unique_rolls_fetching,
            last_poe1_price_check: None,
            last_poe2_price_check: None,
        };

        // Add small per-session startup jitter (0..=45s) to prevent synchronized thundering herds
        // when many clients start simultaneously at league launch.
        let jitter_secs = {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            ((nanos ^ std::process::id()) % 46) as u64
        };
        let mut auto_stash_tick = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(60 + jitter_secs),
            Duration::from_secs(60),
        );
        auto_stash_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                Some(cmd) = cmd_rx.recv() => {
                    rt.dispatch(cmd).await;
                }
                _ = mode_notify.notified() => {
                    rt.handle_game_mode_activated().await;
                }
                Some(zone_ev) = zone_rx.recv() => {
                    let mut g = rt.handle.state.lock();
                    g.current_zone = zone_ev.zone_name;
                    g.in_safe_zone = zone_ev.is_safe_zone;
                    drop(g);
                    rt.handle.request_repaint();
                }
                Some(p2_zone_ev) = poe2_zone_rx.recv() => {
                    let mut g = rt.handle.state.lock();
                    g.poe2_current_zone = p2_zone_ev.zone_name;
                    g.poe2_in_safe_zone = p2_zone_ev.is_safe_zone;
                    drop(g);
                    rt.handle.request_repaint();
                }
                _ = auto_stash_tick.tick() => {
                    rt.handle_periodic_tick();
                }
            }
        }
    }

    async fn dispatch(&mut self, cmd: TrackerCommand) {
        match cmd {
            TrackerCommand::FetchLeagues
            | TrackerCommand::RefreshPrices { .. }
            | TrackerCommand::UpdateCurrencyRatePairs(..) => {
                self.handle_pricing_command(cmd).await;
            }
            TrackerCommand::FetchStashTabList
            | TrackerCommand::RefreshTrackedStash
            | TrackerCommand::TakeAutoSnapshot
            | TrackerCommand::DeleteSnapshot(..)
            | TrackerCommand::CompactDatabase
            | TrackerCommand::RequestArchivedSnapshotDetails { .. }
            | TrackerCommand::ArchivedSnapshotDetailsLoaded { .. }
            | TrackerCommand::ResetSession
            | TrackerCommand::UpdateTrackedTabs(..)
            | TrackerCommand::ResolvePriceSpike { .. }
            | TrackerCommand::RevertSnapshotPriceSpike { .. } => {
                self.handle_stash_command(cmd).await;
            }
            TrackerCommand::FetchCharacters
            | TrackerCommand::FetchCharacterGear
            | TrackerCommand::CharacterGearLoaded { .. }
            | TrackerCommand::SyncCharacterUniqueBaselines { .. }
            | TrackerCommand::UniqueRollsLoaded(..)
            | TrackerCommand::ToggleCharacterItemMod { .. }
            | TrackerCommand::ToggleCharacterItemModExact { .. }
            | TrackerCommand::SetCharacterItemAllExact { .. }
            | TrackerCommand::RecordCharacterGearCost { .. }
            | TrackerCommand::ToggleCharacterItemOption { .. }
            | TrackerCommand::EstimateSingleCharacterItem { .. }
            | TrackerCommand::CancelEstimateCharacterUniques
            | TrackerCommand::EstimateCharacterUniques { .. }
            | TrackerCommand::EstimateCharacterGems { .. }
            | TrackerCommand::EstimateCharacterViscera
            | TrackerCommand::AddManualViscera(..)
            | TrackerCommand::RemoveManualViscera { .. }
            | TrackerCommand::ImportVisceraFromPob(..)
            | TrackerCommand::PobVisceraImportFinished { .. }
            | TrackerCommand::CharacterUniqueEstimateUpdated { .. }
            | TrackerCommand::CharacterUniqueEstimateFinished { .. }
            | TrackerCommand::SelectCharacter(..) => {
                self.handle_character_command(cmd).await;
            }
            TrackerCommand::AddTrackedGoal { .. }
            | TrackerCommand::RemoveTrackedGoal(..)
            | TrackerCommand::SetActiveGoal(..)
            | TrackerCommand::SetGoalQuantity { .. }
            | TrackerCommand::ToggleGoalNotify(..)
            | TrackerCommand::TestGoalNotification(..)
            | TrackerCommand::RefreshGoalDetails(..)
            | TrackerCommand::GoalDetailsLoaded { .. }
            | TrackerCommand::AddPoe2TrackedGoal { .. }
            | TrackerCommand::RemovePoe2TrackedGoal(..)
            | TrackerCommand::SetPoe2ActiveGoal(..)
            | TrackerCommand::SetPoe2GoalQuantity { .. }
            | TrackerCommand::SetPoe2GoalVariant { .. }
            | TrackerCommand::TogglePoe2GoalNotify(..)
            | TrackerCommand::TestPoe2GoalNotification(..)
            | TrackerCommand::RefreshPoe2GoalDetails(..)
            | TrackerCommand::Poe2GoalDetailsLoaded { .. } => {
                self.handle_goals_command(cmd).await;
            }
            TrackerCommand::SaveSettings { .. }
            | TrackerCommand::LaunchWebLogin
            | TrackerCommand::WebLoginCompleted(..)
            | TrackerCommand::DisconnectAccount
            | TrackerCommand::LaunchOAuthLogin
            | TrackerCommand::CancelOAuthLogin
            | TrackerCommand::OAuthLoginCompleted(..) => {
                self.handle_auth_command(cmd).await;
            }
            TrackerCommand::FetchPoe2Leagues
            | TrackerCommand::Poe2PublicLeaguesLoaded(..)
            | TrackerCommand::FetchPoe2Characters
            | TrackerCommand::Poe2AccountDataLoaded { .. }
            | TrackerCommand::SelectPoe2League(..)
            | TrackerCommand::SelectPoe2Character(..)
            | TrackerCommand::SavePoe2Settings { .. }
            | TrackerCommand::RefreshPoe2Prices { .. }
            | TrackerCommand::Poe2PricesLoaded { .. }
            | TrackerCommand::UpdatePoe2CurrencyRatePairs(..)
            | TrackerCommand::AcceptScreenshotConsent(..)
            | TrackerCommand::SetPoe2ScreenCaptureConsent(..)
            | TrackerCommand::RevokeScreenshotConsent
            | TrackerCommand::CreatePoe2Tab { .. }
            | TrackerCommand::UpdatePoe2TabMeta { .. }
            | TrackerCommand::TogglePoe2TabIncluded { .. }
            | TrackerCommand::DeletePoe2Tab(..)
            | TrackerCommand::ParsePoe2ScreenshotBytes { .. }
            | TrackerCommand::Poe2ScreenshotParsed(..)
            | TrackerCommand::DismissPoe2ScreenshotPreview
            | TrackerCommand::ApplyPoe2ParsedTab { .. }
            | TrackerCommand::AddPoe2ManualItem { .. }
            | TrackerCommand::DeletePoe2Item(..)
            | TrackerCommand::TakePoe2Snapshot
            | TrackerCommand::DeletePoe2Snapshot(..) => {
                self.handle_poe2_command(cmd).await;
            }
            TrackerCommand::CheckForUpdates
            | TrackerCommand::UpdateCheckFinished(..)
            | TrackerCommand::SetAutoCheckUpdates(..)
            | TrackerCommand::SetLanguage(..) => {
                self.handle_update_command(cmd);
            }
            #[cfg(target_os = "linux")]
            TrackerCommand::InstallLinuxUpdate(..)
            | TrackerCommand::LinuxUpdateFinished(..) => {
                self.handle_update_command(cmd);
            }
        }
    }

    fn handle_update_command(&mut self, cmd: TrackerCommand) {
        match cmd {
            TrackerCommand::SetAutoCheckUpdates(enabled) => {
                let mut should_check_now = false;
                {
                    let mut g = self.handle.state.lock();
                    g.config.auto_check_updates = enabled;
                    let cfg_clone = g.config.clone();
                    if let Err(err) = save_config(&cfg_clone) {
                        g.last_error = Some(format!("Failed saving update preference: {err}"));
                    }
                    if enabled {
                        match g.update_status {
                            UpdateInstallStatus::Available(_)
                            | UpdateInstallStatus::ReadyToRestart { .. } => {
                                notify_update_status_banner(&mut g);
                            }
                            UpdateInstallStatus::Idle
                            | UpdateInstallStatus::UpToDate { .. }
                            | UpdateInstallStatus::Error(_) => {
                                should_check_now = true;
                            }
                            UpdateInstallStatus::Checking
                            | UpdateInstallStatus::Installing { .. } => {}
                        }
                    }
                }
                self.mins_since_update_check = 0;
                if should_check_now {
                    let _ = self.handle.cmd_tx.send(TrackerCommand::CheckForUpdates);
                }
                self.handle.request_repaint();
            }
            TrackerCommand::SetLanguage(lang) => {
                let mut g = self.handle.state.lock();
                if g.config.language != lang {
                    g.config.language = lang;
                    let cfg_clone = g.config.clone();
                    if let Err(err) = save_config(&cfg_clone) {
                        g.last_error = Some(format!("Failed saving language preference: {err}"));
                    }
                }
                drop(g);
                self.handle.request_repaint();
            }
            TrackerCommand::CheckForUpdates => {
                {
                    let mut g = self.handle.state.lock();
                    if g.update_status.is_busy() {
                        return;
                    }
                    g.update_status = UpdateInstallStatus::Checking;
                }
                self.handle.request_repaint();
                let client = self.http_pool.clone();
                let tx = self.handle.cmd_tx.clone();
                tokio::spawn(async move {
                    let res = crate::updater::check_for_updates(&client)
                        .await
                        .map(|opt| opt.map(Box::new))
                        .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TrackerCommand::UpdateCheckFinished(res));
                });
            }
            TrackerCommand::UpdateCheckFinished(res) => {
                {
                    let mut g = self.handle.state.lock();
                    g.update_status = match res {
                        Ok(Some(info)) => UpdateInstallStatus::Available(info),
                        Ok(None) => UpdateInstallStatus::UpToDate {
                            checked_at: Utc::now().format("%H:%M").to_string(),
                        },
                        Err(err) => UpdateInstallStatus::Error(err),
                    };
                    notify_update_status_banner(&mut g);
                }
                self.mins_since_update_check = 0;
                self.handle.request_repaint();
            }
            #[cfg(target_os = "linux")]
            TrackerCommand::InstallLinuxUpdate(info) => {
                {
                    let mut g = self.handle.state.lock();
                    if g.update_status.is_busy() {
                        return;
                    }
                    g.update_status = UpdateInstallStatus::Installing {
                        version: info.version.clone(),
                        stage: "Downloading and verifying SHA-256 checksums...".to_string(),
                    };
                }
                self.handle.request_repaint();
                let client = self.http_pool.clone();
                let tx = self.handle.cmd_tx.clone();
                tokio::spawn(async move {
                    let res = crate::updater::install_linux_atomic_update(&client, &info)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(TrackerCommand::LinuxUpdateFinished(res));
                });
            }
            #[cfg(target_os = "linux")]
            TrackerCommand::LinuxUpdateFinished(res) => {
                {
                    let mut g = self.handle.state.lock();
                    g.update_status = match res {
                        Ok((version, exe_path)) => {
                            UpdateInstallStatus::ReadyToRestart { version, exe_path }
                        }
                        Err(err) => UpdateInstallStatus::Error(err),
                    };
                    notify_update_status_banner(&mut g);
                }
                self.handle.request_repaint();
            }
            _ => {}
        }
    }

    fn restart_client_log_watcher(
        &mut self,
        edition: commands::GameEdition,
        new_path: &str,
    ) {
        let (slot, tx) = match edition {
            commands::GameEdition::Poe1 => (&mut self.watcher_stop, &self.zone_tx),
            commands::GameEdition::Poe2 => (&mut self.poe2_watcher_stop, &self.poe2_zone_tx),
        };
        if let Some(stop) = slot.take() {
            let _ = stop.send(());
        }
        let trimmed = new_path.trim();
        if !trimmed.is_empty() {
            *slot = Some(spawn_client_log_watcher(PathBuf::from(trimmed), tx.clone()));
        }
    }

    fn maybe_schedule_auto_update_check(&mut self) {
        let should_poll = {
            let g = self.handle.state.lock();
            g.config.auto_check_updates
                && matches!(
                    g.update_status,
                    UpdateInstallStatus::Idle
                        | UpdateInstallStatus::UpToDate { .. }
                        | UpdateInstallStatus::Error(_)
                )
        };
        if !should_poll {
            self.mins_since_update_check = 0;
            return;
        }
        self.mins_since_update_check += 1;
        if self.mins_since_update_check >= AUTO_UPDATE_CHECK_INTERVAL_MINS {
            self.mins_since_update_check = 0;
            let _ = self.handle.cmd_tx.send(TrackerCommand::CheckForUpdates);
        }
    }

    async fn handle_game_mode_activated(&mut self) {
        match self.handle.active_game_mode() {
            GameMode::Poe1 => {
                let (need_prices, resolved_league) = {
                    let g = self.handle.state.lock();
                    let age_mins = Utc::now()
                        .signed_duration_since(g.prices.fetched_at)
                        .num_minutes();
                    let resolved = resolve_pricing_league(&g.config.league, &g.league_catalog);
                    let need = g.prices.total_entries == 0
                        || !g.prices.league.eq_ignore_ascii_case(&resolved)
                        || age_mins > 25;
                    (need, resolved)
                };
                if need_prices {
                    self.handle_pricing_command(TrackerCommand::RefreshPrices { force: false })
                        .await;
                }
                if !self.unique_rolls_fetching
                    && self.unique_rolls.by_name.is_empty()
                    && !UniqueRollIndex::is_cache_fresh()
                {
                    if let Some(ref tc) = self.trade_client {
                        self.unique_rolls_fetching = true;
                        let tc_c = tc.clone();
                        let tx_c = self.handle.cmd_tx.clone();
                        tokio::spawn(async move {
                            let idx = tc_c.load_or_fetch_unique_rolls(&resolved_league).await;
                            let _ = tx_c.send(TrackerCommand::UniqueRollsLoaded(idx));
                        });
                    }
                }
            }
            GameMode::Poe2 => {
                let need_prices = {
                    let g = self.handle.state.lock();
                    let age_mins = Utc::now()
                        .signed_duration_since(g.poe2_prices.fetched_at)
                        .num_minutes();
                    let resolved = resolve_poe2_pricing_league(
                        &g.config.poe2_league,
                        &g.poe2_league_catalog,
                    );
                    !g.poe2_prices_loading
                        && (g.poe2_prices.total_entries == 0
                            || !g.poe2_prices.league.eq_ignore_ascii_case(&resolved)
                            || age_mins > 25)
                };
                if need_prices {
                    self.handle_poe2_command(TrackerCommand::RefreshPoe2Prices { force: false })
                        .await;
                }
            }
        }
    }

    fn handle_periodic_tick(&mut self) {
        self.maybe_schedule_auto_update_check();
        let (snap_interval, price_interval, can_snapshot, can_price) = {
            let g = self.handle.state.lock();
            let idle = !self.handle.is_stash_sync_running() && g.busy_message.is_none();
            (
                g.config.auto_snapshot_mins,
                g.config.auto_price_refresh_mins,
                !self.poesessid.is_empty()
                    && !g.config.account_name.trim().is_empty()
                    && !g.config.tracked_tab_ids.is_empty()
                    && idle,
                idle,
            )
        };

        if let Some(min_ver) = crate::http_util::economy_upgrade_required() {
            let mut g = self.handle.state.lock();
            let notice = format!(
                "Update required: PoE Wealth v{min_ver}+ is needed for live market prices."
            );
            g.status_banner = notice.clone();
            g.poe2_status_banner = notice;
            let should_check = matches!(g.update_status, UpdateInstallStatus::Idle);
            drop(g);
            if should_check {
                let _ = self.handle.cmd_tx.send(TrackerCommand::CheckForUpdates);
            }
            self.handle.request_repaint();
            return;
        }

        if price_interval > 0 && can_price {
            self.mins_since_price_refresh += 1;
            if self.mins_since_price_refresh >= price_interval {
                self.mins_since_price_refresh = 0;
                match self.handle.active_game_mode() {
                    GameMode::Poe1 => {
                        let _ = self
                            .handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPrices { force: true });
                    }
                    GameMode::Poe2 => {
                        let _ = self
                            .handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPoe2Prices { force: true });
                    }
                }
            } else {
                let rem = price_interval.saturating_sub(self.mins_since_price_refresh);
                self.handle.state.lock().next_price_refresh_at =
                    Some(Utc::now() + chrono::Duration::minutes(rem as i64));
            }
        }

        if snap_interval > 0 && can_snapshot {
            self.mins_since_auto_stash += 1;
            if self.mins_since_auto_stash >= snap_interval {
                self.mins_since_auto_stash = 0;
                let _ = self.handle.cmd_tx.send(TrackerCommand::TakeAutoSnapshot);
            } else {
                let rem = snap_interval.saturating_sub(self.mins_since_auto_stash);
                self.handle.state.lock().next_auto_snapshot_at =
                    Some(Utc::now() + chrono::Duration::minutes(rem as i64));
                self.handle.request_repaint();
            }
        }
    }
}
