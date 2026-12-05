use anyhow::Result;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

use crate::client_log::{spawn_client_log_watcher, ZoneEvent};
use crate::config::{
    database_path, history_path, load_config, load_poesessid, runs_history_path, save_config,
    save_poesessid, AppConfig, CurrencyRatePair,
};
use crate::db::WealthDb;
use crate::goals::{
    build_history_from_sparkline, fetch_goal_item_details, send_goal_reached_notification,
    GoalDetailsPayload, TrackedGoal,
};
use crate::login_window::{parse_login_stdout, WebLoginResult};
use crate::poe_api::{
    CharacterSummary, NormalizedItem, PoeApiClient, StashTabMeta, SYNC_CANCELLED_ERR,
};
use crate::pricing::{fetch_active_leagues, format_chaos_or_div, PriceEntry, PriceTable};
use crate::rate_limit::{GggRateLimiter, QuotaSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PricedItemRow {
    pub name: String,
    pub base_type: String,
    pub category: String,
    pub source_tab: String,
    #[serde(default)]
    pub tab_id: String,
    pub quantity: u32,
    pub unit_chaos: f64,
    pub total_chaos: f64,
    pub change_7d_pct: Option<f64>,
    #[serde(default)]
    pub sparkline: Vec<f32>,
    pub frame_type: u8,
    pub links: u8,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetWorthPoint {
    pub timestamp: DateTime<Utc>,
    pub total_chaos: f64,
    pub divine_chaos: f64,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub item_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunLootDelta {
    pub name: String,
    pub category: String,
    /// Positive = gained inside the map/Delve; negative = currency/consumables spent inside the map.
    pub quantity: i32,
    pub unit_chaos: f64,
    pub total_chaos: f64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunRecord {
    #[serde(default)]
    pub id: Option<i64>,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub duration_secs: u64,
    pub zone: String,
    pub total_chaos: f64,
    pub divine_chaos: f64,
    pub loot: Vec<RunLootDelta>,
}

#[derive(Debug, Clone)]
pub struct ActiveRunTracker {
    pub zone: String,
    pub seed: Option<u64>,
    pub started_at: DateTime<Utc>,
    pub portal_entered_at: DateTime<Utc>,
    pub elapsed_secs: u64,
    pub portals: u32,
    pub in_map_now: bool,
    pub saved_run_id: Option<i64>,
    pub last_recorded_chaos: f64,
    pub baseline_items: HashMap<String, (u32, NormalizedItem)>,
    pub accumulated_loot: HashMap<String, RunLootDelta>,
}

#[derive(Debug, Clone)]
pub struct SyncProgress {
    pub completed: usize,
    pub total: usize,
}

impl SyncProgress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.completed as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackerState {
    pub config: AppConfig,
    pub poesessid_configured: bool,
    pub available_leagues: Vec<String>,
    pub characters: Vec<CharacterSummary>,
    pub stash_tabs: Vec<StashTabMeta>,
    pub prices: PriceTable,
    pub items: Vec<PricedItemRow>,
    pub category_totals: Vec<(String, f64)>,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub total_chaos: f64,
    pub character_item_count: usize,
    pub net_worth_history: Vec<NetWorthPoint>,
    pub runs: Vec<RunRecord>,
    pub goals: Vec<TrackedGoal>,
    pub session_started_at: DateTime<Utc>,
    pub session_profit_chaos: f64,
    pub current_zone: String,
    pub in_safe_zone: bool,
    pub active_run: Option<ActiveRunTracker>,
    pub last_stash_sync: Option<DateTime<Utc>>,
    pub last_backpack_sync: Option<DateTime<Utc>>,
    pub busy_message: Option<String>,
    pub sync_progress: Option<SyncProgress>,
    pub status_banner: String,
    pub last_error: Option<String>,
    pub quota: QuotaSnapshot,
    pub db_path: String,
}

impl TrackerState {
    pub fn divine_chaos(&self) -> f64 {
        self.prices.divine_chaos.max(20.0)
    }

    pub fn session_div_per_hour(&self) -> f64 {
        let elapsed_secs = Utc::now()
            .signed_duration_since(self.session_started_at)
            .num_seconds()
            .max(1) as f64;
        if elapsed_secs < 10.0 || self.session_profit_chaos <= 0.0 {
            return 0.0;
        }
        (self.session_profit_chaos / self.divine_chaos()) / (elapsed_secs / 3600.0)
    }

    pub fn session_chaos_per_hour(&self) -> f64 {
        let elapsed_secs = Utc::now()
            .signed_duration_since(self.session_started_at)
            .num_seconds()
            .max(1) as f64;
        if elapsed_secs < 10.0 || self.session_profit_chaos <= 0.0 {
            return 0.0;
        }
        self.session_profit_chaos / (elapsed_secs / 3600.0)
    }

    pub fn lookup_goal_price(&self, goal: &TrackedGoal) -> Option<&PriceEntry> {
        let key = goal.name.to_ascii_lowercase();
        let rows = self.prices.by_name.get(&key)?;
        rows.iter()
            .find(|e| {
                e.variant.eq_ignore_ascii_case(&goal.variant)
                    && (goal.raw_category.is_empty()
                        || e.category.eq_ignore_ascii_case(&goal.raw_category))
            })
            .or_else(|| {
                rows.iter()
                    .find(|e| e.category.eq_ignore_ascii_case(&goal.raw_category))
            })
            .or_else(|| rows.first())
    }
}

#[derive(Debug)]
pub enum TrackerCommand {
    RefreshPrices { force: bool },
    FetchLeagues,
    FetchCharacters,
    FetchStashTabList,
    RefreshTrackedStash,
    SnapshotBackpackNow,
    FinishManualRun,
    DeleteRun(i64),
    ResetSession,
    SaveSettings { config: AppConfig, new_poesessid: Option<String> },
    SelectCharacter(String),
    UpdateStashViewTabs(Option<Vec<String>>),
    UpdateCurrencyRatePairs(Vec<CurrencyRatePair>),
    AddTrackedGoal { name: String, variant: String, raw_category: String },
    RemoveTrackedGoal(i64),
    SetActiveGoal(i64),
    SetGoalQuantity { id: i64, qty: u32 },
    ToggleGoalNotify(i64),
    TestGoalNotification(i64),
    RefreshGoalDetails(i64),
    GoalDetailsLoaded { id: i64, payload: GoalDetailsPayload },
    LaunchWebLogin,
    WebLoginCompleted(Result<Option<WebLoginResult>, String>),
}

#[derive(Clone)]
pub struct TrackerHandle {
    pub state: Arc<Mutex<TrackerState>>,
    pub cmd_tx: mpsc::UnboundedSender<TrackerCommand>,
    pub limiter: GggRateLimiter,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    sync_cancel: Arc<AtomicBool>,
    sync_running: Arc<AtomicBool>,
}

impl TrackerHandle {
    pub fn set_repaint_ctx(&self, ctx: egui::Context) {
        *self.repaint_ctx.lock() = Some(ctx);
    }

    pub fn request_repaint(&self) {
        if let Some(ctx) = self.repaint_ctx.lock().as_ref() {
            ctx.request_repaint();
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

    #[cfg(test)]
    pub fn dummy_for_test() -> Self {
        let (cmd_tx, _rx) = mpsc::unbounded_channel();
        let limiter = GggRateLimiter::new();
        let now = Utc::now();
        let state = TrackerState {
            config: AppConfig::default(),
            poesessid_configured: false,
            available_leagues: vec!["Covens".to_string(), "Standard".to_string()],
            characters: vec![
                CharacterSummary {
                    name: "DweatideBrand".to_string(),
                    league: "Covens".to_string(),
                    class: "Elementalist".to_string(),
                    level: 97,
                },
                CharacterSummary {
                    name: "DelveExile".to_string(),
                    league: "Covens".to_string(),
                    class: "Juggernaut".to_string(),
                    level: 100,
                },
            ],
            stash_tabs: vec![
                StashTabMeta {
                    id: "t1".to_string(),
                    name: "Currency".to_string(),
                    index: 0,
                    tab_type: "CurrencyStash".to_string(),
                    colour: None,
                    hidden: false,
                },
                StashTabMeta {
                    id: "t2".to_string(),
                    name: "Delve".to_string(),
                    index: 1,
                    tab_type: "DelveStash".to_string(),
                    colour: None,
                    hidden: false,
                },
            ],
            prices: {
                let mut by_name = HashMap::new();
                by_name.insert(
                    "mageblood".to_string(),
                    vec![PriceEntry {
                        name: "Mageblood".to_string(),
                        category: "UniqueAccessory".to_string(),
                        variant: "4 Flasks".to_string(),
                        chaos: 55100.0,
                        change_7d_pct: Some(8.5),
                        sparkline: vec![0.0, 1.5, 2.8, 4.1, 6.0, 7.2, 8.5],
                    }],
                );
                by_name.insert(
                    "mirror of kalandra".to_string(),
                    vec![PriceEntry {
                        name: "Mirror of Kalandra".to_string(),
                        category: "Currency".to_string(),
                        variant: String::new(),
                        chaos: 236_000.0,
                        change_7d_pct: Some(4.2),
                        sparkline: vec![0.0, 0.5, 1.2, 2.0, 2.8, 3.6, 4.2],
                    }],
                );
                by_name.insert(
                    "hinekora's lock".to_string(),
                    vec![PriceEntry {
                        name: "Hinekora's Lock".to_string(),
                        category: "Currency".to_string(),
                        variant: String::new(),
                        chaos: 19_950.0,
                        change_7d_pct: Some(3.1),
                        sparkline: vec![0.0, 0.4, 0.8, 1.5, 2.1, 2.7, 3.1],
                    }],
                );
                by_name.insert(
                    "divine orb".to_string(),
                    vec![PriceEntry {
                        name: "Divine Orb".to_string(),
                        category: "Currency".to_string(),
                        variant: String::new(),
                        chaos: 190.0,
                        change_7d_pct: Some(1.2),
                        sparkline: vec![0.0; 7],
                    }],
                );
                by_name.insert(
                    "chaos orb".to_string(),
                    vec![PriceEntry {
                        name: "Chaos Orb".to_string(),
                        category: "Currency".to_string(),
                        variant: String::new(),
                        chaos: 1.0,
                        change_7d_pct: Some(0.0),
                        sparkline: vec![0.0; 7],
                    }],
                );
                PriceTable {
                    league: "Covens".to_string(),
                    divine_chaos: 190.0,
                    total_entries: 4200,
                    by_name,
                    ..PriceTable::default()
                }
            },
            items: vec![
                PricedItemRow {
                    name: "Uzaza's Valley".to_string(),
                    base_type: "Sapphire Ring".to_string(),
                    category: "Unique".to_string(),
                    source_tab: "Delve".to_string(),
                    tab_id: "t2".to_string(),
                    quantity: 1,
                    unit_chaos: 15770.0,
                    total_chaos: 15770.0,
                    change_7d_pct: Some(12.4),
                    sparkline: vec![0.0, 2.5, 5.0, 4.1, 8.2, 10.6, 12.4],
                    frame_type: 3,
                    links: 0,
                    icon: String::new(),
                },
                PricedItemRow {
                    name: "Divine Orb".to_string(),
                    base_type: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    source_tab: "Currency".to_string(),
                    tab_id: "t1".to_string(),
                    quantity: 45,
                    unit_chaos: 190.0,
                    total_chaos: 8550.0,
                    change_7d_pct: Some(-1.8),
                    sparkline: vec![0.0, 1.2, 0.4, -0.5, -1.1, -1.5, -1.8],
                    frame_type: 5,
                    links: 0,
                    icon: String::new(),
                },
            ],
            category_totals: vec![
                ("Currency".to_string(), 17900.0),
                ("Delve".to_string(), 8230.0),
                ("Skill Gem".to_string(), 2038.0),
                ("Fragment".to_string(), 1700.0),
                ("Blight Oil".to_string(), 1605.0),
                ("Thread".to_string(), 830.0),
                ("Div Card".to_string(), 695.0),
            ],
            stash_chaos: 24320.0,
            backpack_chaos: 380.0,
            total_chaos: 24320.0,
            character_item_count: 14,
            net_worth_history: vec![
                NetWorthPoint {
                    timestamp: now - chrono::Duration::minutes(30),
                    total_chaos: 20000.0,
                    stash_chaos: 20000.0,
                    backpack_chaos: 0.0,
                    divine_chaos: 190.0,
                    item_count: 2,
                },
                NetWorthPoint {
                    timestamp: now,
                    total_chaos: 24320.0,
                    stash_chaos: 24320.0,
                    backpack_chaos: 380.0,
                    divine_chaos: 190.0,
                    item_count: 2,
                },
            ],
            runs: vec![RunRecord {
                id: Some(1),
                started_at: now - chrono::Duration::minutes(5),
                ended_at: now,
                zone: "Azurite Mine (Depth 620)".to_string(),
                duration_secs: 300,
                total_chaos: 15766.0,
                divine_chaos: 190.0,
                loot: vec![
                    RunLootDelta {
                        name: "Uzaza's Valley".to_string(),
                        category: "Unique".to_string(),
                        quantity: 1,
                        unit_chaos: 15770.0,
                        total_chaos: 15770.0,
                        icon: String::new(),
                    },
                    RunLootDelta {
                        name: "Vaal Orb".to_string(),
                        category: "Currency".to_string(),
                        quantity: -2,
                        unit_chaos: 2.0,
                        total_chaos: -4.0,
                        icon: String::new(),
                    },
                ],
            }],
            goals: vec![TrackedGoal {
                id: 1,
                league: "Covens".to_string(),
                name: "Mageblood".to_string(),
                variant: "4 Flasks".to_string(),
                raw_category: "UniqueAccessory".to_string(),
                target_qty: 1,
                is_active_goal: true,
                notify_on_reach: true,
                notified_reached: false,
                added_at: now,
                icon: String::new(),
                base_type: "Heavy Belt".to_string(),
                level_required: Some(44),
                item_class: 3,
                properties: vec!["Belts".to_string()],
                implicit_mods: vec!["+(25-35) to Strength".to_string()],
                explicit_mods: vec![
                    "+(30-50) to Dexterity".to_string(),
                    "+(15-25)% to Fire Resistance".to_string(),
                    "+(15-25)% to Cold Resistance".to_string(),
                    "Magic Utility Flasks cannot be Used".to_string(),
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"
                        .to_string(),
                ],
                flavour_text: "Rivers of power course through your veins.".to_string(),
                description: String::new(),
                listing_count: 148,
                last_unit_chaos: 55100.0,
                history: vec![
                    crate::goals::GoalHistoryPoint {
                        timestamp: now - chrono::Duration::days(6),
                        chaos_value: 50500.0,
                        listing_count: 112,
                    },
                    crate::goals::GoalHistoryPoint {
                        timestamp: now - chrono::Duration::days(3),
                        chaos_value: 52800.0,
                        listing_count: 130,
                    },
                    crate::goals::GoalHistoryPoint {
                        timestamp: now,
                        chaos_value: 55100.0,
                        listing_count: 148,
                    },
                ],
            }],
            session_started_at: now - chrono::Duration::minutes(30),
            session_profit_chaos: 15770.0,
            current_zone: "Azurite Mine Encampment".to_string(),
            in_safe_zone: true,
            active_run: None,
            last_stash_sync: Some(now),
            last_backpack_sync: Some(now),
            busy_message: Some("Scanning tab 14/36: \"Maps\" (pacing 18s for GGG 60s window)".to_string()),
            sync_progress: Some(SyncProgress {
                completed: 14,
                total: 36,
            }),
            status_banner: "Configure Account Name & POESESSID in Settings to begin syncing stash and backpack profit.".to_string(),
            last_error: None,
            quota: limiter.snapshot(),
            db_path: "~/.config/poe-wealth/poe-wealth.db".to_string(),
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            cmd_tx,
            limiter,
            repaint_ctx: Arc::new(Mutex::new(None)),
            sync_cancel: Arc::new(AtomicBool::new(false)),
            sync_running: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub fn spawn_tracker() -> Result<TrackerHandle> {
    let config = load_config();
    let sess = load_poesessid();
    let db_file = database_path();
    let db = WealthDb::open(&db_file)?;
    db.migrate_legacy_jsonl(
        &config.league,
        &config.character_name,
        &history_path(),
        &runs_history_path(),
    );

    let cached_prices = PriceTable::load_cached(&config.league, 60).unwrap_or_else(|| PriceTable {
        league: config.league.clone(),
        ..PriceTable::default()
    });
    let characters = db.load_characters().unwrap_or_default();
    let stash_tabs = db.load_stash_tabs(&config.league).unwrap_or_default();
    let stash_items = db
        .load_stash_items_for_tabs(&config.league, None)
        .unwrap_or_default();
    let backpack_items = db
        .load_backpack_items(&config.league, &config.character_name)
        .unwrap_or_default();
    let net_worth_history = db
        .load_net_worth_snapshots(&config.league, 2000)
        .unwrap_or_default();
    let runs = db.load_runs(&config.league, 500).unwrap_or_default();
    let goals = db.load_goals(&config.league).unwrap_or_default();
    let stale_goal_ids: Vec<i64> = goals
        .iter()
        .filter(|g| {
            g.history.len() <= 5
                || g.icon.is_empty()
                || g.properties.is_empty()
                || g.last_unit_chaos <= 0.0
                || (g.implicit_mods.is_empty()
                    && g.explicit_mods.is_empty()
                    && g.description.is_empty())
        })
        .map(|g| g.id)
        .collect();
    let last_stash_sync = db
        .last_stash_sync_time(&config.league)
        .or_else(|| net_worth_history.last().map(|p| p.timestamp));
    let last_backpack_sync = db.last_backpack_sync_time(&config.league, &config.character_name);

    let limiter = GggRateLimiter::new();
    let api = PoeApiClient::new(limiter.clone())?;

    let should_bootstrap_chars =
        !sess.is_empty() && !config.account_name.trim().is_empty() && characters.is_empty();
    let should_bootstrap_tabs =
        !sess.is_empty() && !config.account_name.trim().is_empty() && stash_tabs.is_empty();

    let mut init_state = TrackerState {
        poesessid_configured: !sess.is_empty(),
        available_leagues: vec![config.league.clone(), "Standard".to_string()],
        characters,
        stash_tabs,
        prices: cached_prices,
        items: Vec::new(),
        category_totals: Vec::new(),
        stash_chaos: 0.0,
        backpack_chaos: 0.0,
        total_chaos: 0.0,
        character_item_count: backpack_items.len(),
        net_worth_history,
        runs,
        goals,
        session_started_at: Utc::now(),
        session_profit_chaos: 0.0,
        current_zone: "Waiting for Client.txt...".to_string(),
        in_safe_zone: true,
        active_run: None,
        last_stash_sync,
        last_backpack_sync,
        busy_message: None,
        sync_progress: None,
        status_banner: if sess.is_empty() {
            "Ready — open Settings to sign in with Path of Exile".to_string()
        } else if !stash_items.is_empty() {
            format!(
                "Loaded {} cached items from SQLite — updating poe.ninja prices...",
                stash_items.len()
            )
        } else {
            "Ready — loading poe.ninja prices...".to_string()
        },
        last_error: None,
        quota: limiter.snapshot(),
        db_path: db_file.to_string_lossy().into_owned(),
        config,
    };

    if !stash_items.is_empty() || !backpack_items.is_empty() {
        recompute_valuation(&mut init_state, &stash_items, &backpack_items);
    } else if let Some(last_pt) = init_state.net_worth_history.last() {
        init_state.stash_chaos = last_pt.stash_chaos;
        init_state.backpack_chaos = last_pt.backpack_chaos;
        init_state.total_chaos = last_pt.total_chaos;
    }

    let state = Arc::new(Mutex::new(init_state));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let repaint_ctx = Arc::new(Mutex::new(None));
    let sync_cancel = Arc::new(AtomicBool::new(false));
    let sync_running = Arc::new(AtomicBool::new(false));

    let handle = TrackerHandle {
        state: Arc::clone(&state),
        cmd_tx: cmd_tx.clone(),
        limiter: limiter.clone(),
        repaint_ctx: Arc::clone(&repaint_ctx),
        sync_cancel: Arc::clone(&sync_cancel),
        sync_running: Arc::clone(&sync_running),
    };

    let worker_handle = handle.clone();
    tokio::spawn(async move {
        run_tracker_loop(worker_handle, api, db, cmd_rx, sess).await;
    });

    // Startup bootstrap: fetch active leagues & poe.ninja prices (1 lightweight request each),
    // and populate characters/stash tabs once into SQLite if signed in and DB is still empty.
    let _ = cmd_tx.send(TrackerCommand::FetchLeagues);
    let _ = cmd_tx.send(TrackerCommand::RefreshPrices { force: false });
    if should_bootstrap_chars {
        let _ = cmd_tx.send(TrackerCommand::FetchCharacters);
    }
    if should_bootstrap_tabs {
        let _ = cmd_tx.send(TrackerCommand::FetchStashTabList);
    }
    for gid in stale_goal_ids {
        let _ = cmd_tx.send(TrackerCommand::RefreshGoalDetails(gid));
    }

    Ok(handle)
}

fn reload_valuation_from_db(g: &mut TrackerState, db: &WealthDb) {
    // Overview Top Holdings, global Net Worth, and Asset Allocation ALWAYS include all synced
    // stash tabs + backpack independently of Stash & Bag view checkboxes.
    let stash = db
        .load_stash_items_for_tabs(&g.config.league, None)
        .unwrap_or_default();
    let bag = db
        .load_backpack_items(&g.config.league, &g.config.character_name)
        .unwrap_or_default();
    recompute_valuation(g, &stash, &bag);
    check_and_fire_goal_notifications(g, db);
}

fn check_and_fire_goal_notifications(g: &mut TrackerState, db: &WealthDb) {
    let div_rate = g.divine_chaos();
    let total_chaos = g.total_chaos;
    let mut fired_titles: Vec<(i64, String, u32, f64)> = Vec::new();
    let mut reset_ids: Vec<i64> = Vec::new();

    for goal in &g.goals {
        if !goal.notify_on_reach {
            continue;
        }
        let unit_chaos = g
            .lookup_goal_price(goal)
            .map(|e| e.chaos)
            .filter(|&v| v > 0.0)
            .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
            .or_else(|| goal.history.last().map(|p| p.chaos_value))
            .unwrap_or(0.0);
        let target_chaos = unit_chaos * goal.target_qty.max(1) as f64;
        if target_chaos <= 1.0 {
            continue;
        }
        if total_chaos >= target_chaos && !goal.notified_reached {
            fired_titles.push((goal.id, goal.name.clone(), goal.target_qty, target_chaos));
        } else if total_chaos < target_chaos * 0.95 && goal.notified_reached {
            reset_ids.push(goal.id);
        }
    }

    for id in reset_ids {
        let _ = db.set_goal_notified_reached(id, false);
        if let Some(goal) = g.goals.iter_mut().find(|x| x.id == id) {
            goal.notified_reached = false;
        }
    }

    for (id, name, qty, target_chaos) in fired_titles {
        let _ = db.set_goal_notified_reached(id, true);
        if let Some(goal) = g.goals.iter_mut().find(|x| x.id == id) {
            goal.notified_reached = true;
        }
        let qty_pfx = if qty > 1 { format!("{qty}x ") } else { String::new() };
        let title = format!("Goal Reached: {qty_pfx}{name}");
        let body = format!(
            "Budget {} covers target price {} (Stash + Bag).",
            format_chaos_or_div(total_chaos, div_rate),
            format_chaos_or_div(target_chaos, div_rate)
        );
        send_goal_reached_notification(&title, &body);
        g.status_banner = format!("Goal reached: {qty_pfx}{name} — desktop alert sent.");
    }
}

async fn run_tracker_loop(
    handle: TrackerHandle,
    api: PoeApiClient,
    db: WealthDb,
    mut cmd_rx: mpsc::UnboundedReceiver<TrackerCommand>,
    mut poesessid: String,
) {
    let (zone_tx, mut zone_rx) = mpsc::unbounded_channel::<ZoneEvent>();
    let mut watcher_stop: Option<oneshot::Sender<()>> = None;

    let initial_log_path = handle.state.lock().config.client_log_path.clone();
    if !initial_log_path.trim().is_empty() {
        watcher_stop = Some(spawn_client_log_watcher(
            PathBuf::from(&initial_log_path),
            zone_tx.clone(),
        ));
    }

    let mut auto_stash_tick = tokio::time::interval(Duration::from_secs(60));
    let mut mins_since_auto_stash: u32 = 0;
    let mut login_in_flight = false;

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    TrackerCommand::FetchLeagues => {
                        if let Ok(leagues) = fetch_active_leagues().await {
                            let mut g = handle.state.lock();
                            g.available_leagues = leagues;
                            drop(g);
                            handle.request_repaint();
                        }
                    }
                    TrackerCommand::RefreshPrices { force } => {
                        let league = handle.state.lock().config.league.clone();
                        let need_fetch = force || PriceTable::load_cached(&league, 25).is_none();
                        if !need_fetch {
                            if let Some(cached) = PriceTable::load_cached(&league, 25) {
                                let mut g = handle.state.lock();
                                g.status_banner = format!(
                                    "Loaded {} {} prices from cache (1 div = {:.1}c)",
                                    cached.total_entries, cached.league, cached.divine_chaos
                                );
                                g.prices = cached;
                                reload_valuation_from_db(&mut g, &db);
                                drop(g);
                                handle.request_repaint();
                            }
                            continue;
                        }
                        set_busy(&handle, Some(format!("Fetching poe.ninja prices for {league}...")));
                        match PriceTable::fetch_live(&league).await {
                            Ok(table) => {
                                let mut g = handle.state.lock();
                                g.status_banner = format!(
                                    "Synced {} {} prices from poe.ninja (1 div = {:.1}c)",
                                    table.total_entries, table.league, table.divine_chaos
                                );
                                g.last_error = None;
                                g.prices = table;
                                reload_valuation_from_db(&mut g, &db);
                            }
                            Err(err) => {
                                let mut g = handle.state.lock();
                                g.last_error = Some(format!("poe.ninja error: {err:#}"));
                            }
                        }
                        if !handle.is_stash_sync_running() {
                            set_busy(&handle, None);
                        }
                    }
                    TrackerCommand::FetchCharacters => {
                        let cfg = handle.state.lock().config.clone();
                        set_busy(&handle, Some("Fetching characters from GGG...".to_string()));
                        match api.fetch_characters(&cfg.account_name, &cfg.realm, &poesessid).await {
                            Ok(chars) => {
                                let _ = db.replace_characters(&chars);
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
                                let current_in_league = chars.iter().any(|c| {
                                    c.name == g.config.character_name
                                        && c.league.eq_ignore_ascii_case(&g.config.league)
                                });
                                if g.config.character_name.is_empty() || !current_in_league {
                                    if let Some(best) = chars
                                        .iter()
                                        .filter(|c| c.league.eq_ignore_ascii_case(&g.config.league))
                                        .max_by_key(|c| c.level)
                                        .or_else(|| chars.iter().max_by_key(|c| c.level))
                                    {
                                        g.config.character_name = best.name.clone();
                                        let _ = save_config(&g.config);
                                    }
                                }
                                let league_count = chars
                                    .iter()
                                    .filter(|c| c.league.eq_ignore_ascii_case(&g.config.league))
                                    .count();
                                g.status_banner = format!(
                                    "Loaded {} characters in {} ({} total)",
                                    league_count,
                                    g.config.league,
                                    chars.len()
                                );
                                g.characters = chars;
                                g.last_error = None;
                            }
                            Err(err) => {
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
                                g.last_error = Some(format!("{err:#}"));
                            }
                        }
                        if !handle.is_stash_sync_running() {
                            set_busy(&handle, None);
                        }
                    }
                    TrackerCommand::FetchStashTabList => {
                        let cfg = handle.state.lock().config.clone();
                        set_busy(&handle, Some("Fetching stash tab list (1 request)...".to_string()));
                        match api
                            .fetch_stash_tab(&cfg.account_name, &cfg.league, &cfg.realm, 0, None, true, &poesessid)
                            .await
                        {
                            Ok((tabs, first_items)) => {
                                let _ = db.replace_stash_tabs(&cfg.league, &tabs);
                                if let Some(tab0) = tabs.iter().find(|t| t.index == 0 && !t.hidden) {
                                    let _ = db.upsert_tab_items(&cfg.league, &tab0.id, &first_items);
                                }
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
                                let playable_tabs: Vec<&StashTabMeta> = tabs
                                    .iter()
                                    .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
                                    .collect();
                                if g.config.tracked_tab_ids.is_empty() {
                                    g.config.tracked_tab_ids =
                                        playable_tabs.iter().map(|t| t.id.clone()).collect();
                                    let _ = save_config(&g.config);
                                }
                                g.status_banner = format!(
                                    "Found {} stash tabs in {} (saved to SQLite)",
                                    playable_tabs.len(),
                                    g.config.league
                                );
                                g.stash_tabs = tabs;
                                g.last_error = None;
                                reload_valuation_from_db(&mut g, &db);
                            }
                            Err(err) => {
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
                                g.last_error = Some(format!("{err:#}"));
                            }
                        }
                        if !handle.is_stash_sync_running() {
                            set_busy(&handle, None);
                        }
                    }
                    TrackerCommand::RefreshTrackedStash => {
                        if handle
                            .sync_running
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_err()
                        {
                            continue;
                        }
                        mins_since_auto_stash = 0;
                        handle.sync_cancel.store(false, Ordering::Relaxed);
                        let h = handle.clone();
                        let api_c = api.clone();
                        let db_c = db.clone();
                        let sess_c = poesessid.clone();
                        tokio::spawn(async move {
                            refresh_tracked_stash_flow(&h, &api_c, &db_c, &sess_c).await;
                            h.sync_running.store(false, Ordering::SeqCst);
                            h.request_repaint();
                        });
                    }
                    TrackerCommand::SnapshotBackpackNow => {
                        snapshot_backpack_flow(&handle, &api, &db, &poesessid, false, false).await;
                    }
                    TrackerCommand::FinishManualRun => {
                        snapshot_backpack_flow(&handle, &api, &db, &poesessid, true, false).await;
                        handle.state.lock().active_run = None;
                        handle.request_repaint();
                    }
                    TrackerCommand::DeleteRun(run_id) => {
                        let _ = db.delete_run(run_id);
                        let mut g = handle.state.lock();
                        if let Some(pos) = g.runs.iter().position(|r| r.id == Some(run_id)) {
                            let removed = g.runs.remove(pos);
                            if removed.ended_at >= g.session_started_at {
                                g.session_profit_chaos -= removed.total_chaos;
                            }
                            g.status_banner = format!("Deleted run ({}) from history.", removed.zone);
                        }
                        if g.active_run
                            .as_ref()
                            .is_some_and(|a| a.saved_run_id == Some(run_id))
                        {
                            g.active_run = None;
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::ResetSession => {
                        let mut g = handle.state.lock();
                        g.session_started_at = Utc::now();
                        g.session_profit_chaos = 0.0;
                        g.active_run = None;
                        g.status_banner = "Session profit & div/hr timer reset.".to_string();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SaveSettings { config, new_poesessid } => {
                        let prev_log = handle.state.lock().config.client_log_path.clone();
                        let prev_league = handle.state.lock().config.league.clone();
                        if let Some(raw_sess) = new_poesessid {
                            if let Err(err) = save_poesessid(&raw_sess) {
                                handle.state.lock().last_error =
                                    Some(format!("Failed saving session key: {err}"));
                            } else {
                                poesessid = raw_sess.trim().to_string();
                            }
                        }
                        if let Err(err) = save_config(&config) {
                            handle.state.lock().last_error =
                                Some(format!("Failed saving config: {err}"));
                        } else {
                            let mut g = handle.state.lock();
                            let league_changed = config.league != prev_league;
                            g.config = config.clone();
                            g.poesessid_configured = !poesessid.is_empty();
                            if league_changed {
                                g.stash_tabs = db.load_stash_tabs(&config.league).unwrap_or_default();
                                g.net_worth_history = db
                                    .load_net_worth_snapshots(&config.league, 2000)
                                    .unwrap_or_default();
                                g.runs = db.load_runs(&config.league, 500).unwrap_or_default();
                                g.goals = db.load_goals(&config.league).unwrap_or_default();
                                g.last_stash_sync = db.last_stash_sync_time(&config.league);
                            }
                            reload_valuation_from_db(&mut g, &db);
                            g.status_banner = "Settings saved locally.".to_string();
                            g.last_error = None;
                        }
                        if config.client_log_path != prev_log {
                            if let Some(stop) = watcher_stop.take() {
                                let _ = stop.send(());
                            }
                            if !config.client_log_path.trim().is_empty() {
                                watcher_stop = Some(spawn_client_log_watcher(
                                    PathBuf::from(&config.client_log_path),
                                    zone_tx.clone(),
                                ));
                            }
                        }
                        if config.league != prev_league {
                            let _ = handle
                                .cmd_tx
                                .send(TrackerCommand::RefreshPrices { force: false });
                            if !poesessid.is_empty() && !config.account_name.trim().is_empty() {
                                let _ = handle.cmd_tx.send(TrackerCommand::FetchStashTabList);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::SelectCharacter(char_name) => {
                        let trimmed = char_name.trim().to_string();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let should_sync_bag = {
                            let mut g = handle.state.lock();
                            g.config.character_name = trimmed.clone();
                            let _ = save_config(&g.config);
                            g.active_run = None;
                            g.last_backpack_sync =
                                db.last_backpack_sync_time(&g.config.league, &trimmed);
                            reload_valuation_from_db(&mut g, &db);
                            g.status_banner = format!(
                                "Switched active character to {trimmed} — syncing backpack..."
                            );
                            !poesessid.is_empty() && !g.config.account_name.trim().is_empty()
                        };
                        handle.request_repaint();
                        if should_sync_bag {
                            snapshot_backpack_flow(&handle, &api, &db, &poesessid, false, false)
                                .await;
                        }
                    }
                    TrackerCommand::UpdateStashViewTabs(tab_ids) => {
                        let mut g = handle.state.lock();
                        g.config.stash_view_tab_ids = tab_ids;
                        let _ = save_config(&g.config);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::UpdateCurrencyRatePairs(mut pairs) => {
                        pairs.truncate(3);
                        if pairs.is_empty() {
                            pairs = crate::config::default_currency_rate_pairs();
                        }
                        let mut g = handle.state.lock();
                        g.config.currency_rate_pairs = pairs;
                        let _ = save_config(&g.config);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::AddTrackedGoal {
                        name,
                        variant,
                        raw_category,
                    } => {
                        let league = handle.state.lock().config.league.clone();
                        match db.upsert_tracked_goal(&league, &name, &variant, &raw_category) {
                            Ok(id) => {
                                // Seed immediate sparkline history + cached icon so UI renders instantaneously
                                let seed_payload = {
                                    let g = handle.state.lock();
                                    let fallback_icon = g
                                        .items
                                        .iter()
                                        .find(|it| {
                                            it.name.eq_ignore_ascii_case(&name) && !it.icon.is_empty()
                                        })
                                        .map(|it| it.icon.clone())
                                        .unwrap_or_default();
                                    let matched_price = g
                                        .prices
                                        .by_name
                                        .get(&name.to_ascii_lowercase())
                                        .and_then(|rows| {
                                            rows.iter()
                                                .find(|e| {
                                                    e.variant.eq_ignore_ascii_case(&variant)
                                                        && (raw_category.is_empty()
                                                            || e.category
                                                                .eq_ignore_ascii_case(&raw_category))
                                                })
                                                .or_else(|| rows.first())
                                        });
                                    let last_unit_chaos =
                                        matched_price.map(|e| e.chaos).unwrap_or(0.0);
                                    let spark_hist = matched_price
                                        .map(|e| build_history_from_sparkline(e.chaos, &e.sparkline))
                                        .unwrap_or_default();
                                    if !fallback_icon.is_empty()
                                        || !spark_hist.is_empty()
                                        || last_unit_chaos > 0.0
                                    {
                                        Some(GoalDetailsPayload {
                                            icon: fallback_icon,
                                            base_type: String::new(),
                                            level_required: None,
                                            item_class: if raw_category.starts_with("Unique") {
                                                3
                                            } else if raw_category == "DivinationCard" {
                                                6
                                            } else if raw_category == "SkillGem"
                                                || raw_category == "ImbuedGem"
                                            {
                                                4
                                            } else {
                                                5
                                            },
                                            properties: Vec::new(),
                                            implicit_mods: Vec::new(),
                                            explicit_mods: Vec::new(),
                                            flavour_text: String::new(),
                                            description: String::new(),
                                            listing_count: 0,
                                            last_unit_chaos,
                                            history: spark_hist,
                                        })
                                    } else {
                                        None
                                    }
                                };
                                if let Some(seed) = seed_payload {
                                    let _ = db.update_goal_details(id, &seed);
                                }
                                let mut g = handle.state.lock();
                                g.goals = db.load_goals(&league).unwrap_or_default();
                                g.status_banner =
                                    format!("Added \"{name}\" to tracked goals — loading poe.ninja stats...");
                                drop(g);
                                handle.request_repaint();
                                spawn_goal_details_fetch(&handle, id);
                            }
                            Err(err) => {
                                handle.state.lock().last_error =
                                    Some(format!("Failed tracking goal: {err}"));
                                handle.request_repaint();
                            }
                        }
                    }
                    TrackerCommand::RemoveTrackedGoal(id) => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.delete_goal(id);
                        let mut g = handle.state.lock();
                        g.goals = db.load_goals(&league).unwrap_or_default();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetActiveGoal(id) => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.set_active_goal(&league, id);
                        let mut g = handle.state.lock();
                        g.goals = db.load_goals(&league).unwrap_or_default();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetGoalQuantity { id, qty } => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.set_goal_qty(id, qty);
                        let mut g = handle.state.lock();
                        g.goals = db.load_goals(&league).unwrap_or_default();
                        check_and_fire_goal_notifications(&mut g, &db);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::ToggleGoalNotify(id) => {
                        let (league, next_enabled) = {
                            let g = handle.state.lock();
                            let cur = g
                                .goals
                                .iter()
                                .find(|x| x.id == id)
                                .map(|x| x.notify_on_reach)
                                .unwrap_or(false);
                            (g.config.league.clone(), !cur)
                        };
                        let _ = db.set_goal_notify(id, next_enabled);
                        let mut g = handle.state.lock();
                        g.goals = db.load_goals(&league).unwrap_or_default();
                        if let Some(goal) = g.goals.iter().find(|x| x.id == id) {
                            g.status_banner = if next_enabled {
                                format!(
                                    "Goal alert armed for {} (right-click bell to test desktop notification).",
                                    goal.name
                                )
                            } else {
                                format!("Goal alert muted for {}.", goal.name)
                            };
                        }
                        if next_enabled {
                            check_and_fire_goal_notifications(&mut g, &db);
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::TestGoalNotification(id) => {
                        let g = handle.state.lock();
                        if let Some(goal) = g.goals.iter().find(|x| x.id == id) {
                            let div_rate = g.divine_chaos();
                            let unit_c = g
                                .lookup_goal_price(goal)
                                .map(|e| e.chaos)
                                .filter(|&v| v > 0.0)
                                .unwrap_or(goal.last_unit_chaos);
                            let target_c = unit_c * goal.target_qty.max(1) as f64;
                            send_goal_reached_notification(
                                &format!("PoE Wealth Alert Test: {}", goal.name),
                                &format!(
                                    "Desktop alert active. Budget {} / Target {}.",
                                    format_chaos_or_div(g.total_chaos, div_rate),
                                    format_chaos_or_div(target_c, div_rate)
                                ),
                            );
                        }
                    }
                    TrackerCommand::RefreshGoalDetails(id) => {
                        spawn_goal_details_fetch(&handle, id);
                    }
                    TrackerCommand::GoalDetailsLoaded { id, payload } => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.update_goal_details(id, &payload);
                        let mut g = handle.state.lock();
                        g.goals = db.load_goals(&league).unwrap_or_default();
                        if let Some(goal) = g.goals.iter().find(|x| x.id == id) {
                            g.status_banner = format!(
                                "Updated goal details for {} ({} historic points)",
                                goal.name,
                                goal.history.len()
                            );
                        }
                        check_and_fire_goal_notifications(&mut g, &db);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::LaunchWebLogin => {
                        if login_in_flight {
                            continue;
                        }
                        login_in_flight = true;
                        {
                            let mut g = handle.state.lock();
                            g.last_error = None;
                            g.busy_message = Some("Waiting for Path of Exile sign-in...".to_string());
                        }
                        handle.request_repaint();

                        let tx = handle.cmd_tx.clone();
                        tokio::spawn(async move {
                            let res = match std::env::current_exe() {
                                Ok(exe) => {
                                    match tokio::process::Command::new(exe)
                                        .arg("--login-window")
                                        .stdout(std::process::Stdio::piped())
                                        .stderr(std::process::Stdio::null())
                                        .output()
                                        .await
                                    {
                                        Ok(out) => {
                                            let text = String::from_utf8_lossy(&out.stdout);
                                            Ok(parse_login_stdout(&text))
                                        }
                                        Err(e) => Err(format!("Failed to open sign-in window: {e}")),
                                    }
                                }
                                Err(e) => Err(format!("Could not locate executable: {e}")),
                            };
                            let _ = tx.send(TrackerCommand::WebLoginCompleted(res));
                        });
                    }
                    TrackerCommand::WebLoginCompleted(result) => {
                        login_in_flight = false;
                        if !handle.is_stash_sync_running() {
                            set_busy(&handle, None);
                        }
                        match result {
                            Ok(Some(login)) => {
                                if let Err(err) = save_poesessid(&login.poesessid) {
                                    handle.state.lock().last_error =
                                        Some(format!("Failed saving session key: {err}"));
                                } else {
                                    poesessid = login.poesessid.trim().to_string();
                                    let should_fetch = {
                                        let mut g = handle.state.lock();
                                        g.poesessid_configured = !poesessid.is_empty();
                                        g.last_error = None;
                                        if let Some(acct) = login.account_name {
                                            if !acct.trim().is_empty() {
                                                g.config.account_name = acct.trim().to_string();
                                                let _ = save_config(&g.config);
                                            }
                                        }
                                        let acct_disp = if g.config.account_name.is_empty() {
                                            "Path of Exile".to_string()
                                        } else {
                                            g.config.account_name.clone()
                                        };
                                        g.status_banner = format!(
                                            "Signed in as {acct_disp} — session saved locally (0600)."
                                        );
                                        !g.config.account_name.trim().is_empty()
                                    };
                                    if should_fetch {
                                        let _ = handle.cmd_tx.send(TrackerCommand::FetchCharacters);
                                        let _ =
                                            handle.cmd_tx.send(TrackerCommand::FetchStashTabList);
                                    }
                                }
                            }
                            Ok(None) => {
                                let mut g = handle.state.lock();
                                g.status_banner =
                                    "Sign-in window closed without authenticating.".to_string();
                            }
                            Err(msg) => {
                                let mut g = handle.state.lock();
                                g.last_error = Some(msg);
                            }
                        }
                        handle.request_repaint();
                    }
                }
            }

            Some(zone_ev) = zone_rx.recv() => {
                let (was_safe, auto_track, can_query) = {
                    let mut g = handle.state.lock();
                    let prev_safe = g.in_safe_zone;
                    g.current_zone = zone_ev.zone_name.clone();
                    g.in_safe_zone = zone_ev.is_safe_zone;
                    let can_q = !poesessid.is_empty()
                        && !g.config.account_name.trim().is_empty()
                        && !g.config.character_name.trim().is_empty();
                    (prev_safe, g.config.auto_run_tracking, can_q)
                };
                handle.request_repaint();

                if zone_ev.is_live && auto_track && can_query {
                    if was_safe && !zone_ev.is_safe_zone {
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                        start_run_baseline(
                            &handle,
                            &api,
                            &db,
                            &poesessid,
                            &zone_ev.zone_name,
                            zone_ev.instance_seed,
                        )
                        .await;
                    } else if !was_safe && zone_ev.is_safe_zone {
                        tokio::time::sleep(Duration::from_millis(2000)).await;
                        snapshot_backpack_flow(&handle, &api, &db, &poesessid, true, true).await;
                    }
                }
            }

            _ = auto_stash_tick.tick() => {
                let (interval_mins, ready) = {
                    let g = handle.state.lock();
                    (
                        g.config.auto_stash_refresh_mins,
                        !poesessid.is_empty()
                            && !g.config.account_name.trim().is_empty()
                            && !handle.is_stash_sync_running()
                            && g.busy_message.is_none(),
                    )
                };
                if interval_mins > 0 && ready {
                    mins_since_auto_stash += 1;
                    if mins_since_auto_stash >= interval_mins {
                        mins_since_auto_stash = 0;
                        let _ = handle.cmd_tx.send(TrackerCommand::RefreshTrackedStash);
                    }
                }
            }
        }
    }
}

async fn start_run_baseline(
    handle: &TrackerHandle,
    api: &PoeApiClient,
    db: &WealthDb,
    poesessid: &str,
    zone_name: &str,
    instance_seed: Option<u64>,
) {
    let cfg = handle.state.lock().config.clone();
    if !handle.is_stash_sync_running() {
        set_busy(
            handle,
            Some(format!("Run started ({zone_name}) — snapshotting backpack...")),
        );
    }
    match api
        .fetch_character_items(&cfg.account_name, &cfg.character_name, &cfg.realm, poesessid)
        .await
    {
        Ok(items) => {
            let _ = db.replace_backpack_items(&cfg.league, &cfg.character_name, &items);
            let baseline_items = snapshot_backpack_map(&items);
            let now = Utc::now();
            let mut g = handle.state.lock();
            g.quota = api.limiter().snapshot();
            g.last_backpack_sync = Some(now);

            // If re-entering the EXACT same map instance seed (mid-map portal back after dumping loot),
            // keep accumulating into the same run with a fresh post-dump baseline!
            let resuming_same_map = g.active_run.as_ref().is_some_and(|a| {
                !a.in_map_now && instance_seed.is_some() && a.seed == instance_seed
            });
            if resuming_same_map {
                if let Some(active) = g.active_run.as_mut() {
                    active.portals += 1;
                    active.in_map_now = true;
                    active.portal_entered_at = now;
                    active.baseline_items = baseline_items;
                    let pnum = active.portals;
                    let z = active.zone.clone();
                    g.status_banner = format!(
                        "Resumed {z} (portal #{pnum} on {}, baseline updated)",
                        cfg.character_name
                    );
                }
            } else {
                g.active_run = Some(ActiveRunTracker {
                    zone: zone_name.to_string(),
                    seed: instance_seed,
                    started_at: now,
                    portal_entered_at: now,
                    elapsed_secs: 0,
                    portals: 1,
                    in_map_now: true,
                    saved_run_id: None,
                    last_recorded_chaos: 0.0,
                    baseline_items,
                    accumulated_loot: HashMap::new(),
                });
                g.status_banner = format!(
                    "Tracking run in {zone_name} on {} (baseline saved)",
                    cfg.character_name
                );
            }
            g.last_error = None;
            reload_valuation_from_db(&mut g, db);
        }
        Err(err) => {
            let mut g = handle.state.lock();
            g.quota = api.limiter().snapshot();
            g.last_error = Some(format!("{err:#}"));
        }
    }
    if !handle.is_stash_sync_running() {
        set_busy(handle, None);
    }
}

async fn snapshot_backpack_flow(
    handle: &TrackerHandle,
    api: &PoeApiClient,
    db: &WealthDb,
    poesessid: &str,
    complete_active_run: bool,
    allow_flush_retry: bool,
) {
    let cfg = handle.state.lock().config.clone();
    if !handle.is_stash_sync_running() {
        set_busy(
            handle,
            Some(format!(
                "Querying {} backpack (1 API call)...",
                cfg.character_name
            )),
        );
    }
    let first_fetch = api
        .fetch_character_items(&cfg.account_name, &cfg.character_name, &cfg.realm, poesessid)
        .await;

    let mut items = match first_fetch {
        Ok(it) => it,
        Err(err) => {
            let mut g = handle.state.lock();
            g.quota = api.limiter().snapshot();
            g.last_error = Some(format!("{err:#}"));
            drop(g);
            if !handle.is_stash_sync_running() {
                set_busy(handle, None);
            }
            return;
        }
    };

    // Smart GGG API flush retry: if exiting a map and the backpack snapshot at +2.0s is still
    // byte-for-byte identical to the map-entry baseline (no items looted, not even a portal scroll
    // consumed), wait 3.5s and re-query once so delayed GGG zone-exit writes aren't missed.
    let should_retry = complete_active_run && allow_flush_retry && {
        let g = handle.state.lock();
        g.active_run
            .as_ref()
            .is_some_and(|a| a.in_map_now && backpacks_identical(&a.baseline_items, &items))
    };
    if should_retry {
        if !handle.is_stash_sync_running() {
            set_busy(
                handle,
                Some("Waiting for GGG inventory flush (retrying in 3.5s)...".to_string()),
            );
        }
        tokio::time::sleep(Duration::from_millis(3500)).await;
        if let Ok(retried) = api
            .fetch_character_items(&cfg.account_name, &cfg.character_name, &cfg.realm, poesessid)
            .await
        {
            items = retried;
        }
    }

    let _ = db.replace_backpack_items(&cfg.league, &cfg.character_name, &items);

    let mut db_action: Option<(Option<i64>, RunRecord)> = None;
    {
        let mut g = handle.state.lock();
        g.quota = api.limiter().snapshot();
        g.last_backpack_sync = Some(Utc::now());
        g.last_error = None;

        if complete_active_run {
            let has_in_map_run = g.active_run.as_ref().is_some_and(|a| a.in_map_now);
            if has_in_map_run {
                let prices_ref = g.prices.clone();
                let min_c = g.config.min_item_chaos;
                let div_rate = g.divine_chaos();
                if let Some(active) = g.active_run.as_mut() {
                    let ended_at = Utc::now();
                    let portal_secs = ended_at
                        .signed_duration_since(active.portal_entered_at)
                        .num_seconds()
                        .max(1) as u64;
                    active.elapsed_secs += portal_secs;
                    active.in_map_now = false;

                    let portal_deltas =
                        diff_backpack_loot(&active.baseline_items, &items, &prices_ref, min_c);
                    for d in portal_deltas {
                        let key = format!("{}|{}", d.name, d.category);
                        active
                            .accumulated_loot
                            .entry(key)
                            .and_modify(|e| {
                                e.quantity += d.quantity;
                                e.total_chaos += d.total_chaos;
                                if e.icon.is_empty() && !d.icon.is_empty() {
                                    e.icon = d.icon.clone();
                                }
                            })
                            .or_insert(d);
                    }
                    active.accumulated_loot.retain(|_, v| v.quantity != 0);

                    let mut loot: Vec<RunLootDelta> =
                        active.accumulated_loot.values().cloned().collect();
                    // Gained loot descending first, then spent currency (largest cost first)
                    loot.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
                        (true, false) => std::cmp::Ordering::Less,
                        (false, true) => std::cmp::Ordering::Greater,
                        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
                        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
                    });

                    let run_chaos: f64 = loot.iter().map(|l| l.total_chaos).sum();
                    let zone_label = if active.portals > 1 {
                        format!("{} ({} portals)", active.zone, active.portals)
                    } else {
                        active.zone.clone()
                    };
                    let rec = RunRecord {
                        id: active.saved_run_id,
                        started_at: active.started_at,
                        ended_at,
                        duration_secs: active.elapsed_secs.max(1),
                        zone: zone_label.clone(),
                        total_chaos: run_chaos,
                        divine_chaos: div_rate,
                        loot,
                    };
                    let incremental = run_chaos - active.last_recorded_chaos;
                    active.last_recorded_chaos = run_chaos;
                    let saved_id = active.saved_run_id;
                    let dur_s = rec.duration_secs;
                    db_action = Some((saved_id, rec));

                    g.session_profit_chaos += incremental;
                    let sign = if run_chaos >= 0.0 { "+" } else { "" };
                    g.status_banner = format!(
                        "Run updated ({zone_label}): {sign}{:.1}c net in {dur_s}s",
                        run_chaos
                    );
                }
            }
        } else {
            g.status_banner = format!(
                "{} backpack synced ({} bag items, {} total)",
                cfg.character_name,
                items.iter().filter(|i| i.is_backpack()).count(),
                items.len()
            );
        }

        reload_valuation_from_db(&mut g, db);
    }

    if let Some((existing_id, mut rec)) = db_action {
        match existing_id {
            Some(rid) => {
                let _ = db.update_run(rid, &rec);
                let mut g = handle.state.lock();
                if let Some(slot) = g.runs.iter_mut().rev().find(|r| r.id == Some(rid)) {
                    *slot = rec;
                } else {
                    g.runs.push(rec);
                }
            }
            None => {
                if let Ok(new_id) = db.insert_run(&cfg.league, &cfg.character_name, &rec) {
                    rec.id = Some(new_id);
                    let mut g = handle.state.lock();
                    if let Some(active) = g.active_run.as_mut() {
                        active.saved_run_id = Some(new_id);
                        if active.seed.is_none() {
                            g.active_run = None;
                        }
                    }
                    g.runs.push(rec);
                    if g.runs.len() > 500 {
                        g.runs.remove(0);
                    }
                }
            }
        }
        handle.request_repaint();
    }

    if !handle.is_stash_sync_running() {
        set_busy(handle, None);
    }
}

async fn refresh_tracked_stash_flow(
    handle: &TrackerHandle,
    api: &PoeApiClient,
    db: &WealthDb,
    poesessid: &str,
) {
    let cfg = handle.state.lock().config.clone();
    let cancel = handle.sync_cancel.as_ref();
    set_sync_status(handle, Some("Discovering stash tabs...".to_string()), None);

    let (tabs, first_tab_items) = match api
        .fetch_stash_tab_cancellable(
            &cfg.account_name,
            &cfg.league,
            &cfg.realm,
            0,
            None,
            true,
            poesessid,
            Some(cancel),
        )
        .await
    {
        Ok(res) => res,
        Err(err) => {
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

    let playable_tabs: Vec<StashTabMeta> = tabs
        .iter()
        .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
        .cloned()
        .collect();

    let targets: Vec<StashTabMeta> = {
        let mut g = handle.state.lock();
        g.quota = api.limiter().snapshot();
        if g.config.tracked_tab_ids.is_empty() {
            g.config.tracked_tab_ids = playable_tabs.iter().map(|t| t.id.clone()).collect();
            let _ = save_config(&g.config);
        }
        g.stash_tabs = tabs.clone();
        if g.config.sync_all_tabs {
            playable_tabs
        } else {
            let selected: HashSet<String> = g.config.tracked_tab_ids.iter().cloned().collect();
            playable_tabs
                .into_iter()
                .filter(|t| selected.contains(&t.id))
                .collect()
        }
    };

    let total_targets = targets.len();
    if total_targets == 0 {
        let mut g = handle.state.lock();
        g.status_banner = "No stash tabs selected to sync — enable tabs in Settings.".to_string();
        drop(g);
        set_sync_status(handle, None, None);
        return;
    }

    let mut synced_tabs = 0usize;
    let mut cancelled = false;

    for (idx, tab) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        if tab.index == 0 {
            let _ = db.upsert_tab_items(&cfg.league, &tab.id, &first_tab_items);
            synced_tabs += 1;
            {
                let mut g = handle.state.lock();
                g.quota = api.limiter().snapshot();
                reload_valuation_from_db(&mut g, db);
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
                // Commit each tab immediately to SQLite and refresh UI live!
                let _ = db.upsert_tab_items(&cfg.league, &tab.id, &items);
                synced_tabs += 1;
                {
                    let mut g = handle.state.lock();
                    g.quota = api.limiter().snapshot();
                    g.last_error = None;
                    reload_valuation_from_db(&mut g, db);
                    g.sync_progress = Some(SyncProgress {
                        completed: synced_tabs,
                        total: total_targets,
                    });
                }
                handle.request_repaint();
            }
            Err(err) => {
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

    // Refresh character backpack if not cancelled and character is configured (1 extra call)
    if !cancelled && !cfg.character_name.trim().is_empty() {
        set_sync_status(
            handle,
            Some(format!(
                "Syncing character backpack ({}/{})...",
                synced_tabs, total_targets
            )),
            Some(SyncProgress {
                completed: synced_tabs,
                total: total_targets,
            }),
        );
        if let Ok(items) = api
            .fetch_character_items_cancellable(
                &cfg.account_name,
                &cfg.character_name,
                &cfg.realm,
                poesessid,
                Some(cancel),
            )
            .await
        {
            let _ = db.replace_backpack_items(&cfg.league, &cfg.character_name, &items);
            handle.state.lock().last_backpack_sync = Some(Utc::now());
        }
    }

    let point = if synced_tabs > 0 {
        let mut g = handle.state.lock();
        g.quota = api.limiter().snapshot();
        g.last_stash_sync = Some(Utc::now());
        g.last_error = None;
        reload_valuation_from_db(&mut g, db);
        g.status_banner = if cancelled {
            format!(
                "Sync paused at {synced_tabs}/{total_targets} tabs — {synced_tabs} tabs saved to SQLite"
            )
        } else {
            format!(
                "Synced all {synced_tabs}/{total_targets} tabs ({} valued stacks saved to SQLite)",
                g.items.len()
            )
        };
        let pt = NetWorthPoint {
            timestamp: Utc::now(),
            total_chaos: g.total_chaos,
            divine_chaos: g.divine_chaos(),
            stash_chaos: g.stash_chaos,
            backpack_chaos: g.backpack_chaos,
            item_count: g.items.len(),
        };
        g.net_worth_history.push(pt.clone());
        if g.net_worth_history.len() > 2000 {
            g.net_worth_history.remove(0);
        }
        Some(pt)
    } else {
        let mut g = handle.state.lock();
        g.status_banner = "Stash sync cancelled.".to_string();
        None
    };

    if let Some(pt) = point {
        let _ = db.insert_net_worth_snapshot(&cfg.league, &pt);
    }
    set_sync_status(handle, None, None);
}

fn recompute_valuation(
    g: &mut TrackerState,
    stash_items: &[NormalizedItem],
    backpack_items: &[NormalizedItem],
) {
    let min_c = g.config.min_item_chaos.max(0.0);
    let include_gear = g.config.include_equipped_gear;

    let mut grouped: HashMap<(String, String, String, String), PricedItemRow> = HashMap::new();
    let mut stash_chaos = 0.0f64;
    let mut equipped_chaos = 0.0f64;
    let mut backpack_chaos = 0.0f64;
    let mut cat_totals: HashMap<String, f64> = HashMap::new();

    for (is_stash, item) in stash_items
        .iter()
        .map(|i| (true, i))
        .chain(backpack_items.iter().map(|i| (false, i)))
    {
        let is_bag = !is_stash && item.is_backpack();
        let is_equipped = !is_stash && !item.is_backpack();
        if is_equipped && !include_gear {
            continue;
        }
        let Some(m) = g.prices.price_item(item) else {
            continue;
        };
        let row_chaos = m.unit_chaos * (item.stack_size as f64);
        if row_chaos < min_c {
            continue;
        }
        if is_stash {
            stash_chaos += row_chaos;
            *cat_totals.entry(m.category.clone()).or_insert(0.0) += row_chaos;
        } else if is_equipped {
            equipped_chaos += row_chaos;
            *cat_totals.entry(m.category.clone()).or_insert(0.0) += row_chaos;
        } else if is_bag {
            // Track backpack value separately so withdrawing Alchs/Scours/Vaals/Divines from stash
            // into MainInventory NEVER double-counts against stale stash_items!
            backpack_chaos += row_chaos;
        }

        let key = (
            item.display_name.clone(),
            item.source_tab.clone(),
            item.tab_id.clone(),
            m.category.clone(),
        );
        let entry = grouped.entry(key).or_insert_with(|| PricedItemRow {
            name: item.display_name.clone(),
            base_type: item.base_type.clone(),
            category: m.category.clone(),
            source_tab: item.source_tab.clone(),
            tab_id: item.tab_id.clone(),
            quantity: 0,
            unit_chaos: m.unit_chaos,
            total_chaos: 0.0,
            change_7d_pct: m.change_7d_pct,
            sparkline: m.sparkline,
            frame_type: item.frame_type,
            links: item.links,
            icon: item.icon.clone(),
        });
        if entry.icon.is_empty() && !item.icon.is_empty() {
            entry.icon = item.icon.clone();
        }
        entry.quantity = entry.quantity.saturating_add(item.stack_size);
        entry.total_chaos += row_chaos;
    }

    let mut rows: Vec<PricedItemRow> = grouped.into_values().collect();
    rows.sort_by(|a, b| b.total_chaos.total_cmp(&a.total_chaos));

    let mut cats: Vec<(String, f64)> = cat_totals.into_iter().collect();
    cats.sort_by(|a, b| b.1.total_cmp(&a.1));

    g.stash_chaos = stash_chaos;
    g.backpack_chaos = backpack_chaos;
    // Canonical Net Worth = synced Stash (+ equipped gear if enabled). Backpack is kept separate
    // so moving currency stacks between stash and inventory never inflates total assets!
    g.total_chaos = stash_chaos + equipped_chaos;
    g.character_item_count = backpack_items.len();
    g.items = rows;
    g.category_totals = cats;
}

pub fn snapshot_backpack_map(items: &[NormalizedItem]) -> HashMap<String, (u32, NormalizedItem)> {
    let mut map: HashMap<String, (u32, NormalizedItem)> = HashMap::new();
    for item in items.iter().filter(|i| i.is_backpack()) {
        let key = item.diff_key();
        map.entry(key)
            .and_modify(|(cnt, _)| *cnt += item.stack_size)
            .or_insert_with(|| (item.stack_size, item.clone()));
    }
    map
}

fn backpacks_identical(
    baseline: &HashMap<String, (u32, NormalizedItem)>,
    after_items: &[NormalizedItem],
) -> bool {
    let mut after_counts: HashMap<String, u32> = HashMap::new();
    for item in after_items.iter().filter(|i| i.is_backpack()) {
        *after_counts.entry(item.diff_key()).or_insert(0) += item.stack_size;
    }
    if after_counts.len() != baseline.len() {
        return false;
    }
    baseline
        .iter()
        .all(|(k, (qty, _))| after_counts.get(k).copied() == Some(*qty))
}

/// Computes signed per-run net profit deltas (`after - baseline`):
/// - Positive deltas: priced loot gained during the run (`>= min_item_chaos`).
/// - Negative deltas: currency/consumables spent inside the map (e.g. Alchs/Scours/Vaals used on
///   strongboxes/essences, `abs >= min(min_item_chaos, 0.25c)`), ignoring trivial scrolls.
pub fn diff_backpack_loot(
    baseline: &HashMap<String, (u32, NormalizedItem)>,
    after_items: &[NormalizedItem],
    prices: &PriceTable,
    min_item_chaos: f64,
) -> Vec<RunLootDelta> {
    let mut after_counts: HashMap<String, (u32, &NormalizedItem)> = HashMap::new();
    for item in after_items.iter().filter(|i| i.is_backpack()) {
        let key = item.diff_key();
        after_counts
            .entry(key)
            .and_modify(|(cnt, _)| *cnt += item.stack_size)
            .or_insert((item.stack_size, item));
    }

    let mut all_keys: HashSet<&str> = HashSet::new();
    for k in baseline.keys() {
        all_keys.insert(k.as_str());
    }
    for k in after_counts.keys() {
        all_keys.insert(k.as_str());
    }

    let spent_threshold = min_item_chaos.clamp(0.05, 0.25);
    let mut loot = Vec::new();
    for key in all_keys {
        let before = baseline.get(key);
        let after = after_counts.get(key);
        let before_qty = before.map(|(q, _)| *q).unwrap_or(0) as i64;
        let after_qty = after.map(|(q, _)| *q).unwrap_or(0) as i64;
        let delta = after_qty - before_qty;
        if delta == 0 {
            continue;
        }
        let sample_item: &NormalizedItem = match (after, before) {
            (Some((_, it)), _) => it,
            (None, Some((_, it))) => it,
            (None, None) => continue,
        };
        let lower_name = sample_item.display_name.to_ascii_lowercase();
        if delta < 0 && (lower_name == "portal scroll" || lower_name == "scroll of wisdom") {
            continue;
        }
        let Some(m) = prices.price_item(sample_item) else {
            continue;
        };
        let total_chaos = m.unit_chaos * (delta as f64);
        if delta > 0 && total_chaos < min_item_chaos {
            continue;
        }
        if delta < 0 && total_chaos.abs() < spent_threshold {
            continue;
        }
        loot.push(RunLootDelta {
            name: sample_item.display_name.clone(),
            category: m.category,
            quantity: delta.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            unit_chaos: m.unit_chaos,
            total_chaos,
            icon: sample_item.icon.clone(),
        });
    }
    loot.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
    });
    loot
}

fn set_busy(handle: &TrackerHandle, msg: Option<String>) {
    handle.state.lock().busy_message = msg;
    handle.request_repaint();
}

fn set_sync_status(
    handle: &TrackerHandle,
    msg: Option<String>,
    progress: Option<SyncProgress>,
) {
    let mut g = handle.state.lock();
    g.busy_message = msg;
    g.sync_progress = progress;
    drop(g);
    handle.request_repaint();
}

fn spawn_goal_details_fetch(handle: &TrackerHandle, goal_id: i64) {
    let (league, name, variant, raw_cat, fallback_entry, fallback_icon, div_rate) = {
        let g = handle.state.lock();
        let Some(goal) = g.goals.iter().find(|x| x.id == goal_id) else {
            return;
        };
        let fallback_entry = g.lookup_goal_price(goal).cloned();
        let fallback_icon = g
            .items
            .iter()
            .find(|it| it.name.eq_ignore_ascii_case(&goal.name) && !it.icon.is_empty())
            .map(|it| it.icon.clone())
            .unwrap_or_default();
        (
            goal.league.clone(),
            goal.name.clone(),
            goal.variant.clone(),
            goal.raw_category.clone(),
            fallback_entry,
            fallback_icon,
            g.divine_chaos(),
        )
    };

    let tx = handle.cmd_tx.clone();
    tokio::spawn(async move {
        if let Ok(mut payload) = fetch_goal_item_details(
            &league,
            &name,
            &variant,
            &raw_cat,
            fallback_entry.as_ref(),
            div_rate,
        )
        .await
        {
            if payload.icon.is_empty() && !fallback_icon.is_empty() {
                payload.icon = fallback_icon;
            }
            let _ = tx.send(TrackerCommand::GoalDetailsLoaded {
                id: goal_id,
                payload,
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backpack_diff_computes_exact_per_run_profit() {
        let mut prices = PriceTable::default();
        prices.divine_chaos = 190.0;
        prices.by_name.insert(
            "divine orb".into(),
            vec![PriceEntry {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 190.0,
                change_7d_pct: Some(5.0),
                sparkline: vec![0.0, 1.0, 2.0, 3.0, 4.0, 4.5, 5.0],
            }],
        );
        prices.by_name.insert(
            "faceted fossil".into(),
            vec![PriceEntry {
                name: "Faceted Fossil".into(),
                category: "Fossil".into(),
                variant: String::new(),
                chaos: 215.0,
                change_7d_pct: Some(12.0),
                sparkline: vec![0.0, 3.0, 5.0, 7.0, 9.0, 11.0, 12.0],
            }],
        );

        prices.by_name.insert(
            "vaal orb".into(),
            vec![PriceEntry {
                name: "Vaal Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 2.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
            }],
        );
        prices.by_name.insert(
            "orb of scouring".into(),
            vec![PriceEntry {
                name: "Orb of Scouring".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 0.5,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
            }],
        );

        let make_curr = |name: &str, qty: u32| NormalizedItem {
            id: format!("{name}-{qty}"),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: qty,
            frame_type: 5,
            ilvl: 0,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            flask_count_hint: None,
            inventory_id: "MainInventory".into(),
            source_tab: "Backpack".into(),
            tab_id: String::new(),
            icon: String::new(),
        };

        // Carried 20x Scouring & 20x Vaal into map; spent 3x Vaal, looted 1x Fossil, 1x Divine, 8x Chaos
        let before = vec![
            make_curr("Chaos Orb", 10),
            make_curr("Divine Orb", 1),
            make_curr("Orb of Scouring", 20),
            make_curr("Vaal Orb", 20),
        ];
        let after = vec![
            make_curr("Chaos Orb", 18),
            make_curr("Divine Orb", 2),
            make_curr("Faceted Fossil", 1),
            make_curr("Orb of Scouring", 20),
            make_curr("Vaal Orb", 17),
        ];

        let baseline = snapshot_backpack_map(&before);
        assert!(!backpacks_identical(&baseline, &after));
        assert!(backpacks_identical(&baseline, &before));

        let loot = diff_backpack_loot(&baseline, &after, &prices, 1.0);
        assert_eq!(loot.len(), 4);
        assert_eq!(loot[0].name, "Faceted Fossil");
        assert_eq!(loot[0].quantity, 1);
        assert_eq!(loot[1].name, "Divine Orb");
        assert_eq!(loot[1].quantity, 1);
        assert_eq!(loot[2].name, "Chaos Orb");
        assert_eq!(loot[2].quantity, 8);
        assert_eq!(loot[3].name, "Vaal Orb");
        assert_eq!(loot[3].quantity, -3);
        assert!((loot[3].total_chaos - (-6.0)).abs() < 0.01);
        let net_total: f64 = loot.iter().map(|l| l.total_chaos).sum();
        assert!((net_total - (215.0 + 190.0 + 8.0 - 6.0)).abs() < 0.01);

        // Verify withdrawing currency from stash into backpack never double-counts global net worth
        let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
        st.prices = prices;
        let stash = vec![NormalizedItem {
            source_tab: "Currency".into(),
            tab_id: "t1".into(),
            inventory_id: String::new(),
            ..make_curr("Divine Orb", 10)
        }];
        let bag = vec![make_curr("Divine Orb", 5), make_curr("Vaal Orb", 20)];
        recompute_valuation(&mut st, &stash, &bag);
        assert!((st.stash_chaos - 1900.0).abs() < 0.01);
        assert!((st.backpack_chaos - 990.0).abs() < 0.01);
        assert!((st.total_chaos - 1900.0).abs() < 0.01);
    }
}
