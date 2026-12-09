use anyhow::Result;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

use crate::client_log::{spawn_client_log_watcher, ZoneEvent};
use crate::config::{
    database_path, history_path, load_config, load_oauth_tokens, load_poesessid,
    load_screenshot_consent, revoke_screenshot_consent, save_config, save_oauth_tokens,
    save_poesessid, save_screenshot_consent, AppConfig, CurrencyRatePair, ScreenshotConsent,
};
use crate::db::{
    CharacterGearEvent, PendingGearUpgrade, Poe2Snapshot, Poe2SnapshotItemEntry, Poe2VirtualItem,
    Poe2VirtualTab, PriceSpikeGuardRow, SnapshotFilteredSpike, WealthDb,
};
use crate::poe2_screenshot::{
    parse_poe2_stash_screenshot_bytes, warm_poe2_icons_for_tab_kind, ScreenshotParseResult,
};
use crate::goals::{
    build_history_from_sparkline, poe2_goal_db_league_key, send_goal_reached_notification,
    GoalDetailsPayload, TrackedGoal,
};
use crate::login_window::{spawn_and_await_login_window, WebLoginResult};
use crate::oauth::OAuthTokenBundle;
use crate::poe2_api::{
    build_poe2_sorted_league_list, fetch_oauth_poe2_account_leagues, fetch_oauth_poe2_characters,
    fetch_oauth_profile, fetch_poe2_public_leagues, GggAccountProfile, Poe2LeagueCatalog,
};
use crate::poe2_pricing::{format_poe2_rate, resolve_poe2_pricing_league, Poe2PriceTable};
use crate::poe_api::{
    CharacterGearSnapshot, CharacterSummary, ItemTooltipData, NormalizedItem, PoeApiClient,
    StashTabMeta, SYNC_CANCELLED_ERR,
};
use crate::pricing::{
    build_sorted_league_list, format_chaos_or_div, is_private_league, resolve_pricing_league,
    LeagueCatalog, PriceEntry, PriceTable, PricedMatch,
};
use crate::rate_limit::{GggRateLimiter, QuotaSnapshot};
use crate::trade_pricing::{
    apply_gear_costs, apply_unique_roll_bounds, build_initial_character_estimates,
    build_initial_character_gem_estimates, build_initial_character_viscera_estimates,
    sort_gem_estimates, CharacterItemEstimate, TradeEstimateOutcome, TradePriceClient,
    UniqueRollIndex,
};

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
    pub ilvl: u16,
    #[serde(default)]
    pub corrupted: bool,
    #[serde(default = "default_identified")]
    pub identified: bool,
    #[serde(default)]
    pub gem_level: Option<u8>,
    #[serde(default)]
    pub gem_quality: Option<u8>,
    #[serde(default)]
    pub map_tier: Option<u8>,
    #[serde(default)]
    pub map_hint: Option<String>,
    /// Compact variant badge / modifier summary shown in the Stash table and used to keep
    /// distinct gem level/quality variants (e.g. `19/20c`, `1/20`) and Viscera implicit rolls separated.
    #[serde(default)]
    pub variant_label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub tooltip: ItemTooltipData,
}

fn default_identified() -> bool {
    true
}

impl PricedItemRow {
    /// Resolves the canonical PoE visual rarity class (`0` Normal, `1` Magic, `2` Rare,
    /// `3` Unique/Relic, `4` Gem, `5` Currency/Fragment, `6` Divination Card, `15` Viscera).
    pub fn effective_item_class(&self) -> u8 {
        match self.frame_type {
            15 => 15,
            3 | 9 | 10 => 3,
            4 => 4,
            6 => 6,
            5 => 5,
            2 => 2,
            1 => 1,
            0 => match self.category.as_str() {
                "Unique" => 3,
                "Skill Gem" => 4,
                "Div Card" => 6,
                "Viscera" => 15,
                "Currency" | "Fragment" | "Scarab" | "Essence" | "Delve" | "Oil" | "Blight Oil"
                | "Catalyst" | "Delirium Orb" | "Vial" | "Omen" | "Tattoo" | "Thread"
                | "Astrolabe" => 5,
                _ => 0,
            },
            _ => 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2PricedRow {
    pub id: i64,
    pub tab_id: String,
    pub tab_name: String,
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub unit_exalted: f64,
    pub total_exalted: f64,
    pub change_7d_pct: Option<f64>,
    #[serde(default)]
    pub sparkline: Vec<f32>,
    #[serde(default)]
    pub icon: String,
    pub confidence: f32,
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
pub struct SnapshotItemDelta {
    pub name: String,
    pub category: String,
    /// Positive = gained since previous snapshot; negative = spent/traded/consumed.
    pub quantity: i32,
    pub unit_chaos: f64,
    pub total_chaos: f64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotPriceDelta {
    pub name: String,
    pub category: String,
    /// Quantity held across the snapshot boundary (`prev.quantity`).
    pub quantity: u32,
    pub prev_unit_chaos: f64,
    pub curr_unit_chaos: f64,
    /// Signed total market shift: `(curr_unit_chaos - prev_unit_chaos) * quantity`.
    pub total_chaos: f64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomySnapshot {
    pub id: i64,
    pub timestamp: DateTime<Utc>,
    /// Seconds elapsed since previous snapshot (`0` for the first baseline snapshot).
    pub duration_secs: u64,
    pub total_chaos: f64,
    pub delta_chaos: f64,
    pub divine_chaos: f64,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub item_count: usize,
    /// `"auto"` or `"manual"`
    pub trigger_kind: String,
    /// Storage tier (`0` = hot `<7d` in `poe-wealth.db`, `1` = `7-30d` in `poe-wealth-7d.db`,
    /// `2` = `30-180d` in `poe-wealth-30d.db`, `3` = `>=180d` in `poe-wealth-180d.db`).
    #[serde(default)]
    pub archive_tier: u8,
    /// Total `Item Flow` row count recorded for this snapshot (known even before archived blob is decompressed).
    #[serde(default)]
    pub flow_count: usize,
    /// Total `Price Changes` row count recorded for this snapshot (known even before archived blob is decompressed).
    #[serde(default)]
    pub price_count: usize,
    /// Physical item stack quantity changes since the previous snapshot (`Item Flow`, top 120).
    pub deltas: Vec<SnapshotItemDelta>,
    /// Held-item unit price shifts since the previous snapshot (`Price Changes`, top 120).
    #[serde(default)]
    pub price_deltas: Vec<SnapshotPriceDelta>,
    /// Character whose equipped build was valued on this snapshot (prevents cross-character switches
    /// from appearing as fake build value losses or gains).
    #[serde(default)]
    pub build_character: String,
    /// Equipped build value (`gear_chaos + gems_chaos`) captured at snapshot time, strictly separate
    /// from liquid Stash `total_chaos` and `delta_chaos`.
    #[serde(default)]
    pub build_chaos: f64,
    #[serde(default)]
    pub build_delta_chaos: f64,
    #[serde(default)]
    pub gear_chaos: f64,
    #[serde(default)]
    pub gems_chaos: f64,
    /// Character gear & gem upgrade/equip/unequip events committed into this global snapshot.
    #[serde(default)]
    pub gear_events: Vec<CharacterGearEvent>,
}

impl EconomySnapshot {
    pub fn to_net_worth_point(&self) -> NetWorthPoint {
        NetWorthPoint {
            timestamp: self.timestamp,
            total_chaos: self.total_chaos,
            divine_chaos: self.divine_chaos,
            stash_chaos: self.stash_chaos,
            backpack_chaos: self.backpack_chaos,
            item_count: self.item_count,
        }
    }

    pub fn effective_flow_count(&self) -> usize {
        if !self.deltas.is_empty() || self.archive_tier == 0 {
            self.deltas.len()
        } else {
            self.flow_count
        }
    }

    pub fn effective_price_count(&self) -> usize {
        if !self.price_deltas.is_empty() || self.archive_tier == 0 {
            self.price_deltas.len()
        } else {
            self.price_count
        }
    }
}

/// Deterministic local currency-decomposition analysis explaining why a snapshot's Chaos-based
/// delta (`(C1 - C0) / D1`) and its Divine-denominated total (`C1/D1 - C0/D0`) diverged or inverted
/// when the Chaos-per-Divine exchange rate moved between snapshots (zero external APIs).
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotWatchdogNotice {
    pub is_sign_inversion: bool,
    pub prev_chaos: f64,
    pub curr_chaos: f64,
    pub chaos_delta: f64,
    pub prev_divine_rate: f64,
    pub curr_divine_rate: f64,
    pub divine_rate_pct: f64,
    pub prev_total_div: f64,
    pub curr_total_div: f64,
    pub real_div_delta: f64,
    pub nominal_div_delta: f64,
    pub fx_dilution_div: f64,
    pub summary_lines: [String; 2],
    pub short_card_note: String,
}

pub(crate) fn format_grouped_int(val: f64) -> String {
    let rounded = val.round() as i64;
    let neg = rounded < 0;
    let digits = rounded.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub(crate) fn format_signed_grouped_int(val: f64) -> String {
    let rounded = val.round() as i64;
    if rounded > 0 {
        format!("+{}", format_grouped_int(rounded as f64))
    } else if rounded < 0 {
        format_grouped_int(rounded as f64)
    } else {
        "0".to_string()
    }
}

pub fn analyze_snapshot_divergence(
    prev: &EconomySnapshot,
    curr: &EconomySnapshot,
    price_deltas_override: Option<&[SnapshotPriceDelta]>,
) -> Option<SnapshotWatchdogNotice> {
    if curr.duration_secs == 0 || prev.total_chaos <= 0.0 || curr.total_chaos <= 0.0 {
        return None;
    }
    let d0 = prev.divine_chaos.max(20.0);
    let d1 = curr.divine_chaos.max(20.0);
    if !d0.is_finite() || !d1.is_finite() || (d1 - d0).abs() < 0.5 {
        return None;
    }

    let c0 = prev.total_chaos;
    let c1 = curr.total_chaos;
    let prev_div = c0 / d0;
    let curr_div = c1 / d1;
    let chaos_delta = curr.delta_chaos;
    let nominal_div_delta = chaos_delta / d1;
    let real_div_delta = curr_div - prev_div;
    let fx_dilution_div = real_div_delta - nominal_div_delta;
    let div_rate_pct = ((d1 - d0) / d0) * 100.0;
    let signed_c = format_signed_grouped_int(chaos_delta);

    let p_deltas = price_deltas_override.unwrap_or(&curr.price_deltas);
    let held_div_qty: u32 = p_deltas
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case("Divine Orb"))
        .map(|d| d.quantity)
        .unwrap_or(0);

    // 1. Positive Chaos delta (+X div badge) while actual Divine total dropped (Divine rose in Chaos)
    if chaos_delta >= d1 * 0.25 && real_div_delta <= -0.5 && d1 > d0 {
        let line1 = if held_div_qty > 0 {
            format!("Chaos value grew by {signed_c}c (including {held_div_qty} held Divines).")
        } else {
            format!(
                "Chaos value grew by {signed_c}c ({nominal_div_delta:+.1} div at current rate)."
            )
        };
        let line2 = format!(
            "Divines rose {div_rate_pct:+.1}%, so Chaos items buy {:.1} fewer Divines.",
            real_div_delta.abs()
        );
        let short_card_note = format!(
            "{signed_c}c, but {real_div_delta:+.1} div total (1d: {d0:.0}c->{d1:.0}c)"
        );
        return Some(SnapshotWatchdogNotice {
            is_sign_inversion: true,
            prev_chaos: c0,
            curr_chaos: c1,
            chaos_delta,
            prev_divine_rate: d0,
            curr_divine_rate: d1,
            divine_rate_pct: div_rate_pct,
            prev_total_div: prev_div,
            curr_total_div: curr_div,
            real_div_delta,
            nominal_div_delta,
            fx_dilution_div,
            summary_lines: [line1, line2],
            short_card_note,
        });
    }

    // 2. Negative Chaos delta (-X div badge) while actual Divine total grew (Divine fell in Chaos)
    if chaos_delta <= -d1 * 0.25 && real_div_delta >= 0.5 && d1 < d0 {
        let line1 = format!("Chaos value dipped by {signed_c}c.");
        let line2 = format!(
            "Divines dropped {:.1}%, so Chaos items buy +{real_div_delta:.1} more Divines.",
            div_rate_pct.abs()
        );
        let short_card_note = format!(
            "{signed_c}c, but +{real_div_delta:.1} div total (1d: {d0:.0}c->{d1:.0}c)"
        );
        return Some(SnapshotWatchdogNotice {
            is_sign_inversion: true,
            prev_chaos: c0,
            curr_chaos: c1,
            chaos_delta,
            prev_divine_rate: d0,
            curr_divine_rate: d1,
            divine_rate_pct: div_rate_pct,
            prev_total_div: prev_div,
            curr_total_div: curr_div,
            real_div_delta,
            nominal_div_delta,
            fx_dilution_div,
            summary_lines: [line1, line2],
            short_card_note,
        });
    }

    // 3. Large same-sign exchange-rate distortion (>= 4% Divine shift AND >= 4 Divines dilution/boost)
    if div_rate_pct.abs() >= 4.0 && fx_dilution_div.abs() >= 4.0 {
        let line1 = format!(
            "Chaos value changed by {signed_c}c ({nominal_div_delta:+.1} div at current rate)."
        );
        let line2 = format!(
            "A {div_rate_pct:+.1}% Divine rate shift moved buying power by {fx_dilution_div:+.1} div."
        );
        let short_card_note = format!(
            "{signed_c}c · Buying power {real_div_delta:+.1} div (1d: {d0:.0}c->{d1:.0}c)"
        );
        return Some(SnapshotWatchdogNotice {
            is_sign_inversion: false,
            prev_chaos: c0,
            curr_chaos: c1,
            chaos_delta,
            prev_divine_rate: d0,
            curr_divine_rate: d1,
            divine_rate_pct: div_rate_pct,
            prev_total_div: prev_div,
            curr_total_div: curr_div,
            real_div_delta,
            nominal_div_delta,
            fx_dilution_div,
            summary_lines: [line1, line2],
            short_card_note,
        });
    }

    None
}

/// Hard memory ceiling on decompressed historical snapshot payloads held simultaneously in RAM.
pub const MAX_ARCHIVED_SNAPSHOT_CACHE: usize = 32;
/// Maximum lightweight 120-byte snapshot summary headers loaded per league (`50,000` ~= 6 MB max).
pub const MAX_LOADED_SNAPSHOT_HEADERS: usize = 50_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchivedSnapshotPayload {
    pub deltas: Vec<SnapshotItemDelta>,
    pub price_deltas: Vec<SnapshotPriceDelta>,
}

/// Bounded 32-slot LRU cache for decompressed historical snapshot detail payloads (`>= 7 days` old),
/// guaranteeing decompressed snapshot memory stays under ~1 MB even when scrolling 3,000+ snapshots.
#[derive(Debug, Clone, Default)]
pub struct SnapshotArchiveLru {
    entries: std::collections::VecDeque<(i64, Arc<ArchivedSnapshotPayload>)>,
}

impl SnapshotArchiveLru {
    pub fn get(&self, snapshot_id: i64) -> Option<&Arc<ArchivedSnapshotPayload>> {
        self.entries
            .iter()
            .rev()
            .find(|(id, _)| *id == snapshot_id)
            .map(|(_, p)| p)
    }

    pub fn contains(&self, snapshot_id: i64) -> bool {
        self.entries.iter().any(|(id, _)| *id == snapshot_id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn insert(&mut self, snapshot_id: i64, payload: Arc<ArchivedSnapshotPayload>) {
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == snapshot_id) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= MAX_ARCHIVED_SNAPSHOT_CACHE {
            self.entries.pop_front();
        }
        self.entries.push_back((snapshot_id, payload));
    }

    pub fn remove(&mut self, snapshot_id: i64) {
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == snapshot_id) {
            self.entries.remove(pos);
        }
    }
}

/// Suspicious price growth item quarantined from Net Worth, `Divine/hr`, and SQLite Snapshots
/// until the user inspects its 7-day trend graph and confirms or rejects the spike.
#[derive(Debug, Clone)]
pub struct PendingPriceSpike {
    pub item_key: String,
    pub name: String,
    pub variant_label: String,
    pub category: String,
    pub icon: String,
    pub quantity: u32,
    pub historic_unit_chaos: f64,
    pub spiked_unit_chaos: f64,
    pub stack_jump_chaos: f64,
    pub graph_slots: Vec<Option<f32>>,
    pub change_7d_pct: Option<f64>,
    pub active_trade_days: usize,
    pub reason_summary: String,
}

/// Per-row Stash badge state for items currently quarantined (`is_pending = true` -> `SPIKE ?`)
/// or user-clamped to historic (`is_pending = false` -> `CLAMPED`).
#[derive(Debug, Clone)]
pub struct ItemSpikeBadge {
    pub item_key: String,
    pub is_pending: bool,
    pub historic_unit_chaos: f64,
    pub spiked_unit_chaos: f64,
    pub stack_jump_chaos: f64,
}

pub fn spike_badge_lookup_key(name: &str, category: &str, variant_label: &str) -> String {
    format!(
        "{}\x1f{}\x1f{}",
        name.trim().to_ascii_lowercase(),
        category,
        variant_label
    )
}

#[derive(Debug, Clone)]
pub struct BaselineStack {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub unit_chaos: f64,
    pub icon: String,
}

#[derive(Debug, Clone, Default)]
pub struct DbMaintenanceStats {
    pub db_size_bytes: u64,
    pub hot_size_bytes: u64,
    pub archive_size_bytes: u64,
    pub total_snapshots: usize,
    pub archived_snapshots: usize,
    pub total_delta_rows: usize,
    pub promoted_snapshots: usize,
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
    pub league_catalog: LeagueCatalog,
    pub available_leagues: Vec<String>,
    pub characters: Arc<Vec<CharacterSummary>>,
    pub character_gear: Option<Arc<CharacterGearSnapshot>>,
    pub character_gear_loading: bool,
    pub character_gear_error: Option<String>,
    pub character_unique_estimates: Arc<Vec<CharacterItemEstimate>>,
    pub character_gem_estimates: Arc<Vec<CharacterItemEstimate>>,
    pub character_viscera_estimates: Arc<Vec<CharacterItemEstimate>>,
    pub pending_gear_upgrades: Arc<Vec<PendingGearUpgrade>>,
    /// Chronological league-wide build upgrade/equip/unequip history (both queued and snapshot-bound).
    pub gear_upgrade_history: Arc<Vec<CharacterGearEvent>>,
    /// Count of character gear/gem/viscera upgrade events currently queued (`snapshot_id IS NULL`)
    /// waiting for the next global economy snapshot.
    pub queued_gear_snapshot_events: usize,
    /// True after `Sync Char` runs until the next global economy snapshot commits the build state.
    pub char_snapshot_queued: bool,
    /// Persisted approximate build value in Chaos (`build_gear_chaos + build_gems_chaos + build_viscera_chaos`),
    /// loaded immediately from SQLite on startup and kept strictly separate from liquid Stash Net Worth.
    pub build_approx_chaos: f64,
    pub build_approx_priced: usize,
    pub build_approx_total: usize,
    pub build_gear_chaos: f64,
    pub build_gear_priced: usize,
    pub build_gear_total: usize,
    pub build_gems_chaos: f64,
    pub build_gems_priced: usize,
    pub build_gems_total: usize,
    pub build_viscera_chaos: f64,
    pub build_viscera_priced: usize,
    pub build_viscera_total: usize,
    pub character_unique_estimating: bool,
    pub character_unique_progress: Option<(usize, usize)>,
    pub character_unique_error: Option<String>,
    pub viscera_import_busy: bool,
    /// Inline status notice in the Character `Viscera` sub-tab (`(message, is_error)`).
    pub viscera_import_notice: Option<(String, bool)>,
    pub stash_tabs: Arc<Vec<StashTabMeta>>,
    /// Cached item row count per `tab_id` from SQLite (used to badge tabs & power `Non-empty`).
    pub tab_item_counts: Arc<HashMap<String, usize>>,
    pub prices: Arc<PriceTable>,
    /// Persisted historic safe unit baselines & user decisions (`pending` / `confirmed` / `rejected`).
    pub price_spike_guards: Arc<HashMap<String, PriceSpikeGuardRow>>,
    /// Active unconfirmed suspicious price spikes (`>= 2 div` stack jump) awaiting user confirmation.
    pub pending_price_spikes: Arc<Vec<PendingPriceSpike>>,
    /// Fast `O(1)` lookup for Stash row `SPIKE ?` / `CLAMPED` badges.
    pub active_spike_badges: Arc<HashMap<String, ItemSpikeBadge>>,
    pub items: Arc<Vec<PricedItemRow>>,
    pub category_totals: Arc<Vec<(String, f64)>>,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub total_chaos: f64,
    pub character_item_count: usize,
    pub net_worth_history: Arc<Vec<NetWorthPoint>>,
    pub snapshots: Arc<Vec<EconomySnapshot>>,
    /// Bounded 32-slot LRU cache of on-demand decompressed `>=7d` snapshot payloads.
    pub archived_detail_cache: Arc<SnapshotArchiveLru>,
    /// Per-snapshot audit log of clamped, quarantined, rejected, or reverted anomalous API prices.
    pub filtered_spikes_by_snapshot: Arc<HashMap<i64, Vec<SnapshotFilteredSpike>>>,
    pub goals: Arc<Vec<TrackedGoal>>,
    pub session_started_at: DateTime<Utc>,
    pub session_baseline_chaos: f64,
    pub session_profit_chaos: f64,
    /// Snapshot-locked elapsed seconds for the current session (updates strictly on snapshots).
    pub session_elapsed_secs: u64,
    /// Normalized 1-hour physical `Item Flow` farming rate in Chaos/hr over `[last_snapshot - 60m, last_snapshot]`.
    pub hourly_rate_chaos: f64,
    pub current_zone: String,
    pub in_safe_zone: bool,
    pub next_auto_snapshot_at: Option<DateTime<Utc>>,
    pub next_price_refresh_at: Option<DateTime<Utc>>,
    pub last_stash_sync: Option<DateTime<Utc>>,
    pub busy_message: Option<String>,
    pub sync_progress: Option<SyncProgress>,
    pub status_banner: String,
    pub last_error: Option<String>,
    pub quota: QuotaSnapshot,
    pub trade_quota: QuotaSnapshot,
    pub trade_busy_message: Option<String>,
    pub db_path: String,
    pub db_stats: DbMaintenanceStats,
    /// Incremented whenever an unbound account successfully binds -> UI auto-jumps to Stash tab.
    pub onboarding_jump_to_stash_seq: u64,
    /// Incremented whenever DisconnectAccount resets local state -> UI resets cleanly to Settings.
    pub account_reset_seq: u64,
    /// True when a valid or refreshable GGG OAuth 2.1 token bundle is stored locally.
    pub oauth_connected: bool,
    /// True while a GGG OAuth 2.1 PKCE browser sign-in flow is awaiting callback.
    pub oauth_in_flight: bool,
    /// Authenticated GGG account tag (`Name#1234`) resolved via OAuth 2.1 `/profile`.
    pub oauth_account_name: String,
    /// Latest OAuth 2.1 or PoE 2 account error message shown inline in PoE 2 Settings.
    pub oauth_error: Option<String>,
    /// Public + discovered Path of Exile 2 league catalog.
    pub poe2_league_catalog: Poe2LeagueCatalog,
    /// Account-accessible PoE 2 leagues returned by OAuth `GET /account/leagues/poe2`.
    pub poe2_account_leagues: Vec<String>,
    /// Ordered PoE 2 league dropdown options (leagues with account characters first).
    pub poe2_available_leagues: Vec<String>,
    /// Account PoE 2 characters persisted in SQLite (`poe2_characters`) and synced via OAuth 2.1.
    pub poe2_characters: Arc<Vec<CharacterSummary>>,
    /// True while fetching PoE 2 profile, leagues, and characters from GGG OAuth API.
    pub poe2_characters_loading: bool,
    /// Live Path of Exile 2 `poe.ninja/poe2` economy prices + GGG Trade 2 official CDN icon catalog.
    pub poe2_prices: Arc<Poe2PriceTable>,
    /// True while fetching live `poe.ninja/poe2` prices and official Trade 2 static icons.
    pub poe2_prices_loading: bool,
    /// Persistent PoE 2 tracked goals isolated under `poe2:{league}` in SQLite.
    pub poe2_goals: Arc<Vec<TrackedGoal>>,
    /// Live zone name parsed from Path of Exile 2 `Client.txt`.
    pub poe2_current_zone: String,
    pub poe2_in_safe_zone: bool,
    /// Live status banner shown in the top command bar and Settings while in PoE 2 mode.
    pub poe2_status_banner: String,
    /// Explicit local opt-in consent artifact (`screenshot-consent.json`) for offline screenshot import.
    pub screenshot_consent: Option<ScreenshotConsent>,
    /// User-created virtual PoE 2 stash tabs for the active PoE 2 league.
    pub poe2_tabs: Arc<Vec<Poe2VirtualTab>>,
    /// Raw persisted items across all virtual PoE 2 stash tabs for the active PoE 2 league.
    pub poe2_raw_items: Arc<Vec<Poe2VirtualItem>>,
    /// Live priced PoE 2 items across all included virtual tabs, sorted descending by total value.
    pub poe2_priced_items: Arc<Vec<Poe2PricedRow>>,
    /// Aggregate Exalted Orb value across all included PoE 2 virtual tabs.
    pub poe2_total_exalted: f64,
    /// Category breakdown `(category, exalted)` for PoE 2 Asset Allocation.
    pub poe2_category_totals: Arc<Vec<(String, f64)>>,
    /// Recorded PoE 2 economy snapshots for the active PoE 2 league (newest first).
    pub poe2_snapshots: Arc<Vec<Poe2Snapshot>>,
    /// Chronological PoE 2 net worth history (`total_chaos = total_exalted`, `divine_chaos = divine_exalted`).
    pub poe2_net_worth_history: Arc<Vec<NetWorthPoint>>,
    /// True while parsing a user-provided PoE 2 stash screenshot offline.
    pub poe2_parsing_screenshot: bool,
    /// Latest parsed screenshot awaiting user review & verification before applying to a tab.
    pub poe2_pending_parse: Option<Arc<ScreenshotParseResult>>,
    /// Monotonic counter incremented each time a new screenshot parse result arrives.
    pub poe2_parse_seq: u64,
    /// Latest inline screenshot import error message.
    pub poe2_parse_error: Option<String>,
    /// Precomputed item counts per PoE 2 virtual `tab_id` (avoids per-frame `O(tabs * items)` scans).
    pub poe2_tab_item_counts: Arc<HashMap<String, usize>>,
    /// Monotonic generation counters replacing raw `Arc::as_ptr` cache keys (eliminates ABA hazards).
    pub items_gen: u64,
    pub prices_gen: u64,
    pub poe2_prices_gen: u64,
    pub poe2_items_gen: u64,
    pub snapshots_gen: u64,
}

impl TrackerState {
    pub fn is_account_bound(&self) -> bool {
        self.poesessid_configured && !self.config.account_name.trim().is_empty()
    }

    /// True when the user has bound an account and selected stash tabs to track,
    /// but the local SQLite database still has zero recorded snapshots.
    pub fn needs_first_sync_glow(&self) -> bool {
        self.is_account_bound()
            && !self.config.tracked_tab_ids.is_empty()
            && self.snapshots.is_empty()
    }

    pub fn is_trade_query_active(&self) -> bool {
        self.character_unique_estimating
            || self.character_unique_estimates.iter().any(|e| e.checking)
            || self.character_gem_estimates.iter().any(|e| e.checking)
            || self.character_viscera_estimates.iter().any(|e| e.checking)
    }

    pub fn divine_chaos(&self) -> f64 {
        self.prices.divine_chaos.max(1.0)
    }

    pub fn poe2_divine_exalted(&self) -> f64 {
        self.poe2_prices.divine_exalted.max(1.0)
    }

    pub fn poe2_session_exalted_per_hour(&self) -> f64 {
        let Some(latest) = self.poe2_snapshots.first() else {
            return 0.0;
        };
        if self.poe2_snapshots.len() < 2 {
            return 0.0;
        }
        let cutoff = latest.timestamp - chrono::Duration::minutes(60);
        let mut net_exalted = 0.0_f64;
        let mut earliest_ts = latest.timestamp;
        for snap in self.poe2_snapshots.iter() {
            if snap.timestamp < cutoff {
                break;
            }
            earliest_ts = snap.timestamp;
            if !snap.flows.is_empty() {
                let flow_sum: f64 = snap.flows.iter().map(|f| f.value_delta_exalted).sum();
                net_exalted += flow_sum;
            } else {
                net_exalted += snap.delta_exalted;
            }
        }
        let elapsed_secs = latest
            .timestamp
            .signed_duration_since(earliest_ts)
            .num_seconds()
            .max(3600) as f64;
        let hours = elapsed_secs / 3600.0;
        (net_exalted / hours).max(0.0)
    }

    pub fn poe2_session_div_per_hour(&self) -> f64 {
        self.poe2_session_exalted_per_hour() / self.poe2_divine_exalted()
    }

    /// Recomputes live PoE 2 valuation across all `included` virtual tabs using `self.poe2_prices`
    /// and synchronizes chronological `poe2_net_worth_history` from `self.poe2_snapshots`.
    pub fn recompute_poe2_valuation(&mut self) {
        let div_ex = self.poe2_divine_exalted();
        let tab_map: HashMap<&str, (&str, bool)> = self
            .poe2_tabs
            .iter()
            .map(|t| (t.id.as_str(), (t.name.as_str(), t.included)))
            .collect();

        let mut rows: Vec<Poe2PricedRow> = Vec::with_capacity(self.poe2_raw_items.len());
        let mut total_ex = 0.0_f64;
        let mut by_cat: HashMap<String, f64> = HashMap::new();

        for it in self.poe2_raw_items.iter() {
            let Some(&(tab_name, included)) = tab_map.get(it.tab_id.as_str()) else {
                continue;
            };
            if !included || it.quantity == 0 {
                continue;
            }
            let key = it.name.trim().to_ascii_lowercase();
            let price_entry = self.poe2_prices.by_name.get(&key);
            let unit_ex = if key == "exalted orb" {
                1.0
            } else if key == "divine orb" {
                div_ex
            } else {
                price_entry.map(|e| e.exalted_value).unwrap_or(0.0)
            };
            let row_total = unit_ex * it.quantity as f64;
            let category = price_entry
                .map(|e| e.category.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if it.category.trim().is_empty() {
                        "Currency"
                    } else {
                        it.category.trim()
                    }
                })
                .to_string();
            let icon = self
                .poe2_prices
                .icon_for(&it.name)
                .map(str::to_string)
                .or_else(|| {
                    price_entry
                        .map(|e| e.icon.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_else(|| it.icon.clone());

            total_ex += row_total;
            if row_total > 0.0 {
                *by_cat.entry(category.clone()).or_insert(0.0) += row_total;
            }

            rows.push(Poe2PricedRow {
                id: it.id,
                tab_id: it.tab_id.clone(),
                tab_name: tab_name.to_string(),
                name: it.name.clone(),
                category,
                quantity: it.quantity,
                unit_exalted: unit_ex,
                total_exalted: row_total,
                change_7d_pct: price_entry.and_then(|e| e.change_7d_pct),
                sparkline: price_entry
                    .map(|e| e.sparkline.clone())
                    .unwrap_or_default(),
                icon,
                confidence: it.confidence,
            });
        }

        rows.sort_by(|a, b| {
            b.total_exalted
                .total_cmp(&a.total_exalted)
                .then_with(|| a.name.cmp(&b.name))
        });

        let mut cat_totals: Vec<(String, f64)> = by_cat.into_iter().collect();
        cat_totals.sort_by(|a, b| b.1.total_cmp(&a.1));

        let mut tab_counts: HashMap<String, usize> = HashMap::with_capacity(self.poe2_tabs.len());
        for it in self.poe2_raw_items.iter() {
            *tab_counts.entry(it.tab_id.clone()).or_insert(0) += 1;
        }
        self.poe2_tab_item_counts = Arc::new(tab_counts);
        self.poe2_priced_items = Arc::new(rows);
        self.poe2_items_gen = self.poe2_items_gen.wrapping_add(1);
        self.poe2_total_exalted = total_ex;
        self.poe2_category_totals = Arc::new(cat_totals);
        self.rebuild_poe2_net_worth_history();
    }

    pub fn rebuild_poe2_net_worth_history(&mut self) {
        let history: Vec<NetWorthPoint> = self
            .poe2_snapshots
            .iter()
            .rev()
            .map(|s| NetWorthPoint {
                timestamp: s.timestamp,
                total_chaos: s.total_exalted,
                divine_chaos: s.divine_exalted.max(1.0),
                stash_chaos: s.total_exalted,
                backpack_chaos: 0.0,
                item_count: s.item_count,
            })
            .collect();
        self.poe2_net_worth_history = Arc::new(history);
    }

    pub fn lookup_poe2_goal_price(
        &self,
        goal: &TrackedGoal,
    ) -> Option<&crate::poe2_pricing::Poe2PriceEntry> {
        let key = goal.name.trim().to_ascii_lowercase();
        self.poe2_prices.by_name.get(&key)
    }

    /// Resolves the active unit price in Exalted Orbs for a tracked PoE 2 goal.
    /// Custom PoE 2 `Mageblood` affix combinations use their live Trade 2 roll price
    /// (`goal.last_unit_chaos`) instead of the aggregate un-filtered `poe2scout` base price.
    pub fn poe2_goal_unit_exalted(&self, goal: &TrackedGoal) -> f64 {
        let is_custom_variant = !goal.variant.trim().is_empty()
            && crate::goals::is_poe2_mageblood_goal(&goal.name);
        if is_custom_variant {
            if goal.last_unit_chaos > 0.0 {
                return goal.last_unit_chaos;
            }
            return self
                .lookup_poe2_goal_price(goal)
                .map(|e| e.exalted_value)
                .filter(|&v| v > 0.0)
                .or_else(|| goal.history.last().map(|p| p.chaos_value))
                .unwrap_or(0.0);
        }
        self.lookup_poe2_goal_price(goal)
            .map(|e| e.exalted_value)
            .filter(|&v| v > 0.0)
            .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
            .or_else(|| goal.history.last().map(|p| p.chaos_value))
            .unwrap_or(0.0)
    }

    /// Normalized 1-hour farming rate in Divine/hr over the trailing 60-minute window
    /// (`[last_snapshot - 60m, last_snapshot]`), isolating physical `Item Flow` with a 1-hour
    /// minimum denominator so short snapshot intervals never spike.
    pub fn session_div_per_hour(&self) -> f64 {
        self.session_chaos_per_hour() / self.divine_chaos()
    }

    /// Normalized 1-hour farming rate in Chaos/hr over `[last_snapshot - 60m, last_snapshot]`.
    pub fn session_chaos_per_hour(&self) -> f64 {
        if self.session_elapsed_secs == 0 || self.hourly_rate_chaos <= 0.0 {
            return 0.0;
        }
        self.hourly_rate_chaos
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

    pub fn spike_badge_for_row(&self, row: &PricedItemRow) -> Option<&ItemSpikeBadge> {
        let k = spike_badge_lookup_key(&row.name, &row.category, &row.variant_label);
        self.active_spike_badges.get(&k)
    }
}

#[derive(Debug)]
pub enum TrackerCommand {
    RefreshPrices {
        force: bool,
    },
    FetchLeagues,
    FetchCharacters,
    FetchCharacterGear,
    CharacterGearLoaded {
        character_name: String,
        result: Result<(CharacterGearSnapshot, Option<String>), String>,
    },
    /// Rebuilds immediate `poe.ninja` baselines when switching active weapon set (`I | II`).
    SyncCharacterUniqueBaselines {
        weapon_set_two: bool,
    },
    /// Toggles a single checkable modifier in an item's Trade query checklist.
    ToggleCharacterItemMod {
        item_id: String,
        mod_id: String,
    },
    /// Toggles exact-roll vs roll-range floor on a single numeric modifier.
    ToggleCharacterItemModExact {
        item_id: String,
        mod_id: String,
    },
    /// Sets exact-roll vs roll-range floor across all toggleable numeric modifiers on one item.
    SetCharacterItemAllExact {
        item_id: String,
        exact: bool,
    },
    /// Toggles per-item Trade query options (`Non-corrupted` / `Exact Base`).
    ToggleCharacterItemOption {
        item_id: String,
        include_non_corrupted: Option<bool>,
        match_base_type: Option<bool>,
    },
    /// Records or updates user purchase cost (`"divine"`, `"chaos"`, `"self_found"`, or `"dismissed"`)
    /// for a character gear item in SQLite and dismisses any pending upgrade prompt for that item ID.
    RecordCharacterGearCost {
        item_id: String,
        amount: Option<f64>,
        currency: String,
    },
    /// Background refresh of `poe.ninja` Unique `(min, max)` roll bounds (zero GGG quota).
    UniqueRollsLoaded(Arc<UniqueRollIndex>),
    /// Runs an on-demand Trade API query for one item (Unique, Rare, Cluster Jewel, or Flask)
    /// using its exact checked modifiers.
    EstimateSingleCharacterItem {
        item_id: String,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API roll-matched estimates for equipped gear.
    EstimateCharacterUniques {
        weapon_set_two: bool,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API estimates for equipped Skill Gems.
    EstimateCharacterGems {
        weapon_set_two: bool,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API estimates for equipped Viscera.
    EstimateCharacterViscera,
    /// Adds or replaces one equipped Viscera slot manually (via dropdown search or Ctrl+C paste).
    AddManualViscera(Box<crate::poe_api::CharacterItem>),
    /// Removes a manually tracked Viscera slot for the active character.
    RemoveManualViscera {
        slot_id: String,
    },
    /// Imports equipped Wickerman Viscera slots from a `pobb.in` link or raw PoB share code.
    ImportVisceraFromPob(String),
    /// Internal async completion for `ImportVisceraFromPob`.
    PobVisceraImportFinished {
        character_name: String,
        league: String,
        result: Result<Vec<crate::poe_api::CharacterItem>, String>,
    },
    CancelEstimateCharacterUniques,
    CharacterUniqueEstimateUpdated {
        character_name: String,
        item_id: String,
        progress: Option<(usize, usize)>,
        outcome: Result<TradeEstimateOutcome, String>,
    },
    CharacterUniqueEstimateFinished {
        character_name: String,
        item_ids: Vec<String>,
        cancelled: bool,
        kind: BatchEstimateKind,
    },
    FetchStashTabList,
    RefreshTrackedStash,
    TakeAutoSnapshot,
    DeleteSnapshot(i64),
    CompactDatabase,
    /// On-demand / settled-viewport decompression request gated by monotonic `req_seq` ("latest wins").
    RequestArchivedSnapshotDetails {
        req_seq: u64,
        requests: Vec<(i64, u8)>,
    },
    ArchivedSnapshotDetailsLoaded {
        req_seq: u64,
        epoch: u64,
        loaded: Vec<(i64, ArchivedSnapshotPayload)>,
    },
    ResetSession,
    SaveSettings {
        config: AppConfig,
        new_poesessid: Option<String>,
    },
    SelectCharacter(String),
    /// Updates the exact set of checked stash tabs queried from GGG & included in valuation.
    UpdateTrackedTabs(Vec<String>),
    UpdateCurrencyRatePairs(Vec<CurrencyRatePair>),
    AddTrackedGoal {
        name: String,
        variant: String,
        raw_category: String,
    },
    RemoveTrackedGoal(i64),
    SetActiveGoal(i64),
    SetGoalQuantity {
        id: i64,
        qty: u32,
    },
    ToggleGoalNotify(i64),
    TestGoalNotification(i64),
    RefreshGoalDetails(i64),
    GoalDetailsLoaded {
        id: i64,
        payload: GoalDetailsPayload,
    },
    LaunchWebLogin,
    WebLoginCompleted(Result<Option<WebLoginResult>, String>),
    /// Confirms (`confirm_organic = true`) or rejects/clamps (`confirm_organic = false`) a quarantined price spike.
    ResolvePriceSpike {
        item_key: String,
        confirm_organic: bool,
    },
    /// Retroactively scrubs a recorded price spike excursion starting at `(snapshot_id, item_name)`
    /// across SQLite snapshots, rolling baselines, and live spike guards.
    RevertSnapshotPriceSpike {
        snapshot_id: i64,
        item_name: String,
    },
    /// Revokes local POESESSID, clears SQLite tables & saved config, and resets back to default state.
    DisconnectAccount,
    /// Launches official GGG OAuth 2.1 PKCE browser sign-in flow for PoE 2 (and shared GGG profile).
    LaunchOAuthLogin,
    /// Cancels an in-flight GGG OAuth 2.1 loopback sign-in listener.
    CancelOAuthLogin,
    /// Internal async completion of `LaunchOAuthLogin`.
    OAuthLoginCompleted(Result<Box<OAuthTokenBundle>, String>),
    /// Fetches live public PoE 2 leagues from GGG Trade 2 and `poe.ninja/poe2`.
    FetchPoe2Leagues,
    /// Internal async completion of `FetchPoe2Leagues`.
    Poe2PublicLeaguesLoaded(Result<Poe2LeagueCatalog, String>),
    /// Fetches GGG OAuth `/profile`, `/account/leagues/poe2`, and `/character/poe2`.
    FetchPoe2Characters,
    /// Internal async completion of `FetchPoe2Characters`.
    Poe2AccountDataLoaded {
        profile: Result<GggAccountProfile, String>,
        leagues: Result<Vec<String>, String>,
        characters: Result<Vec<CharacterSummary>, String>,
    },
    /// Selects the active Path of Exile 2 league and auto-selects the highest-level character in it.
    SelectPoe2League(String),
    /// Selects the active Path of Exile 2 character.
    SelectPoe2Character(String),
    /// Saves PoE 2 Settings fields (shared GGG account tag, PoE 2 league/character/log path).
    SavePoe2Settings {
        account_name: String,
        poe2_league: String,
        poe2_character_name: String,
        poe2_client_log_path: String,
    },
    /// Fetches live `poe.ninja/poe2` prices across all 14 exchange categories + Trade 2 official icons.
    RefreshPoe2Prices {
        force: bool,
    },
    /// Internal async completion of `RefreshPoe2Prices`.
    Poe2PricesLoaded {
        requested_league: String,
        result: Result<Box<Poe2PriceTable>, String>,
    },
    /// Persists customizable PoE 2 Overview currency conversion pairs (1 to 3 pairs).
    UpdatePoe2CurrencyRatePairs(Vec<CurrencyRatePair>),
    AddPoe2TrackedGoal {
        name: String,
        raw_category: String,
    },
    RemovePoe2TrackedGoal(i64),
    SetPoe2ActiveGoal(i64),
    SetPoe2GoalQuantity {
        id: i64,
        qty: u32,
    },
    SetPoe2GoalVariant {
        id: i64,
        variant: String,
    },
    TogglePoe2GoalNotify(i64),
    TestPoe2GoalNotification(i64),
    RefreshPoe2GoalDetails(i64),
    Poe2GoalDetailsLoaded {
        id: i64,
        db_league_key: String,
        payload: GoalDetailsPayload,
    },
    /// Saves local `screenshot-consent.json` after verifying the exact user-typed agreement line.
    AcceptScreenshotConsent(String),
    /// Deletes `screenshot-consent.json` and disables offline screenshot import immediately.
    RevokeScreenshotConsent,
    /// Creates a new user-managed virtual PoE 2 stash tab in SQLite.
    CreatePoe2Tab {
        name: String,
        tab_kind: String,
    },
    /// Updates a virtual PoE 2 stash tab's name and specialty layout kind.
    UpdatePoe2TabMeta {
        tab_id: String,
        name: String,
        tab_kind: String,
    },
    /// Toggles whether a virtual PoE 2 stash tab contributes to live Net Worth & Snapshots.
    TogglePoe2TabIncluded {
        tab_id: String,
        included: bool,
    },
    /// Deletes a virtual PoE 2 stash tab and all its items.
    DeletePoe2Tab(String),
    /// Parses a user-supplied screenshot (file picker, drag-and-drop, or explicit clipboard paste) offline.
    ParsePoe2ScreenshotBytes {
        tab_id: String,
        tab_kind: String,
        source_label: String,
        bytes: Vec<u8>,
    },
    /// Internal async completion of offline screenshot parsing.
    Poe2ScreenshotParsed(Result<Box<ScreenshotParseResult>, String>),
    /// Dismisses the pending screenshot review preview without modifying any tab.
    DismissPoe2ScreenshotPreview,
    /// Applies user-verified items from a screenshot review to a virtual PoE 2 stash tab.
    ApplyPoe2ParsedTab {
        tab_id: String,
        items: Vec<Poe2VirtualItem>,
        take_snapshot: bool,
    },
    /// Manually adds or increments an item stack inside a virtual PoE 2 stash tab.
    AddPoe2ManualItem {
        tab_id: String,
        name: String,
        quantity: u32,
    },
    /// Removes one item row from a virtual PoE 2 stash tab.
    DeletePoe2Item(i64),
    /// Records a PoE 2 economy snapshot from all currently included virtual stash tabs.
    TakePoe2Snapshot,
    /// Deletes one recorded PoE 2 economy snapshot.
    DeletePoe2Snapshot(i64),
}

#[derive(Clone)]
pub struct TrackerHandle {
    pub state: Arc<Mutex<TrackerState>>,
    pub cmd_tx: mpsc::UnboundedSender<TrackerCommand>,
    pub limiter: GggRateLimiter,
    pub trade_search_limiter: GggRateLimiter,
    pub trade_fetch_limiter: GggRateLimiter,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    sync_cancel: Arc<AtomicBool>,
    sync_running: Arc<AtomicBool>,
    unique_est_cancel: Arc<AtomicBool>,
    oauth_cancel: Arc<AtomicBool>,
    account_epoch: Arc<AtomicU64>,
    archive_req_seq: Arc<AtomicU64>,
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

    #[cfg(test)]
    pub fn dummy_for_test() -> Self {
        let (cmd_tx, _rx) = mpsc::unbounded_channel();
        let limiter = GggRateLimiter::new();
        let trade_search_limiter = GggRateLimiter::new_trade_search();
        let trade_fetch_limiter = GggRateLimiter::new_trade_fetch();
        let now = Utc::now();
        let test_cfg = AppConfig {
            tracked_tab_ids: vec!["t1".to_string(), "t2".to_string()],
            ..AppConfig::default()
        };
        let mut test_tab_counts = HashMap::new();
        test_tab_counts.insert("t1".to_string(), 1);
        test_tab_counts.insert("t2".to_string(), 1);
        let test_gear = dummy_character_gear_for_test(now);
        let test_prices = {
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
                "aegis aurora".to_string(),
                vec![PriceEntry {
                    name: "Aegis Aurora".to_string(),
                    category: "UniqueArmour".to_string(),
                    variant: String::new(),
                    chaos: 1900.0,
                    change_7d_pct: Some(1.2),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "crown of the inward eye".to_string(),
                vec![PriceEntry {
                    name: "Crown of the Inward Eye".to_string(),
                    category: "UniqueArmour".to_string(),
                    variant: String::new(),
                    chaos: 380.0,
                    change_7d_pct: Some(-2.0),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "watcher's eye".to_string(),
                vec![PriceEntry {
                    name: "Watcher's Eye".to_string(),
                    category: "UniqueJewel".to_string(),
                    variant: String::new(),
                    chaos: 950.0,
                    change_7d_pct: Some(0.0),
                    sparkline: vec![0.0; 7],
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
            by_name.insert(
                "penance brand of dissipation".to_string(),
                vec![PriceEntry {
                    name: "Penance Brand of Dissipation".to_string(),
                    category: "SkillGem".to_string(),
                    variant: "21/20".to_string(),
                    chaos: 1710.0,
                    change_7d_pct: Some(3.2),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "determination".to_string(),
                vec![PriceEntry {
                    name: "Determination".to_string(),
                    category: "SkillGem".to_string(),
                    variant: "20".to_string(),
                    chaos: 25.0,
                    change_7d_pct: Some(0.0),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "awakened lightning penetration support".to_string(),
                vec![PriceEntry {
                    name: "Awakened Lightning Penetration Support".to_string(),
                    category: "SkillGem".to_string(),
                    variant: "5/20".to_string(),
                    chaos: 1140.0,
                    change_7d_pct: Some(1.5),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "enlighten support".to_string(),
                vec![PriceEntry {
                    name: "Enlighten Support".to_string(),
                    category: "SkillGem".to_string(),
                    variant: "4".to_string(),
                    chaos: 2850.0,
                    change_7d_pct: Some(2.1),
                    sparkline: vec![0.0; 7],
                }],
            );
            by_name.insert(
                "empower support".to_string(),
                vec![PriceEntry {
                    name: "Empower Support".to_string(),
                    category: "SkillGem".to_string(),
                    variant: "4".to_string(),
                    chaos: 1520.0,
                    change_7d_pct: Some(0.8),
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
        };
        let test_rolls = UniqueRollIndex::default();
        let test_unique_est =
            build_initial_character_estimates(&test_gear, &test_prices, false, &test_rolls);
        let test_gem_est = build_initial_character_gem_estimates(&test_gear, &test_prices, false);
        let test_viscera_est = build_initial_character_viscera_estimates(&test_gear, &test_prices);
        let test_gear_chaos: f64 = test_unique_est
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let test_gear_priced = test_unique_est
            .iter()
            .filter(|e| e.effective_chaos().is_some())
            .count();
        let test_gear_total = test_unique_est.len();
        let test_gems_chaos: f64 = test_gem_est
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let test_gems_priced = test_gem_est
            .iter()
            .filter(|e| e.effective_chaos().is_some())
            .count();
        let test_gems_total = test_gem_est.len();
        let test_viscera_chaos: f64 = test_viscera_est
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let test_viscera_priced = test_viscera_est
            .iter()
            .filter(|e| e.effective_chaos().is_some())
            .count();
        let test_viscera_total = test_viscera_est.len();
        let test_build_chaos = test_gear_chaos + test_gems_chaos + test_viscera_chaos;
        let test_build_priced = test_gear_priced + test_gems_priced + test_viscera_priced;
        let test_build_total = test_gear_total + test_gems_total + test_viscera_total;
        let test_gear_events = vec![
            CharacterGearEvent {
                id: 1,
                league: "Covens".to_string(),
                character_name: "StormBrandExile".to_string(),
                timestamp: now - chrono::Duration::minutes(12),
                event_kind: "upgraded".to_string(),
                item_kind: "gear".to_string(),
                slot_id: "Belt".to_string(),
                slot_label: "Belt".to_string(),
                new_item_id: "belt1".to_string(),
                new_name: "Mageblood".to_string(),
                new_base_type: "Heavy Belt".to_string(),
                new_frame_type: 3,
                new_icon: String::new(),
                old_item_id: "belt0".to_string(),
                old_name: "Headhunter".to_string(),
                old_est_chaos: 19000.0,
                new_est_chaos: 55100.0,
                paid_chaos: Some(53200.0),
                paid_currency: Some("divine".to_string()),
                divine_chaos: 190.0,
                snapshot_id: Some(2),
            },
            CharacterGearEvent {
                id: 2,
                league: "Covens".to_string(),
                character_name: "StormBrandExile".to_string(),
                timestamp: now - chrono::Duration::minutes(11),
                event_kind: "upgraded".to_string(),
                item_kind: "gem".to_string(),
                slot_id: "BodyArmour".to_string(),
                slot_label: "Body Armour".to_string(),
                new_item_id: "bg1".to_string(),
                new_name: "Penance Brand of Dissipation".to_string(),
                new_base_type: "Penance Brand of Dissipation".to_string(),
                new_frame_type: 4,
                new_icon: String::new(),
                old_item_id: "bg1-old".to_string(),
                old_name: "Penance Brand of Dissipation".to_string(),
                old_est_chaos: 190.0,
                new_est_chaos: 1710.0,
                paid_chaos: Some(1520.0),
                paid_currency: Some("divine".to_string()),
                divine_chaos: 190.0,
                snapshot_id: Some(2),
            },
        ];
        let state = TrackerState {
            config: test_cfg,
            poesessid_configured: false,
            league_catalog: LeagueCatalog::default(),
            available_leagues: vec!["Covens".to_string(), "Standard".to_string()],
            characters: Arc::new(vec![
                CharacterSummary {
                    name: "StormBrandExile".to_string(),
                    league: "Covens".to_string(),
                    class: "Elementalist".to_string(),
                    level: 97,
                },
                CharacterSummary {
                    name: "MappingExile".to_string(),
                    league: "Covens".to_string(),
                    class: "Juggernaut".to_string(),
                    level: 100,
                },
            ]),
            character_gear: Some(Arc::new(test_gear)),
            character_gear_loading: false,
            character_gear_error: None,
            character_unique_estimates: Arc::new(test_unique_est),
            character_gem_estimates: Arc::new(test_gem_est),
            character_viscera_estimates: Arc::new(test_viscera_est),
            pending_gear_upgrades: Arc::new(Vec::new()),
            gear_upgrade_history: Arc::new(test_gear_events.clone()),
            queued_gear_snapshot_events: 0,
            char_snapshot_queued: false,
            build_approx_chaos: test_build_chaos,
            build_approx_priced: test_build_priced,
            build_approx_total: test_build_total,
            build_gear_chaos: test_gear_chaos,
            build_gear_priced: test_gear_priced,
            build_gear_total: test_gear_total,
            build_gems_chaos: test_gems_chaos,
            build_gems_priced: test_gems_priced,
            build_gems_total: test_gems_total,
            build_viscera_chaos: test_viscera_chaos,
            build_viscera_priced: test_viscera_priced,
            build_viscera_total: test_viscera_total,
            character_unique_estimating: false,
            character_unique_progress: None,
            character_unique_error: None,
            viscera_import_busy: false,
            viscera_import_notice: None,
            stash_tabs: Arc::new(vec![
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
            ]),
            tab_item_counts: Arc::new(test_tab_counts),
            prices: Arc::new(test_prices),
            price_spike_guards: Arc::new(HashMap::new()),
            pending_price_spikes: Arc::new(Vec::new()),
            active_spike_badges: Arc::new(HashMap::new()),
            items: Arc::new(vec![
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
                    ilvl: 84,
                    corrupted: false,
                    identified: true,
                    gem_level: None,
                    gem_quality: None,
                    map_tier: None,
                    map_hint: None,
                    variant_label: String::new(),
                    icon: String::new(),
                    tooltip: ItemTooltipData::default(),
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
                    ilvl: 0,
                    corrupted: false,
                    identified: true,
                    gem_level: None,
                    gem_quality: None,
                    map_tier: None,
                    map_hint: None,
                    variant_label: String::new(),
                    icon: String::new(),
                    tooltip: ItemTooltipData::default(),
                },
            ]),
            category_totals: Arc::new(vec![
                ("Currency".to_string(), 17900.0),
                ("Delve".to_string(), 8230.0),
                ("Skill Gem".to_string(), 2038.0),
                ("Fragment".to_string(), 1700.0),
                ("Blight Oil".to_string(), 1605.0),
                ("Thread".to_string(), 830.0),
                ("Div Card".to_string(), 695.0),
            ]),
            stash_chaos: 24320.0,
            backpack_chaos: 380.0,
            total_chaos: 24320.0,
            character_item_count: 14,
            net_worth_history: Arc::new(vec![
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
            ]),
            snapshots: Arc::new(vec![
                EconomySnapshot {
                    id: 1,
                    timestamp: now - chrono::Duration::minutes(20),
                    duration_secs: 0,
                    total_chaos: 20000.0,
                    delta_chaos: 0.0,
                    divine_chaos: 190.0,
                    stash_chaos: 20000.0,
                    backpack_chaos: 0.0,
                    item_count: 2,
                    trigger_kind: "manual".to_string(),
                    archive_tier: 0,
                    flow_count: 0,
                    price_count: 0,
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
                    build_character: "StormBrandExile".to_string(),
                    build_chaos: 28000.0,
                    build_delta_chaos: 0.0,
                    gear_chaos: 22280.0,
                    gems_chaos: 5720.0,
                    gear_events: Vec::new(),
                },
                EconomySnapshot {
                    id: 2,
                    timestamp: now - chrono::Duration::minutes(10),
                    duration_secs: 600,
                    total_chaos: 24320.0,
                    delta_chaos: 4320.0,
                    divine_chaos: 190.0,
                    stash_chaos: 24320.0,
                    backpack_chaos: 380.0,
                    item_count: 3,
                    trigger_kind: "auto".to_string(),
                    archive_tier: 0,
                    flow_count: 2,
                    price_count: 1,
                    deltas: vec![
                        SnapshotItemDelta {
                            name: "Uzaza's Valley".to_string(),
                            category: "Unique".to_string(),
                            quantity: 1,
                            unit_chaos: 4324.0,
                            total_chaos: 4324.0,
                            icon: String::new(),
                        },
                        SnapshotItemDelta {
                            name: "Vaal Orb".to_string(),
                            category: "Currency".to_string(),
                            quantity: -2,
                            unit_chaos: 2.0,
                            total_chaos: -4.0,
                            icon: String::new(),
                        },
                    ],
                    price_deltas: vec![SnapshotPriceDelta {
                        name: "Divine Orb".to_string(),
                        category: "Currency".to_string(),
                        quantity: 45,
                        prev_unit_chaos: 190.9,
                        curr_unit_chaos: 190.5,
                        total_chaos: -18.0,
                        icon: String::new(),
                    }],
                    build_character: "StormBrandExile".to_string(),
                    build_chaos: test_build_chaos,
                    build_delta_chaos: test_build_chaos - 28000.0,
                    gear_chaos: test_gear_chaos,
                    gems_chaos: test_gems_chaos,
                    gear_events: test_gear_events,
                },
            ]),
            archived_detail_cache: Arc::new(SnapshotArchiveLru::default()),
            filtered_spikes_by_snapshot: Arc::new(HashMap::new()),
            goals: Arc::new(vec![TrackedGoal {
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
                enchant_mods: Vec::new(),
                implicit_mods: vec!["+(25-35) to Strength".to_string()],
                explicit_mods: vec![
                    "+(30-50) to Dexterity".to_string(),
                    "+(15-25)% to Fire Resistance".to_string(),
                    "+(15-25)% to Cold Resistance".to_string(),
                    "Magic Utility Flasks cannot be Used".to_string(),
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"
                        .to_string(),
                ],
                mutated_mods: Vec::new(),
                sec_descr: String::new(),
                corrupted: false,
                flavour_text: "Rivers of power course through your veins.".to_string(),
                description: String::new(),
                tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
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
            }]),
            session_started_at: now - chrono::Duration::minutes(30),
            session_baseline_chaos: 20000.0,
            session_profit_chaos: 4320.0,
            session_elapsed_secs: 1200,
            hourly_rate_chaos: 4320.0,
            current_zone: "Azurite Mine Encampment".to_string(),
            in_safe_zone: true,
            next_auto_snapshot_at: Some(now + chrono::Duration::minutes(10)),
            next_price_refresh_at: Some(now + chrono::Duration::minutes(5)),
            last_stash_sync: Some(now),
            busy_message: Some("Scanning tab 14/36: \"Maps\" (pacing 18s for GGG 60s window)".to_string()),
            sync_progress: Some(SyncProgress {
                completed: 14,
                total: 36,
            }),
            status_banner: "Configure Account Name & POESESSID in Settings to begin syncing stash and economy snapshots.".to_string(),
            last_error: None,
            quota: limiter.snapshot(),
            trade_quota: trade_search_limiter.snapshot(),
            trade_busy_message: None,
            db_path: "~/.config/poe-wealth/poe-wealth.db".to_string(),
            db_stats: DbMaintenanceStats {
                db_size_bytes: 420_000,
                hot_size_bytes: 420_000,
                archive_size_bytes: 0,
                total_snapshots: 2,
                archived_snapshots: 0,
                total_delta_rows: 2,
                promoted_snapshots: 0,
            },
            onboarding_jump_to_stash_seq: 0,
            account_reset_seq: 0,
            oauth_connected: false,
            oauth_in_flight: false,
            oauth_account_name: String::new(),
            oauth_error: None,
            poe2_league_catalog: Poe2LeagueCatalog {
                current_challenge: None,
                all_leagues: vec!["Standard".to_string(), "Hardcore".to_string()],
            },
            poe2_account_leagues: Vec::new(),
            poe2_available_leagues: vec!["Standard".to_string(), "Hardcore".to_string()],
            poe2_characters: Arc::new(Vec::new()),
            poe2_characters_loading: false,
            poe2_prices: Arc::new({
                let mut t = Poe2PriceTable {
                    league: "Standard".to_string(),
                    divine_exalted: 1208.0,
                    divine_chaos: 6.15,
                    ..Poe2PriceTable::default()
                };
                t.icons_by_name.insert(
                    "divine orb".to_string(),
                    "https://web.poecdn.com/gen/image/poe2/Divine.png".to_string(),
                );
                t.icons_by_name.insert(
                    "exalted orb".to_string(),
                    "https://web.poecdn.com/gen/image/poe2/Exalted.png".to_string(),
                );
                t.icons_by_name.insert(
                    "chaos orb".to_string(),
                    "https://web.poecdn.com/gen/image/poe2/Chaos.png".to_string(),
                );
                t.icons_by_name.insert(
                    "mirror of kalandra".to_string(),
                    "https://web.poecdn.com/gen/image/poe2/Mirror.png".to_string(),
                );
                t.by_name.insert(
                    "mirror of kalandra".to_string(),
                    crate::poe2_pricing::Poe2PriceEntry {
                        name: "Mirror of Kalandra".to_string(),
                        id: "mirror".to_string(),
                        details_id: "mirror-of-kalandra".to_string(),
                        api_type: "Currency".to_string(),
                        category: "Currency".to_string(),
                        divine_value: 650.0,
                        exalted_value: 650.0 * 1208.0,
                        volume_divine: 1950.0,
                        change_7d_pct: Some(3.2),
                        sparkline: vec![0.0, 1.4, 3.2],
                        icon: "https://web.poecdn.com/gen/image/poe2/Mirror.png".to_string(),
                        base_type: String::new(),
                        scout_item_id: None,
                        listing_count: 0,
                    },
                );
                t.scout_league = "Forbidden Rites".to_string();
                t.scout_divine_exalted = 292.7;
                t.by_name.insert(
                    "mageblood".to_string(),
                    crate::poe2_pricing::Poe2PriceEntry {
                        name: "Mageblood".to_string(),
                        id: "14035".to_string(),
                        details_id: String::new(),
                        api_type: "poe2scout:accessory".to_string(),
                        category: "UniqueAccessory".to_string(),
                        divine_value: 280.0,
                        exalted_value: 280.0 * 1208.0,
                        volume_divine: 0.0,
                        change_7d_pct: Some(4.5),
                        sparkline: vec![0.0, 2.1, 4.5],
                        icon: "https://web.poecdn.com/gen/image/poe2/Mageblood.png".to_string(),
                        base_type: "Utility Belt".to_string(),
                        scout_item_id: Some(14035),
                        listing_count: 4537,
                    },
                );
                t.by_name.insert(
                    "headhunter".to_string(),
                    crate::poe2_pricing::Poe2PriceEntry {
                        name: "Headhunter".to_string(),
                        id: "22".to_string(),
                        details_id: String::new(),
                        api_type: "poe2scout:accessory".to_string(),
                        category: "UniqueAccessory".to_string(),
                        divine_value: 48.8,
                        exalted_value: 48.8 * 1208.0,
                        volume_divine: 0.0,
                        change_7d_pct: Some(-1.5),
                        sparkline: vec![0.0, -0.8, -1.5],
                        icon: "https://web.poecdn.com/gen/image/poe2/Headhunter.png".to_string(),
                        base_type: "Heavy Belt".to_string(),
                        scout_item_id: Some(22),
                        listing_count: 1124,
                    },
                );
                t.finalize();
                t
            }),
            poe2_prices_loading: false,
            poe2_goals: Arc::new(Vec::new()),
            poe2_current_zone: "Clearfell Encampment".to_string(),
            poe2_in_safe_zone: true,
            poe2_status_banner: "PoE 2 ready. Open Settings to link your Path of Exile account."
                .to_string(),
            screenshot_consent: None,
            poe2_tabs: Arc::new(Vec::new()),
            poe2_raw_items: Arc::new(Vec::new()),
            poe2_priced_items: Arc::new(Vec::new()),
            poe2_total_exalted: 0.0,
            poe2_category_totals: Arc::new(Vec::new()),
            poe2_snapshots: Arc::new(Vec::new()),
            poe2_net_worth_history: Arc::new(Vec::new()),
            poe2_parsing_screenshot: false,
            poe2_pending_parse: None,
            poe2_parse_seq: 0,
            poe2_parse_error: None,
            poe2_tab_item_counts: Arc::new(HashMap::new()),
            items_gen: 1,
            prices_gen: 1,
            poe2_prices_gen: 1,
            poe2_items_gen: 1,
            snapshots_gen: 1,
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            cmd_tx,
            limiter,
            trade_search_limiter,
            trade_fetch_limiter,
            repaint_ctx: Arc::new(Mutex::new(None)),
            sync_cancel: Arc::new(AtomicBool::new(false)),
            sync_running: Arc::new(AtomicBool::new(false)),
            unique_est_cancel: Arc::new(AtomicBool::new(false)),
            oauth_cancel: Arc::new(AtomicBool::new(false)),
            account_epoch: Arc::new(AtomicU64::new(0)),
            archive_req_seq: Arc::new(AtomicU64::new(0)),
        }
    }
}

#[cfg(test)]
fn dummy_character_gear_for_test(now: DateTime<Utc>) -> CharacterGearSnapshot {
    use crate::poe_api::{CharacterItem, ItemSocket};

    let make_sock = |group: u8, colour: &str| ItemSocket {
        group,
        colour: colour.to_string(),
        attr: match colour {
            "R" => "S",
            "G" => "D",
            "B" => "I",
            "A" => "A",
            _ => "G",
        }
        .to_string(),
    };
    let make_gem =
        |id: &str, name: &str, socket_idx: u8, lv: u8, qual: u8, support: bool| CharacterItem {
            id: id.to_string(),
            name: name.to_string(),
            type_line: name.to_string(),
            base_type: name.to_string(),
            frame_type: 4,
            ilvl: 0,
            w: 1,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: String::new(),
            corrupted: lv >= 21,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: Some(socket_idx),
            gem_colour: "I".to_string(),
            is_support: support,
            is_abyss_jewel: false,
            gem_level: Some(lv),
            gem_quality: Some(qual),
            icon: String::new(),
            tooltip: ItemTooltipData {
                properties: if support {
                    vec![
                        "Critical, Support".to_string(),
                        format!("Level: {lv}"),
                        format!("Quality: +{qual}%"),
                    ]
                } else {
                    vec![
                        "Spell, Brand, Lightning".to_string(),
                        if lv >= 21 {
                            format!("Level: {lv} (Max)")
                        } else {
                            format!("Level: {lv}")
                        },
                        format!("Quality: +{qual}%"),
                    ]
                },
                requirements: vec!["Requires Level 70, 155 Int".to_string()],
                sec_descr_text: "Creates a magical brand which attaches to nearby enemies."
                    .to_string(),
                explicit_mods: vec![
                    "Deals 612 to 918 Lightning Damage".to_string(),
                    "Activates every 0.50 seconds while Attached".to_string(),
                ],
                descr_text: "Place into an item socket of the right colour to gain this skill."
                    .to_string(),
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        };

    let equipped = vec![
        CharacterItem {
            id: "w1".to_string(),
            name: "Gale Song".to_string(),
            type_line: "Profane Wand".to_string(),
            base_type: "Profane Wand".to_string(),
            frame_type: 2,
            ilvl: 85,
            w: 1,
            h: 3,
            x: 0,
            y: 0,
            inventory_id: "Weapon".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: true,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: vec![make_sock(0, "B"), make_sock(0, "B"), make_sock(0, "R")],
            links: 3,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                properties: vec!["Wand".to_string(), "Item Level: 85".to_string()],
                requirements: vec!["Requires Level 70, 237 Int".to_string()],
                implicit_mods: vec!["14% increased Cast Speed".to_string()],
                fractured_mods: vec!["+1 to Level of all Spell Skill Gems".to_string()],
                explicit_mods: vec![
                    "+1 to Level of all Lightning Spell Skill Gems".to_string(),
                    "98% increased Spell Damage".to_string(),
                ],
                crafted_mods: vec!["Trigger a Socketed Spell when you Use a Skill".to_string()],
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("wg1", "Arcane Surge Support", 0, 20, 20, true),
                make_gem("wg2", "Flame Dash", 1, 20, 20, false),
            ],
        },
        CharacterItem {
            id: "o1".to_string(),
            name: "Aegis Aurora".to_string(),
            type_line: "Champion Kite Shield".to_string(),
            base_type: "Champion Kite Shield".to_string(),
            frame_type: 3,
            ilvl: 84,
            w: 2,
            h: 3,
            x: 0,
            y: 0,
            inventory_id: "Offhand".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: vec![make_sock(0, "B"), make_sock(0, "R"), make_sock(0, "G")],
            links: 3,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                properties: vec![
                    "Chance to Block: 30%".to_string(),
                    "Armour: 1420".to_string(),
                    "Energy Shield: 312".to_string(),
                ],
                explicit_mods: vec![
                    "+5% to maximum Cold Resistance".to_string(),
                    "Replenishes Energy Shield by 2% of Armour when you Block".to_string(),
                ],
                flavour_text: vec!["In the heart of the glacier, the shield holds.".to_string()],
                ..ItemTooltipData::default()
            },
            socketed_items: vec![make_gem("og1", "Tempest Shield", 0, 20, 20, false)],
        },
        CharacterItem {
            id: "w2".to_string(),
            name: "Obliteration".to_string(),
            type_line: "Imbued Wand".to_string(),
            base_type: "Imbued Wand".to_string(),
            frame_type: 3,
            ilvl: 82,
            w: 1,
            h: 3,
            x: 0,
            y: 0,
            inventory_id: "Weapon2".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: vec![make_sock(0, "B"), make_sock(0, "B"), make_sock(0, "B")],
            links: 3,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                explicit_mods: vec!["Enemies you Kill have a 20% chance to Explode".to_string()],
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        },
        CharacterItem {
            id: "h1".to_string(),
            name: "Crown of the Inward Eye".to_string(),
            type_line: "Prophet Crown".to_string(),
            base_type: "Prophet Crown".to_string(),
            frame_type: 3,
            ilvl: 85,
            w: 2,
            h: 2,
            x: 0,
            y: 0,
            inventory_id: "Helm".to_string(),
            corrupted: true,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: vec![
                make_sock(0, "R"),
                make_sock(0, "B"),
                make_sock(0, "B"),
                make_sock(0, "G"),
            ],
            links: 4,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                implicit_mods: vec![
                    "90% Cost & Reservation Multiplier of Socketed Gems".to_string()
                ],
                explicit_mods: vec![
                    "21% increased maximum Life, Mana and Global Energy Shield".to_string(),
                    "Transfiguration of Soul".to_string(),
                ],
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("hg1", "Determination", 0, 20, 0, false),
                make_gem("hg2", "Enlighten Support", 1, 4, 0, true),
            ],
        },
        CharacterItem {
            id: "b1".to_string(),
            name: "Bramble Shroud".to_string(),
            type_line: "Vaal Regalia".to_string(),
            base_type: "Vaal Regalia".to_string(),
            frame_type: 2,
            ilvl: 86,
            w: 2,
            h: 3,
            x: 0,
            y: 0,
            inventory_id: "BodyArmour".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: true,
            synthesised: false,
            is_relic: false,
            searing: true,
            tangled: true,
            influences: Vec::new(),
            sockets: vec![
                make_sock(0, "B"),
                make_sock(0, "B"),
                make_sock(0, "B"),
                make_sock(0, "G"),
                make_sock(0, "R"),
                make_sock(0, "W"),
            ],
            links: 6,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                properties: vec![
                    "Quality: +20%".to_string(),
                    "Energy Shield: 712".to_string(),
                    "Item Level: 86".to_string(),
                ],
                requirements: vec!["Requires Level 68, 194 Int".to_string()],
                implicit_mods: vec![
                    "14% increased effect of Non-Curse Auras from your Skills".to_string(),
                    "+2% to all maximum Elemental Resistances".to_string(),
                ],
                fractured_mods: vec!["+122 to maximum Energy Shield".to_string()],
                explicit_mods: vec![
                    "108% increased Energy Shield".to_string(),
                    "+46% to Lightning Resistance".to_string(),
                    "14% chance to Suppress Spell Damage".to_string(),
                ],
                crafted_mods: vec![
                    "10% of Physical Damage from Hits taken as Fire Damage".to_string()
                ],
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("bg1", "Penance Brand of Dissipation", 0, 21, 20, false),
                make_gem(
                    "bg2",
                    "Awakened Lightning Penetration Support",
                    1,
                    5,
                    20,
                    true,
                ),
                make_gem("bg3", "Swiftbrand Support", 2, 20, 20, true),
                make_gem("bg4", "Empower Support", 3, 4, 0, true),
                make_gem("bg5", "Inspiration Support", 4, 20, 20, true),
                make_gem("bg6", "Increased Critical Damage Support", 5, 20, 20, true),
            ],
        },
        CharacterItem {
            id: "belt1".to_string(),
            name: "Mageblood".to_string(),
            type_line: "Heavy Belt".to_string(),
            base_type: "Heavy Belt".to_string(),
            frame_type: 3,
            ilvl: 84,
            w: 2,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: "Belt".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                implicit_mods: vec!["+35 to Strength".to_string()],
                explicit_mods: vec![
                    "+42 to Dexterity".to_string(),
                    "+24% to Fire Resistance".to_string(),
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"
                        .to_string(),
                ],
                flavour_text: vec!["Rivers of power course through every vein.".to_string()],
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        },
        CharacterItem {
            id: "f0".to_string(),
            name: "Alchemist's Quicksilver Flask of the Cheetah".to_string(),
            type_line: "Alchemist's Quicksilver Flask of the Cheetah".to_string(),
            base_type: "Quicksilver Flask".to_string(),
            frame_type: 1,
            ilvl: 85,
            w: 1,
            h: 2,
            x: 0,
            y: 0,
            inventory_id: "Flask".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                enchant_mods: vec!["70% increased effect".to_string()],
                implicit_mods: vec!["40% increased Movement Speed".to_string()],
                explicit_mods: vec![
                    "25% increased effect".to_string(),
                    "14% increased Movement Speed during Effect".to_string(),
                ],
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        },
    ];

    let passive_jewels = vec![
        CharacterItem {
            id: "pj1".to_string(),
            name: "Watcher's Eye".to_string(),
            type_line: "Prismatic Jewel".to_string(),
            base_type: "Prismatic Jewel".to_string(),
            frame_type: 3,
            ilvl: 86,
            w: 1,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: "PassiveJewels".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                explicit_mods: vec![
                    "5% increased maximum Energy Shield".to_string(),
                    "Gain 12% of Maximum Mana as Extra Maximum Energy Shield while affected by Clarity".to_string(),
                    "+8% Chance to Block Attack Damage while affected by Determination".to_string(),
                ],
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        },
        CharacterItem {
            id: "pj2".to_string(),
            name: "Vortex Heart".to_string(),
            type_line: "Large Cluster Jewel".to_string(),
            base_type: "Large Cluster Jewel".to_string(),
            frame_type: 2,
            ilvl: 84,
            w: 1,
            h: 1,
            x: 1,
            y: 0,
            inventory_id: "PassiveJewels".to_string(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                enchant_mods: vec![
                    "Adds 8 Passive Skills".to_string(),
                    "2 Added Passive Skills are Jewel Sockets".to_string(),
                    "Added Small Passive Skills grant: 12% increased Lightning Damage".to_string(),
                ],
                explicit_mods: vec![
                    "1 Added Passive Skill is Storm Drinker".to_string(),
                    "1 Added Passive Skill is Sadist".to_string(),
                    "1 Added Passive Skill is Prismatic Heart".to_string(),
                ],
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        },
    ];

    CharacterGearSnapshot {
        character_name: "StormBrandExile".to_string(),
        league: "Covens".to_string(),
        class: "Elementalist".to_string(),
        level: 97,
        fetched_at: now,
        equipped,
        passive_jewels,
        viscera: Vec::new(),
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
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
        poe2_parse_error: None,
        poe2_tab_item_counts: Arc::new(HashMap::new()),
        items_gen: 1,
        prices_gen: 1,
        poe2_prices_gen: 1,
        poe2_items_gen: 1,
        snapshots_gen: 1,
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
    let repaint_ctx = Arc::new(Mutex::new(None));
    let sync_cancel = Arc::new(AtomicBool::new(false));
    let sync_running = Arc::new(AtomicBool::new(false));
    let unique_est_cancel = Arc::new(AtomicBool::new(false));
    let oauth_cancel = Arc::new(AtomicBool::new(false));
    let account_epoch = Arc::new(AtomicU64::new(0));

    let handle = TrackerHandle {
        state: Arc::clone(&state),
        cmd_tx: cmd_tx.clone(),
        limiter,
        trade_search_limiter,
        trade_fetch_limiter,
        repaint_ctx: Arc::clone(&repaint_ctx),
        sync_cancel: Arc::clone(&sync_cancel),
        sync_running: Arc::clone(&sync_running),
        unique_est_cancel: Arc::clone(&unique_est_cancel),
        oauth_cancel: Arc::clone(&oauth_cancel),
        account_epoch: Arc::clone(&account_epoch),
        archive_req_seq: Arc::new(AtomicU64::new(0)),
    };

    let worker_handle = handle.clone();
    tokio::spawn(async move {
        run_tracker_loop(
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

    // Startup bootstrap: fetch active leagues & poe.ninja prices (1 lightweight request each),
    // and populate characters/stash tabs once into SQLite if signed in and DB is still empty.
    let _ = cmd_tx.send(TrackerCommand::FetchLeagues);
    let _ = cmd_tx.send(TrackerCommand::FetchPoe2Leagues);
    let _ = cmd_tx.send(TrackerCommand::RefreshPrices { force: false });
    let _ = cmd_tx.send(TrackerCommand::RefreshPoe2Prices { force: false });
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

    Ok(handle)
}

fn rebuild_available_leagues(g: &mut TrackerState) {
    let char_leagues: Vec<String> = g.characters.iter().map(|c| c.league.clone()).collect();
    g.available_leagues =
        build_sorted_league_list(&g.league_catalog, &char_leagues, &g.config.league);
}

fn rebuild_poe2_available_leagues(g: &mut TrackerState) {
    g.poe2_available_leagues = build_poe2_sorted_league_list(
        &g.poe2_league_catalog,
        &g.poe2_characters,
        &g.poe2_account_leagues,
        &g.config.poe2_league,
    );
}

fn reload_poe2_stash_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_tabs = Arc::new(db.load_poe2_tabs(&lg).unwrap_or_default());
    g.poe2_raw_items = Arc::new(db.load_poe2_items(&lg).unwrap_or_default());
    g.poe2_snapshots = Arc::new(db.load_poe2_snapshots(&lg).unwrap_or_default());
    g.recompute_poe2_valuation();
    check_and_fire_poe2_goal_notifications(g, db);
}

fn reload_poe2_items_only_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_tabs = Arc::new(db.load_poe2_tabs(&lg).unwrap_or_default());
    g.poe2_raw_items = Arc::new(db.load_poe2_items(&lg).unwrap_or_default());
    g.recompute_poe2_valuation();
    check_and_fire_poe2_goal_notifications(g, db);
}

fn reload_poe2_snapshots_only_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_snapshots = Arc::new(db.load_poe2_snapshots(&lg).unwrap_or_default());
    g.rebuild_poe2_net_worth_history();
}

fn build_poe2_snapshot_entries(g: &TrackerState) -> Vec<Poe2SnapshotItemEntry> {
    let mut agg: HashMap<String, Poe2SnapshotItemEntry> = HashMap::new();
    for row in g.poe2_priced_items.iter() {
        let key = row.name.trim().to_ascii_lowercase();
        let entry = agg.entry(key).or_insert_with(|| Poe2SnapshotItemEntry {
            name: row.name.clone(),
            category: row.category.clone(),
            quantity: 0,
            unit_exalted: row.unit_exalted,
            icon: row.icon.clone(),
        });
        entry.quantity = entry.quantity.saturating_add(row.quantity);
        if row.unit_exalted > 0.0 {
            entry.unit_exalted = row.unit_exalted;
        }
        if entry.icon.is_empty() && !row.icon.is_empty() {
            entry.icon = row.icon.clone();
        }
    }
    let mut out: Vec<Poe2SnapshotItemEntry> = agg.into_values().collect();
    out.sort_by(|a, b| {
        (b.unit_exalted * b.quantity as f64)
            .total_cmp(&(a.unit_exalted * a.quantity as f64))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

fn pick_default_poe2_character(
    chars: &[CharacterSummary],
    league: &str,
    current: &str,
) -> String {
    let cur = current.trim();
    if !cur.is_empty()
        && chars
            .iter()
            .any(|c| c.league.eq_ignore_ascii_case(league) && c.name.eq_ignore_ascii_case(cur))
    {
        return cur.to_string();
    }
    chars
        .iter()
        .filter(|c| c.league.eq_ignore_ascii_case(league))
        .max_by(|a, b| a.level.cmp(&b.level).then_with(|| b.name.cmp(&a.name)))
        .map(|c| c.name.clone())
        .unwrap_or_default()
}

/// Backfills missing official CDN icon URLs on equipped/manual PoE 1 Viscera rows once
/// `poe.ninja` `type=Viscera` icons finish loading into `g.prices.currency_icons`.
fn backfill_viscera_icons_from_prices(g: &mut TrackerState, db: &WealthDb) {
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

fn persist_gear_row_prefs(g: &TrackerState, db: &WealthDb, row: &CharacterItemEstimate) {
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

fn find_character_item_by_id(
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

fn reload_gear_events_state(g: &mut TrackerState, db: &WealthDb, league: &str) {
    g.gear_upgrade_history = Arc::new(
        db.load_all_character_gear_events(league, 200)
            .unwrap_or_default(),
    );
    g.queued_gear_snapshot_events = db.count_queued_character_gear_events(league);
}

fn resolve_viscera_icon(g: &TrackerState, item: &mut crate::poe_api::CharacterItem) {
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

fn merge_manual_viscera_into_snapshot(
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

fn apply_manual_viscera_state(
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

fn refresh_build_approx(g: &mut TrackerState, db: &WealthDb) {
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

fn merge_previous_estimates(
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
fn restore_cached_character_view(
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

fn refresh_snapshots_state_from_db(g: &mut TrackerState, db: &WealthDb) {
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

/// Automatically detects and scrubs historical RMT price spikes already saved in SQLite
/// `economy_snapshots` / `snapshot_baseline_items` whenever an item violates a deterministic
/// game-mechanic ceiling (3:1 Essence / Blight Oil vendor ladders or `<currencyitem>` Divination
/// Card turn-in reward sets, such as `Wailing Essence of Loathing -> 373 div` or
/// `Lucky Connections -> 100 div`). Respects any item the user explicitly `"confirmed"`.
pub(crate) fn auto_repair_historical_ceiling_spikes(
    g: &mut TrackerState,
    db: &WealthDb,
    stash_items: &[NormalizedItem],
) -> usize {
    if g.prices.total_entries == 0 {
        return 0;
    }
    let league = g.config.league.clone();
    let min_jump = g.divine_chaos().max(20.0) * SPIKE_MIN_STACK_DIVINES;

    let confirmed_names: HashSet<String> = g
        .price_spike_guards
        .values()
        .filter(|gr| gr.decision == "confirmed")
        .map(|gr| gr.item_name.trim().to_ascii_lowercase())
        .collect();

    let mut cards_by_name: HashMap<String, NormalizedItem> = HashMap::new();
    for it in stash_items {
        if it.frame_type == 6 {
            cards_by_name
                .entry(it.display_name.trim().to_ascii_lowercase())
                .or_insert_with(|| it.clone());
        }
    }
    let mut loaded_all_cards = false;
    let is_div_card_in_prices = |name_lc: &str, prices: &PriceTable| -> bool {
        prices.by_name.get(name_lc).is_some_and(|rows| {
            rows.iter()
                .any(|e| e.category.eq_ignore_ascii_case("DivinationCard"))
        })
    };
    let ensure_card_lookup = |name_lc: &str,
                              prices: &PriceTable,
                              cards: &mut HashMap<String, NormalizedItem>,
                              loaded_all: &mut bool| {
        if !cards.contains_key(name_lc) && !*loaded_all && is_div_card_in_prices(name_lc, prices) {
            *loaded_all = true;
            if let Ok(db_cards) = db.load_divination_card_samples(&league) {
                for (k, it) in db_cards {
                    cards.entry(k).or_insert(it);
                }
            }
        }
    };

    let mut repaired = 0usize;
    if let Ok(candidates) = db.find_historical_price_spike_candidates(&league, min_jump) {
        for (snap_id, name, _prev_u, curr_u) in candidates {
            let name_lc = name.trim().to_ascii_lowercase();
            if confirmed_names.contains(&name_lc) {
                continue;
            }
            ensure_card_lookup(&name_lc, &g.prices, &mut cards_by_name, &mut loaded_all_cards);
            let sample_card = cards_by_name.get(&name_lc);
            if let Some((max_sane, act_kind, act_reason)) = g
                .prices
                .deterministic_item_ceiling_details(&name, sample_card)
            {
                if curr_u > max_sane {
                    if let Ok(Some(_)) = db.revert_historical_price_spike(
                        &league,
                        snap_id,
                        &name,
                        Some(max_sane),
                        Some((act_kind, &act_reason)),
                    ) {
                        repaired += 1;
                    }
                }
            }
        }
    }

    // Also scrub any poisoned rolling baseline entry exceeding a deterministic vendor/card ceiling
    if let Ok(base_map) = db.load_snapshot_baseline(&league) {
        for bs in base_map.values() {
            if bs.unit_chaos <= 15.0 {
                continue;
            }
            let name_lc = bs.name.trim().to_ascii_lowercase();
            if confirmed_names.contains(&name_lc) {
                continue;
            }
            ensure_card_lookup(&name_lc, &g.prices, &mut cards_by_name, &mut loaded_all_cards);
            let sample_card = cards_by_name.get(&name_lc);
            if let Some(max_sane) = g
                .prices
                .deterministic_item_ceiling_chaos(&bs.name, sample_card)
            {
                if bs.unit_chaos > max_sane {
                    let clamped = sample_card
                        .and_then(|it| g.prices.price_item(it))
                        .map(|m| m.unit_chaos)
                        .unwrap_or(0.0);
                    if db
                        .clamp_poisoned_baseline_item(&league, &bs.name, max_sane, clamped)
                        .unwrap_or(false)
                    {
                        repaired += 1;
                    }
                }
            }
        }
    }

    if repaired > 0 {
        refresh_snapshots_state_from_db(g, db);
    }
    repaired
}

fn reload_valuation_from_db(g: &mut TrackerState, db: &WealthDb) -> Vec<NormalizedItem> {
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

fn check_and_fire_goal_notifications(g: &mut TrackerState, db: &WealthDb) {
    let div_rate = g.divine_chaos();
    let total_chaos = g.total_chaos;
    let mut fired_titles: Vec<(i64, String, u32, f64)> = Vec::new();
    let mut reset_ids: Vec<i64> = Vec::new();

    for goal in g.goals.iter() {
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
        if let Some(goal) = Arc::make_mut(&mut g.goals).iter_mut().find(|x| x.id == id) {
            goal.notified_reached = false;
        }
    }

    for (id, name, qty, target_chaos) in fired_titles {
        let _ = db.set_goal_notified_reached(id, true);
        if let Some(goal) = Arc::make_mut(&mut g.goals).iter_mut().find(|x| x.id == id) {
            goal.notified_reached = true;
        }
        let qty_pfx = if qty > 1 {
            format!("{qty}x ")
        } else {
            String::new()
        };
        let title = format!("Goal Reached: {qty_pfx}{name}");
        let body = format!(
            "Budget {} covers target price {} (Stash).",
            format_chaos_or_div(total_chaos, div_rate),
            format_chaos_or_div(target_chaos, div_rate)
        );
        send_goal_reached_notification(&title, &body);
        g.status_banner = format!("Goal reached: {qty_pfx}{name}. Desktop alert sent.");
    }
}

fn check_and_fire_poe2_goal_notifications(g: &mut TrackerState, db: &WealthDb) {
    let div_ex = g.poe2_divine_exalted();
    let total_ex = g.poe2_total_exalted;
    let mut fired: Vec<(i64, String, u32, f64)> = Vec::new();
    let mut reset_ids: Vec<i64> = Vec::new();

    for goal in g.poe2_goals.iter() {
        if !goal.notify_on_reach {
            continue;
        }
        let unit_ex = g.poe2_goal_unit_exalted(goal);
        let target_ex = unit_ex * goal.target_qty.max(1) as f64;
        if target_ex <= 1.0 {
            continue;
        }
        if total_ex >= target_ex && !goal.notified_reached {
            fired.push((goal.id, goal.name.clone(), goal.target_qty, target_ex));
        } else if total_ex < target_ex * 0.95 && goal.notified_reached {
            reset_ids.push(goal.id);
        }
    }

    for id in reset_ids {
        let _ = db.set_goal_notified_reached(id, false);
        if let Some(goal) = Arc::make_mut(&mut g.poe2_goals)
            .iter_mut()
            .find(|x| x.id == id)
        {
            goal.notified_reached = false;
        }
    }

    let fmt_ex_or_div = |ex: f64| -> String {
        if div_ex > 0.0 && ex >= div_ex {
            format!("{:.2} div", ex / div_ex)
        } else {
            format!("{ex:.0} ex")
        }
    };

    for (id, name, qty, target_ex) in fired {
        let _ = db.set_goal_notified_reached(id, true);
        if let Some(goal) = Arc::make_mut(&mut g.poe2_goals)
            .iter_mut()
            .find(|x| x.id == id)
        {
            goal.notified_reached = true;
        }
        let qty_pfx = if qty > 1 {
            format!("{qty}x ")
        } else {
            String::new()
        };
        let title = format!("PoE 2 Goal Reached: {qty_pfx}{name}");
        let body = format!(
            "Budget {} covers target price {} (PoE 2 Stash).",
            fmt_ex_or_div(total_ex),
            fmt_ex_or_div(target_ex)
        );
        send_goal_reached_notification(&title, &body);
        g.poe2_status_banner = format!("PoE 2 goal reached: {qty_pfx}{name}. Desktop alert sent.");
    }
}

async fn run_tracker_loop(
    handle: TrackerHandle,
    api: PoeApiClient,
    db: WealthDb,
    mut cmd_rx: mpsc::UnboundedReceiver<TrackerCommand>,
    mut poesessid: String,
    mut oauth_tokens: Option<OAuthTokenBundle>,
    mut unique_rolls: Arc<UniqueRollIndex>,
) {
    let (zone_tx, mut zone_rx) = mpsc::unbounded_channel::<ZoneEvent>();
    let mut watcher_stop: Option<oneshot::Sender<()>> = None;
    let (poe2_zone_tx, mut poe2_zone_rx) = mpsc::unbounded_channel::<ZoneEvent>();
    let mut poe2_watcher_stop: Option<oneshot::Sender<()>> = None;

    let (initial_log_path, initial_poe2_log_path) = {
        let g = handle.state.lock();
        (
            g.config.client_log_path.clone(),
            g.config.poe2_client_log_path.clone(),
        )
    };
    if !initial_log_path.trim().is_empty() {
        watcher_stop = Some(spawn_client_log_watcher(
            PathBuf::from(&initial_log_path),
            zone_tx.clone(),
        ));
    }
    if !initial_poe2_log_path.trim().is_empty() {
        poe2_watcher_stop = Some(spawn_client_log_watcher(
            PathBuf::from(&initial_poe2_log_path),
            poe2_zone_tx.clone(),
        ));
    }

    let mut auto_stash_tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(60),
    );
    auto_stash_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut mins_since_auto_stash: u32 = 0;
    let mut mins_since_price_refresh: u32 = 0;
    let mut login_in_flight = false;
    let mut oauth_in_flight = false;
    let compact_running = Arc::new(AtomicBool::new(false));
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

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    TrackerCommand::FetchLeagues => {
                        if let Ok(catalog) =
                            crate::pricing::fetch_league_catalog_with_client(&http_pool).await
                        {
                            let (need_price_refresh, resolved_for_rolls) = {
                                let mut g = handle.state.lock();
                                g.league_catalog = catalog;
                                if !g.is_account_bound() && g.config.league.trim().is_empty() {
                                    if let Some(cur) = g.league_catalog.current_challenge.clone() {
                                        g.config.league = cur;
                                    }
                                }
                                rebuild_available_leagues(&mut g);
                                let resolved =
                                    resolve_pricing_league(&g.config.league, &g.league_catalog);
                                let need_prices = g.prices.total_entries == 0
                                    || !g.prices.league.eq_ignore_ascii_case(&resolved);
                                (need_prices, resolved)
                            };
                            handle.request_repaint();
                            if need_price_refresh {
                                let _ = handle
                                    .cmd_tx
                                    .send(TrackerCommand::RefreshPrices { force: false });
                            }
                            if !unique_rolls_fetching
                                && unique_rolls.by_name.is_empty()
                                && !UniqueRollIndex::is_cache_fresh()
                            {
                                if let Some(ref tc) = trade_client {
                                    unique_rolls_fetching = true;
                                    let tc_c = tc.clone();
                                    let tx_c = handle.cmd_tx.clone();
                                    tokio::spawn(async move {
                                        let idx =
                                            tc_c.load_or_fetch_unique_rolls(&resolved_for_rolls).await;
                                        let _ = tx_c.send(TrackerCommand::UniqueRollsLoaded(idx));
                                    });
                                }
                            }
                        }
                    }
                    TrackerCommand::RefreshPrices { force } => {
                        let (league, fallback_price_league, price_mins) = {
                            let g = handle.state.lock();
                            let fallback =
                                resolve_pricing_league(&g.config.league, &g.league_catalog);
                            (
                                g.config.league.clone(),
                                fallback,
                                g.config.auto_price_refresh_mins,
                            )
                        };
                        let try_own_private = is_private_league(&league);
                        let primary_cache_key = if try_own_private {
                            league.as_str()
                        } else {
                            fallback_price_league.as_str()
                        };
                        mins_since_price_refresh = 0;

                        if !force {
                            let cached_opt = PriceTable::load_cached(primary_cache_key, 25)
                                .or_else(|| {
                                    if try_own_private {
                                        PriceTable::load_cached(&fallback_price_league, 25)
                                    } else {
                                        None
                                    }
                                });
                            if let Some(cached) = cached_opt {
                                let mut g = handle.state.lock();
                                g.status_banner = if cached.league.eq_ignore_ascii_case(&league) {
                                    format!(
                                        "Loaded {} {} prices from cache (1 div = {:.1}c)",
                                        cached.total_entries, cached.league, cached.divine_chaos
                                    )
                                } else {
                                    format!(
                                        "Loaded {} {} reference prices for {} (1 div = {:.1}c)",
                                        cached.total_entries,
                                        cached.league,
                                        league,
                                        cached.divine_chaos
                                    )
                                };
                                g.prices = Arc::new(cached);
                                g.prices_gen = g.prices_gen.wrapping_add(1);
                                g.next_price_refresh_at = (price_mins > 0).then(|| {
                                    Utc::now() + chrono::Duration::minutes(price_mins as i64)
                                });
                                reload_valuation_from_db(&mut g, &db);
                                backfill_viscera_icons_from_prices(&mut g, &db);
                                drop(g);
                                handle.request_repaint();
                                continue;
                            }
                        }

                        // For Private Leagues, try their own poe.ninja economy first; if poe.ninja
                        // doesn't index that private league (0 entries), fall back cleanly to the
                        // parent regular trade league so valuation still works!
                        let mut live_result: Option<Result<PriceTable>> = None;
                        if try_own_private {
                            set_busy(
                                &handle,
                                Some(format!("Fetching poe.ninja prices for {league}...")),
                            );
                            if let Ok(pl_table) =
                                PriceTable::fetch_live_with_client(&http_pool, &league).await
                            {
                                if pl_table.total_entries > 0 {
                                    live_result = Some(Ok(pl_table));
                                }
                            }
                        }
                        let final_res = match live_result {
                            Some(ok) => ok,
                            None => {
                                set_busy(
                                    &handle,
                                    Some(format!(
                                        "Fetching poe.ninja prices for {fallback_price_league}..."
                                    )),
                                );
                                PriceTable::fetch_live_with_client(
                                    &http_pool,
                                    &fallback_price_league,
                                )
                                .await
                            }
                        };

                        match final_res {
                            Ok(table) => {
                                let mut g = handle.state.lock();
                                g.status_banner = if table.league.eq_ignore_ascii_case(&league) {
                                    format!(
                                        "Synced {} {} prices from poe.ninja (1 div = {:.1}c)",
                                        table.total_entries, table.league, table.divine_chaos
                                    )
                                } else {
                                    format!(
                                        "Synced {} {} reference prices for {} (1 div = {:.1}c)",
                                        table.total_entries,
                                        table.league,
                                        league,
                                        table.divine_chaos
                                    )
                                };
                                g.last_error = None;
                                g.prices = Arc::new(table);
                                g.prices_gen = g.prices_gen.wrapping_add(1);
                                g.next_price_refresh_at = (price_mins > 0).then(|| {
                                    Utc::now() + chrono::Duration::minutes(price_mins as i64)
                                });
                                reload_valuation_from_db(&mut g, &db);
                                backfill_viscera_icons_from_prices(&mut g, &db);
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
                        let mut auto_switched_league = false;
                        match api.fetch_characters(&cfg.account_name, &cfg.realm, &poesessid).await {
                            Ok(chars) => {
                                let _ = db.replace_characters(&chars);
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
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
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
                                g.last_error = Some(format!("{err:#}"));
                            }
                        }
                        if auto_switched_league {
                            handle.bump_epoch();
                            let _ = handle
                                .cmd_tx
                                .send(TrackerCommand::RefreshPrices { force: false });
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
                            Ok((tabs, _first_items)) => {
                                // Only persist tab metadata on discovery — never pre-populate tab 0's
                                // items before the user selects tabs and runs Sync Stash!
                                let _ = db.replace_stash_tabs(&cfg.league, &tabs);
                                let mut g = handle.state.lock();
                                g.quota = api.limiter().snapshot();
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
                    TrackerCommand::RefreshTrackedStash | TrackerCommand::TakeAutoSnapshot => {
                        let is_auto = matches!(cmd, TrackerCommand::TakeAutoSnapshot);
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
                        let _ = db.delete_economy_snapshot(snap_id);
                        let mut g = handle.state.lock();
                        let league = g.config.league.clone();
                        let db_p = PathBuf::from(&g.db_path);
                        g.snapshots = Arc::new(
                            db.load_economy_snapshots(&league, MAX_LOADED_SNAPSHOT_HEADERS)
                                .unwrap_or_default(),
                        );
                        Arc::make_mut(&mut g.archived_detail_cache).remove(snap_id);
                        reload_gear_events_state(&mut g, &db, &league);
                        recompute_session_from_snapshots(&mut g);
                        g.db_stats = db.db_stats(&league, Some(&db_p));
                        g.status_banner = "Deleted snapshot from SQLite history.".to_string();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::CompactDatabase => {
                        if compact_running
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_err()
                        {
                            continue;
                        }
                        let (league, db_p) = {
                            let mut g = handle.state.lock();
                            g.status_banner = "Compacting SQLite database...".to_string();
                            (g.config.league.clone(), PathBuf::from(&g.db_path))
                        };
                        handle.request_repaint();
                        let db_c = db.clone();
                        let h_c = handle.clone();
                        let flag = Arc::clone(&compact_running);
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
                        if req_seq < handle.archive_req_seq.load(Ordering::Acquire) {
                            continue;
                        }
                        let needed: Vec<(i64, u8)> = {
                            let g = handle.state.lock();
                            requests
                                .into_iter()
                                .filter(|(sid, _)| !g.archived_detail_cache.contains(*sid))
                                .take(8)
                                .collect()
                        };
                        if needed.is_empty() {
                            continue;
                        }
                        let db_cl = db.clone();
                        let h_cl = handle.clone();
                        let epoch = handle.current_epoch();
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
                        if epoch != handle.current_epoch()
                            || req_seq < handle.archive_req_seq.load(Ordering::Acquire)
                        {
                            continue;
                        }
                        {
                            let mut g = handle.state.lock();
                            let cache = Arc::make_mut(&mut g.archived_detail_cache);
                            for (sid, payload) in loaded {
                                cache.insert(sid, Arc::new(payload));
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::ResetSession => {
                        let mut g = handle.state.lock();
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
                        handle.request_repaint();
                    }
                    TrackerCommand::SaveSettings { mut config, new_poesessid } => {
                        let (prev_log, prev_league, prev_account, prev_char, was_bound) = {
                            let g = handle.state.lock();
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
                                handle.state.lock().last_error =
                                    Some(format!("Failed saving session key: {err}"));
                            } else {
                                poesessid = raw_sess.trim().to_string();
                            }
                        }
                        let mut stale_goals_after_switch: Vec<i64> = Vec::new();
                        if let Err(err) = save_config(&config) {
                            handle.state.lock().last_error =
                                Some(format!("Failed saving config: {err}"));
                        } else {
                            let mut g = handle.state.lock();
                            let league_changed = config.league != prev_league;
                            let snap_interval_changed =
                                config.auto_snapshot_mins != g.config.auto_snapshot_mins;
                            let price_interval_changed =
                                config.auto_price_refresh_mins != g.config.auto_price_refresh_mins;
                            g.config = config.clone();
                            g.poesessid_configured = !poesessid.is_empty();
                            if !was_bound && g.is_account_bound() {
                                g.onboarding_jump_to_stash_seq =
                                    g.onboarding_jump_to_stash_seq.saturating_add(1);
                            }
                            if snap_interval_changed {
                                mins_since_auto_stash = 0;
                                g.next_auto_snapshot_at = (config.auto_snapshot_mins > 0).then(|| {
                                    Utc::now()
                                        + chrono::Duration::minutes(config.auto_snapshot_mins as i64)
                                });
                            }
                            if price_interval_changed {
                                mins_since_price_refresh = 0;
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
                                    db.load_price_spike_guards(&config.league)
                                        .unwrap_or_default(),
                                );
                                g.pending_price_spikes = Arc::new(Vec::new());
                                g.active_spike_badges = Arc::new(HashMap::new());
                                g.stash_tabs =
                                    Arc::new(db.load_stash_tabs(&config.league).unwrap_or_default());
                                let _ = db
                                    .backfill_and_repair_snapshot_build_characters(&config.league);
                                g.snapshots = Arc::new(
                                    db.load_economy_snapshots(
                                        &config.league,
                                        MAX_LOADED_SNAPSHOT_HEADERS,
                                    )
                                    .unwrap_or_default(),
                                );
                                g.archived_detail_cache = Arc::new(SnapshotArchiveLru::default());
                                g.filtered_spikes_by_snapshot = Arc::new(
                                    db.load_filtered_spikes_for_league(&config.league)
                                        .unwrap_or_default(),
                                );
                                reload_gear_events_state(&mut g, &db, &config.league);
                                g.char_snapshot_queued = g.queued_gear_snapshot_events > 0;
                                let (anchor_ts, anchor_base) =
                                    detect_active_session_anchor(&g.snapshots, Utc::now());
                                g.session_started_at = anchor_ts;
                                g.session_baseline_chaos = anchor_base;
                                recompute_session_from_snapshots(&mut g);
                                let loaded_goals =
                                    db.load_goals(&config.league).unwrap_or_default();
                                stale_goals_after_switch = loaded_goals
                                    .iter()
                                    .filter(|goal| crate::goals::goal_needs_refresh(goal))
                                    .map(|goal| goal.id)
                                    .collect();
                                g.goals = Arc::new(loaded_goals);
                                g.last_stash_sync = db.last_stash_sync_time(&config.league);
                                g.db_stats = db.db_stats(&config.league, Some(&db_p));
                                rebuild_available_leagues(&mut g);
                            }
                            if league_changed
                                || !config.character_name.eq_ignore_ascii_case(&prev_char)
                            {
                                handle.cancel_unique_estimates();
                                let _ = restore_cached_character_view(&mut g, &db, &unique_rolls);
                            }
                            reload_valuation_from_db(&mut g, &db);
                            g.status_banner = "Settings saved locally.".to_string();
                            g.last_error = None;
                        }
                        for gid in stale_goals_after_switch {
                            spawn_goal_details_fetch(&handle, gid, &http_pool);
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
                        if config.league != prev_league || account_changed {
                            handle.bump_epoch();
                            handle.cancel_stash_sync();
                            handle.cancel_unique_estimates();
                            if config.league != prev_league {
                                let _ = handle
                                    .cmd_tx
                                    .send(TrackerCommand::RefreshPrices { force: false });
                            }
                            if !poesessid.is_empty() && !config.account_name.trim().is_empty() {
                                if account_changed {
                                    let _ = handle.cmd_tx.send(TrackerCommand::FetchCharacters);
                                }
                                let _ = handle.cmd_tx.send(TrackerCommand::FetchStashTabList);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::FetchCharacterGear => {
                        let (cfg, already_loading) = {
                            let mut g = handle.state.lock();
                            let loading = g.character_gear_loading;
                            if !loading {
                                g.character_gear_loading = true;
                                g.character_gear_error = None;
                            }
                            (g.config.clone(), loading)
                        };
                        if already_loading {
                            continue;
                        }
                        if cfg.account_name.trim().is_empty()
                            || cfg.character_name.trim().is_empty()
                            || poesessid.trim().is_empty()
                        {
                            let mut g = handle.state.lock();
                            g.character_gear_loading = false;
                            g.character_gear_error = Some(
                                "Sign in and select a character in Settings to load equipped gear."
                                    .to_string(),
                            );
                            drop(g);
                            handle.request_repaint();
                            continue;
                        }
                        handle.request_repaint();
                        let api_clone = api.clone();
                        let tx = handle.cmd_tx.clone();
                        let sess = poesessid.clone();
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
                            let mut g = handle.state.lock();
                            g.quota = api.limiter().snapshot();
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
                                        let manual_viscera = db.load_character_manual_viscera(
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
                                        let (gear_costs, pending_upgrades, newly_queued) = db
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
                                            &unique_rolls,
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
                                        let _ = db.update_character_gear_ninja_baselines(
                                            &ledger_league,
                                            &character_name,
                                            &ninja_pairs,
                                        );
                                        let upgrade_n = pending_upgrades.len();
                                        let first_upgrade_name = pending_upgrades
                                            .first()
                                            .map(|u| u.name.clone())
                                            .unwrap_or_default();
                                        let _ = db.save_character_equipment_cache(
                                            &ledger_league,
                                            &character_name,
                                            &snap,
                                        );
                                        g.character_gear = Some(Arc::new(snap));
                                        g.character_unique_estimates = Arc::new(initial_items);
                                        g.character_gem_estimates = Arc::new(initial_gems);
                                        g.character_viscera_estimates = Arc::new(initial_viscera);
                                        g.pending_gear_upgrades = Arc::new(pending_upgrades);
                                        reload_gear_events_state(&mut g, &db, &ledger_league);
                                        g.char_snapshot_queued = true;
                                        refresh_build_approx(&mut g, &db);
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
                        handle.request_repaint();
                    }
                    TrackerCommand::SyncCharacterUniqueBaselines { weapon_set_two } => {
                        {
                            let mut g = handle.state.lock();
                            if let Some(ref snap) = g.character_gear {
                                let prev_gear = g.character_unique_estimates.clone();
                                let prev_gems = g.character_gem_estimates.clone();
                                let prev_viscera = g.character_viscera_estimates.clone();
                                let mut fresh_gear = build_initial_character_estimates(
                                    snap,
                                    &g.prices,
                                    weapon_set_two,
                                    &unique_rolls,
                                );
                                let mut fresh_gems = build_initial_character_gem_estimates(
                                    snap,
                                    &g.prices,
                                    weapon_set_two,
                                );
                                let mut fresh_viscera =
                                    build_initial_character_viscera_estimates(snap, &g.prices);
                                if let Ok((saved_costs, _)) = db.load_character_gear_costs(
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
                                refresh_build_approx(&mut g, &db);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::UniqueRollsLoaded(idx) => {
                        unique_rolls_fetching = false;
                        unique_rolls = idx;
                        {
                            let mut g = handle.state.lock();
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
                                            &unique_rolls,
                                            !row.user_customized && row.trade_chaos.is_none(),
                                        );
                                    }
                                }
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::ToggleCharacterItemMod { item_id, mod_id } => {
                        {
                            let mut g = handle.state.lock();
                            let updated_row =
                                mutate_character_estimate_row(&mut g, &item_id, false, |row| {
                                    let m = row.mods.iter_mut().find(|m| m.id == mod_id)?;
                                    m.selected = !m.selected;
                                    row.user_customized = true;
                                    Some(row.clone())
                                });
                            if let Some(ref row) = updated_row {
                                persist_gear_row_prefs(&g, &db, row);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::ToggleCharacterItemModExact { item_id, mod_id } => {
                        {
                            let mut g = handle.state.lock();
                            let updated_row =
                                mutate_character_estimate_row(&mut g, &item_id, false, |row| {
                                    let m = row.mods.iter_mut().find(|m| m.id == mod_id)?;
                                    if !m.has_exact_toggle() {
                                        return None;
                                    }
                                    m.exact_roll = !m.exact_roll;
                                    row.user_customized = true;
                                    Some(row.clone())
                                });
                            if let Some(ref row) = updated_row {
                                persist_gear_row_prefs(&g, &db, row);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::SetCharacterItemAllExact { item_id, exact } => {
                        {
                            let mut g = handle.state.lock();
                            let updated_row =
                                mutate_character_estimate_row(&mut g, &item_id, false, |row| {
                                    for m in &mut row.mods {
                                        if m.has_exact_toggle() {
                                            m.exact_roll = exact;
                                        }
                                    }
                                    row.user_customized = true;
                                    Some(row.clone())
                                });
                            if let Some(ref row) = updated_row {
                                persist_gear_row_prefs(&g, &db, row);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::RecordCharacterGearCost {
                        item_id,
                        amount,
                        currency,
                    } => {
                        {
                            let mut g = handle.state.lock();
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
                            let _ = db.set_character_gear_cost(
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
                            reload_gear_events_state(&mut g, &db, &league);
                            if g.snapshots.iter().any(|s| {
                                s.gear_events.iter().any(|e| e.new_item_id == item_id)
                            }) {
                                g.snapshots = Arc::new(
                                    db.load_economy_snapshots(&league, 1000).unwrap_or_default(),
                                );
                            }
                            refresh_build_approx(&mut g, &db);
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::ToggleCharacterItemOption {
                        item_id,
                        include_non_corrupted,
                        match_base_type,
                    } => {
                        {
                            let mut g = handle.state.lock();
                            let updated_row =
                                mutate_character_estimate_row(&mut g, &item_id, false, |row| {
                                    if let Some(v) = include_non_corrupted {
                                        row.include_non_corrupted = v;
                                    }
                                    if let Some(v) = match_base_type {
                                        row.match_base_type = v;
                                    }
                                    row.user_customized = true;
                                    Some(row.clone())
                                });
                            if let Some(ref row) = updated_row {
                                persist_gear_row_prefs(&g, &db, row);
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::EstimateSingleCharacterItem { item_id } => {
                        let Some(tc) = trade_client.clone() else {
                            let mut g = handle.state.lock();
                            g.character_unique_error =
                                Some("Trade HTTP client unavailable.".to_string());
                            drop(g);
                            handle.request_repaint();
                            continue;
                        };
                        let job = {
                            let mut g = handle.state.lock();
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
                                    persist_gear_row_prefs(&g, &db, &row_snap);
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
                        handle.request_repaint();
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
                            let tx = handle.cmd_tx.clone();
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
                        handle.cancel_unique_estimates();
                    }
                    TrackerCommand::EstimateCharacterUniques { weapon_set_two } => {
                        let Some(tc) = trade_client.clone() else {
                            let mut g = handle.state.lock();
                            g.character_unique_error =
                                Some("Trade HTTP client unavailable.".to_string());
                            drop(g);
                            handle.request_repaint();
                            continue;
                        };
                        let prep = {
                            let mut g = handle.state.lock();
                            if g.character_unique_estimating {
                                None
                            } else if let Some(snap) = g.character_gear.clone() {
                                let trade_league =
                                    resolve_pricing_league(&g.config.league, &g.league_catalog);
                                let prices = g.prices.clone();
                                let prev = g.character_unique_estimates.clone();
                                let mut estimates = build_initial_character_estimates(
                                    &snap,
                                    &prices,
                                    weapon_set_two,
                                    &unique_rolls,
                                );
                                if let Ok((saved_costs, _)) = db.load_character_gear_costs(
                                    &g.config.league,
                                    &g.config.character_name,
                                ) {
                                    apply_gear_costs(&mut estimates, &saved_costs);
                                }
                                merge_previous_estimates(&mut estimates, &prev, true);
                                let mut queue = Vec::new();
                                for est in &mut estimates {
                                    let skip_nobrainer = est.is_unique()
                                        && est.is_ninja_nobrainer
                                        && est.ninja_chaos.is_some()
                                        && !est.user_customized;
                                    if !skip_nobrainer {
                                        if let Some(it) =
                                            find_character_item_by_id(&snap, &est.item_id)
                                        {
                                            est.checking = true;
                                            est.error = None;
                                            let allow_relax =
                                                est.is_unique() && !est.user_customized;
                                            let label = it.name.clone();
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
                                g.character_unique_estimates = Arc::new(estimates);
                                g.character_unique_error = None;
                                if total > 0 {
                                    g.character_unique_estimating = true;
                                    g.character_unique_progress = Some((0, total));
                                    handle.unique_est_cancel.store(false, Ordering::Relaxed);
                                    Some((
                                        g.config.character_name.clone(),
                                        trade_league,
                                        prices,
                                        queue,
                                    ))
                                } else {
                                    g.character_unique_estimating = false;
                                    g.character_unique_progress = None;
                                    g.status_banner =
                                        "All equipped gear already priced from poe.ninja."
                                            .to_string();
                                    None
                                }
                            } else {
                                None
                            }
                        };
                        handle.request_repaint();
                        if let Some((ch_name, trade_league, prices, queue)) = prep {
                            spawn_batch_character_estimates(
                                &handle,
                                tc,
                                ch_name,
                                trade_league,
                                prices,
                                queue,
                                BatchEstimateKind::Gear,
                            );
                        }
                    }
                    TrackerCommand::EstimateCharacterGems { weapon_set_two } => {
                        let Some(tc) = trade_client.clone() else {
                            let mut g = handle.state.lock();
                            g.character_unique_error =
                                Some("Trade HTTP client unavailable.".to_string());
                            drop(g);
                            handle.request_repaint();
                            continue;
                        };
                        let prep = {
                            let mut g = handle.state.lock();
                            if g.character_unique_estimating {
                                None
                            } else if let Some(snap) = g.character_gear.clone() {
                                let trade_league =
                                    resolve_pricing_league(&g.config.league, &g.league_catalog);
                                let prices = g.prices.clone();
                                let prev = g.character_gem_estimates.clone();
                                let mut estimates = build_initial_character_gem_estimates(
                                    &snap,
                                    &prices,
                                    weapon_set_two,
                                );
                                if let Ok((saved_costs, _)) = db.load_character_gear_costs(
                                    &g.config.league,
                                    &g.config.character_name,
                                ) {
                                    apply_gear_costs(&mut estimates, &saved_costs);
                                }
                                merge_previous_estimates(&mut estimates, &prev, true);
                                sort_gem_estimates(&mut estimates);
                                let mut queue = Vec::new();
                                for est in &mut estimates {
                                    let skip_nobrainer = est.is_ninja_nobrainer
                                        && est.ninja_chaos.is_some()
                                        && !est.user_customized;
                                    if !skip_nobrainer {
                                        if let Some(it) =
                                            find_character_item_by_id(&snap, &est.item_id)
                                        {
                                            est.checking = true;
                                            est.error = None;
                                            queue.push((
                                                it,
                                                est.name.clone(),
                                                est.mods.clone(),
                                                est.include_non_corrupted,
                                                est.match_base_type,
                                                false,
                                            ));
                                        }
                                    }
                                }
                                let total = queue.len();
                                g.character_gem_estimates = Arc::new(estimates);
                                g.character_unique_error = None;
                                if total > 0 {
                                    g.character_unique_estimating = true;
                                    g.character_unique_progress = Some((0, total));
                                    handle.unique_est_cancel.store(false, Ordering::Relaxed);
                                    Some((
                                        g.config.character_name.clone(),
                                        trade_league,
                                        prices,
                                        queue,
                                    ))
                                } else {
                                    g.character_unique_estimating = false;
                                    g.character_unique_progress = None;
                                    g.status_banner =
                                        "All equipped gems already priced accurately via poe.ninja (expand any gem for live Trade check)."
                                            .to_string();
                                    None
                                }
                            } else {
                                None
                            }
                        };
                        handle.request_repaint();
                        if let Some((ch_name, trade_league, prices, queue)) = prep {
                            spawn_batch_character_estimates(
                                &handle,
                                tc,
                                ch_name,
                                trade_league,
                                prices,
                                queue,
                                BatchEstimateKind::Gems,
                            );
                        }
                    }
                    TrackerCommand::EstimateCharacterViscera => {
                        let Some(tc) = trade_client.clone() else {
                            let mut g = handle.state.lock();
                            g.character_unique_error =
                                Some("Trade HTTP client unavailable.".to_string());
                            drop(g);
                            handle.request_repaint();
                            continue;
                        };
                        let prep = {
                            let mut g = handle.state.lock();
                            if g.character_unique_estimating {
                                None
                            } else if let Some(snap) = g.character_gear.clone() {
                                let trade_league =
                                    resolve_pricing_league(&g.config.league, &g.league_catalog);
                                let prices = g.prices.clone();
                                let prev = g.character_viscera_estimates.clone();
                                let mut estimates =
                                    build_initial_character_viscera_estimates(&snap, &prices);
                                if let Ok((saved_costs, _)) = db.load_character_gear_costs(
                                    &g.config.league,
                                    &g.config.character_name,
                                ) {
                                    apply_gear_costs(&mut estimates, &saved_costs);
                                }
                                merge_previous_estimates(&mut estimates, &prev, true);
                                let mut queue = Vec::new();
                                for est in &mut estimates {
                                    if let Some(it) =
                                        find_character_item_by_id(&snap, &est.item_id)
                                    {
                                        est.checking = true;
                                        est.error = None;
                                        queue.push((
                                            it,
                                            est.name.clone(),
                                            est.mods.clone(),
                                            est.include_non_corrupted,
                                            est.match_base_type,
                                            false,
                                        ));
                                    }
                                }
                                let total = queue.len();
                                g.character_viscera_estimates = Arc::new(estimates);
                                g.character_unique_error = None;
                                if total > 0 {
                                    g.character_unique_estimating = true;
                                    g.character_unique_progress = Some((0, total));
                                    handle.unique_est_cancel.store(false, Ordering::Relaxed);
                                    Some((
                                        g.config.character_name.clone(),
                                        trade_league,
                                        prices,
                                        queue,
                                    ))
                                } else {
                                    g.character_unique_estimating = false;
                                    g.character_unique_progress = None;
                                    g.status_banner =
                                        "No equipped Viscera loaded to estimate.".to_string();
                                    None
                                }
                            } else {
                                None
                            }
                        };
                        handle.request_repaint();
                        if let Some((ch_name, trade_league, prices, queue)) = prep {
                            spawn_batch_character_estimates(
                                &handle,
                                tc,
                                ch_name,
                                trade_league,
                                prices,
                                queue,
                                BatchEstimateKind::Viscera,
                            );
                        }
                    }
                    TrackerCommand::AddManualViscera(item_box) => {
                        let mut item = *item_box;
                        {
                            let mut g = handle.state.lock();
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
                                match db.upsert_character_manual_viscera(
                                    &ledger_league,
                                    &ch_name,
                                    &[item],
                                ) {
                                    Ok(manual_list) => {
                                        apply_manual_viscera_state(
                                            &mut g,
                                            &db,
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
                        handle.request_repaint();
                    }
                    TrackerCommand::RemoveManualViscera { slot_id } => {
                        {
                            let mut g = handle.state.lock();
                            let ch_name = g.config.character_name.trim().to_string();
                            let ledger_league = g
                                .character_gear
                                .as_ref()
                                .map(|s| s.league.clone())
                                .filter(|l| !l.trim().is_empty())
                                .unwrap_or_else(|| g.config.league.clone());
                            if !ch_name.is_empty() && !ledger_league.trim().is_empty() {
                                match db.remove_character_manual_viscera(
                                    &ledger_league,
                                    &ch_name,
                                    &slot_id,
                                ) {
                                    Ok(manual_list) => {
                                        apply_manual_viscera_state(
                                            &mut g,
                                            &db,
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
                        handle.request_repaint();
                    }
                    TrackerCommand::ImportVisceraFromPob(raw_input) => {
                        let trimmed = raw_input.trim().to_string();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let (ch_name, ledger_league) = {
                            let mut g = handle.state.lock();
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
                                handle.request_repaint();
                                continue;
                            }
                            g.viscera_import_busy = true;
                            g.viscera_import_notice = Some(("Importing Viscera from PoB...".to_string(), false));
                            (ch, lg)
                        };
                        handle.request_repaint();

                        let tx = handle.cmd_tx.clone();
                        let http_c = http_pool.clone();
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
                            let mut g = handle.state.lock();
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
                                            match db.upsert_character_manual_viscera(
                                                &league,
                                                &character_name,
                                                &items,
                                            ) {
                                                Ok(manual_list) => {
                                                    apply_manual_viscera_state(
                                                        &mut g,
                                                        &db,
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
                        handle.request_repaint();
                    }
                    TrackerCommand::CharacterUniqueEstimateUpdated {
                        character_name,
                        item_id,
                        progress,
                        outcome,
                    } => {
                        {
                            let mut g = handle.state.lock();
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
                                                let _ = db.save_character_gear_trade_estimate(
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
                                    reload_gear_events_state(&mut g, &db, &ledger_league);
                                }
                                refresh_build_approx(&mut g, &db);
                                let still_checking = g.character_unique_estimating
                                    || g.character_unique_estimates.iter().any(|r| r.checking)
                                    || g.character_gem_estimates.iter().any(|r| r.checking)
                                    || g.character_viscera_estimates.iter().any(|r| r.checking);
                                if !still_checking {
                                    g.trade_busy_message = None;
                                }
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::CharacterUniqueEstimateFinished {
                        character_name,
                        item_ids,
                        cancelled,
                        kind,
                    } => {
                        {
                            let mut g = handle.state.lock();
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
                        handle.request_repaint();
                    }
                    TrackerCommand::SelectCharacter(char_name) => {
                        let trimmed = char_name.trim().to_string();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let cfg_to_save = {
                            let mut g = handle.state.lock();
                            let changed = !g.config.character_name.eq_ignore_ascii_case(&trimmed);
                            g.config.character_name = trimmed.clone();
                            let mut restored_from_cache = false;
                            if changed {
                                handle.cancel_unique_estimates();
                                restored_from_cache =
                                    restore_cached_character_view(&mut g, &db, &unique_rolls);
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
                        handle.request_repaint();
                    }
                    TrackerCommand::UpdateTrackedTabs(tab_ids) => {
                        let cfg_to_save = {
                            let mut g = handle.state.lock();
                            g.config.tracked_tab_ids = tab_ids;
                            g.config.sync_all_tabs = false;
                            let raw_stash = reload_valuation_from_db(&mut g, &db);
                            // Re-align the rolling economy baseline strictly to the newly checked tabs
                            // so unchecking/rechecking tabs never creates fake item losses or gains!
                            let _ = db.replace_snapshot_baseline(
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
                        handle.request_repaint();
                    }
                    TrackerCommand::UpdateCurrencyRatePairs(mut pairs) => {
                        pairs.truncate(3);
                        if pairs.is_empty() {
                            pairs = crate::config::default_currency_rate_pairs();
                        }
                        let cfg_to_save = {
                            let mut g = handle.state.lock();
                            g.config.currency_rate_pairs = pairs;
                            g.config.clone()
                        };
                        let _ = save_config(&cfg_to_save);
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
                                                .or_else(|| {
                                                    rows.iter().find(|e| {
                                                        e.category
                                                            .eq_ignore_ascii_case(&raw_category)
                                                    })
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
                                            item_class: crate::goals::canonical_item_class(
                                                &raw_category,
                                                None,
                                            ),
                                            properties: Vec::new(),
                                            enchant_mods: Vec::new(),
                                            implicit_mods: Vec::new(),
                                            explicit_mods: Vec::new(),
                                            mutated_mods: Vec::new(),
                                            sec_descr: String::new(),
                                            corrupted: false,
                                            flavour_text: String::new(),
                                            description: String::new(),
                                            tooltip_rev: 0,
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
                                g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
                                g.status_banner =
                                    format!("Added \"{name}\" to tracked goals. Loading poe.ninja stats...");
                                drop(g);
                                handle.request_repaint();
                                spawn_goal_details_fetch(&handle, id, &http_pool);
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
                        g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetActiveGoal(id) => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.set_active_goal(&league, id);
                        let mut g = handle.state.lock();
                        g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetGoalQuantity { id, qty } => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.set_goal_qty(id, qty);
                        let mut g = handle.state.lock();
                        g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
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
                        g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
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
                                .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
                                .or_else(|| goal.history.last().map(|p| p.chaos_value))
                                .unwrap_or(0.0);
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
                        spawn_goal_details_fetch(&handle, id, &http_pool);
                    }
                    TrackerCommand::GoalDetailsLoaded { id, payload } => {
                        let league = handle.state.lock().config.league.clone();
                        let _ = db.update_goal_details(id, &payload);
                        let mut g = handle.state.lock();
                        g.goals = Arc::new(db.load_goals(&league).unwrap_or_default());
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
                            let res = spawn_and_await_login_window().await;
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
                                        let was_bound = g.is_account_bound();
                                        g.poesessid_configured = !poesessid.is_empty();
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
                                                    handle.bump_epoch();
                                                    handle.cancel_stash_sync();
                                                    handle.cancel_unique_estimates();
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
                    TrackerCommand::ResolvePriceSpike {
                        item_key,
                        confirm_organic,
                    } => {
                        {
                            let mut g = handle.state.lock();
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
                                let _ = db.set_price_spike_decision(&league, &guard_row);
                                Arc::make_mut(&mut g.price_spike_guards)
                                    .insert(item_key.clone(), guard_row);
                                reload_valuation_from_db(&mut g, &db);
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
                        handle.request_repaint();
                    }
                    TrackerCommand::RevertSnapshotPriceSpike {
                        snapshot_id,
                        item_name,
                    } => {
                        {
                            let mut g = handle.state.lock();
                            let league = g.config.league.clone();
                            let div_rate = g.divine_chaos();
                            let allowed: HashSet<String> =
                                g.config.tracked_tab_ids.iter().cloned().collect();
                            let stash = db
                                .load_stash_items_for_tabs(&league, Some(&allowed))
                                .unwrap_or_default();
                            let mut sample_card = stash.iter().find(|it| {
                                it.frame_type == 6
                                    && it.display_name.trim().eq_ignore_ascii_case(&item_name)
                            });
                            let all_cards_fallback;
                            if sample_card.is_none() {
                                all_cards_fallback = db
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

                            if let Ok(Some((anchor_c, spiked_c, cat))) = db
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
                                        let _ = db.set_price_spike_decision(&league, &guard_row);
                                        Arc::make_mut(&mut g.price_spike_guards)
                                            .insert(k, guard_row);
                                    }
                                }
                                refresh_snapshots_state_from_db(&mut g, &db);
                                reload_valuation_from_db(&mut g, &db);
                                g.status_banner = format!(
                                    "Reverted {} price spike on {item_name} (restored to {}).",
                                    format_chaos_or_div(spiked_c, div_rate),
                                    format_chaos_or_div(anchor_c, div_rate)
                                );
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::DisconnectAccount => {
                        handle.bump_epoch();
                        handle.cancel_stash_sync();
                        handle.cancel_unique_estimates();
                        handle.cancel_oauth_login();
                        poesessid.clear();
                        oauth_tokens = None;
                        let _ = save_poesessid("");
                        let _ = save_oauth_tokens(None);
                        let _ = db.clear_all_data();
                        let _ = std::fs::remove_file(history_path());

                        let mut fresh_cfg = AppConfig::default();
                        {
                            let mut g = handle.state.lock();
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
                            g.db_stats = db.db_stats(&fresh_cfg.league, Some(&db_p));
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
                        let _ = handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPrices { force: false });
                        handle.request_repaint();
                    }
                    TrackerCommand::LaunchOAuthLogin => {
                        if oauth_in_flight {
                            continue;
                        }
                        let cid = crate::oauth::effective_client_id();
                        if cid.is_empty() {
                            let mut g = handle.state.lock();
                            g.oauth_error = Some(
                                "GGG OAuth 2.1 is not enabled in this build yet."
                                    .to_string(),
                            );
                            drop(g);
                            handle.request_repaint();
                            continue;
                        }
                        oauth_in_flight = true;
                        handle.oauth_cancel.store(false, Ordering::Relaxed);
                        {
                            let mut g = handle.state.lock();
                            g.oauth_in_flight = true;
                            g.oauth_error = None;
                            g.poe2_status_banner =
                                "Waiting for Path of Exile OAuth 2.1 sign-in in browser..."
                                    .to_string();
                        }
                        handle.request_repaint();
                        let cancel = Arc::clone(&handle.oauth_cancel);
                        let tx = handle.cmd_tx.clone();
                        let http_c = http_pool.clone();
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
                        handle.cancel_oauth_login();
                        let mut g = handle.state.lock();
                        g.poe2_status_banner = "Cancelling Path of Exile OAuth sign-in...".to_string();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::OAuthLoginCompleted(result) => {
                        oauth_in_flight = false;
                        match result {
                            Ok(bundle_box) => {
                                let bundle = *bundle_box;
                                if let Err(err) = save_oauth_tokens(Some(&bundle)) {
                                    let mut g = handle.state.lock();
                                    g.oauth_in_flight = false;
                                    g.oauth_error =
                                        Some(format!("Failed saving OAuth token file: {err}"));
                                } else {
                                    let acct_name = bundle.account_name.trim().to_string();
                                    oauth_tokens = Some(bundle);
                                    {
                                        let mut g = handle.state.lock();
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
                                    let _ = handle.cmd_tx.send(TrackerCommand::FetchPoe2Characters);
                                }
                            }
                            Err(msg) => {
                                let mut g = handle.state.lock();
                                g.oauth_in_flight = false;
                                g.oauth_error = Some(msg);
                                g.poe2_status_banner =
                                    "OAuth 2.1 sign-in did not complete.".to_string();
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::FetchPoe2Leagues => {
                        let tx = handle.cmd_tx.clone();
                        let http_c = http_pool.clone();
                        tokio::spawn(async move {
                            let res = fetch_poe2_public_leagues(&http_c)
                                .await
                                .map_err(|e| format!("{e:#}"));
                            let _ = tx.send(TrackerCommand::Poe2PublicLeaguesLoaded(res));
                        });
                    }
                    TrackerCommand::Poe2PublicLeaguesLoaded(res) => {
                        if let Ok(catalog) = res {
                            let mut switched_poe2_league = false;
                            let mut g = handle.state.lock();
                            let count = catalog.all_leagues.len();
                            let chal = catalog.current_challenge.clone();
                            g.poe2_league_catalog = catalog;
                            let has_chars_in_current = g
                                .poe2_characters
                                .iter()
                                .any(|c| c.league.eq_ignore_ascii_case(&g.config.poe2_league));
                            if !has_chars_in_current
                                && g.config.poe2_league.eq_ignore_ascii_case("Standard")
                            {
                                if let Some(ref c) = chal {
                                    g.config.poe2_league = c.clone();
                                    let _ = save_config(&g.config);
                                    g.poe2_goals = Arc::new(
                                        db.load_goals(&poe2_goal_db_league_key(&g.config.poe2_league))
                                            .unwrap_or_default(),
                                    );
                                    reload_poe2_stash_from_db(&mut g, &db);
                                    switched_poe2_league = true;
                                }
                            }
                            rebuild_poe2_available_leagues(&mut g);
                            if !g.oauth_in_flight
                                && !g.poe2_characters_loading
                                && !g.poe2_prices_loading
                            {
                                if g.poe2_prices.total_entries > 0
                                    && g.poe2_prices.divine_exalted > 0.0
                                {
                                    g.poe2_status_banner = format!(
                                        "Loaded {} {} PoE 2 prices (1 div = {} ex) · {count} leagues",
                                        g.poe2_prices.total_entries,
                                        g.poe2_prices.league,
                                        format_poe2_rate(g.poe2_prices.divine_exalted)
                                    );
                                } else if g.oauth_connected {
                                    g.poe2_status_banner = format!(
                                        "Loaded {count} PoE 2 leagues ({} account characters).",
                                        g.poe2_characters.len()
                                    );
                                } else if g.is_account_bound() {
                                    g.poe2_status_banner = format!(
                                        "Shared GGG account ({}) | {count} live PoE 2 leagues ready.",
                                        g.config.account_name
                                    );
                                } else {
                                    g.poe2_status_banner = format!(
                                        "Loaded {count} live PoE 2 leagues. Open Settings to sign in."
                                    );
                                }
                            }
                            drop(g);
                            if switched_poe2_league {
                                let _ = handle
                                    .cmd_tx
                                    .send(TrackerCommand::RefreshPoe2Prices { force: false });
                            }
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::FetchPoe2Characters => {
                        let active_token = match oauth_tokens.clone() {
                            None => {
                                let mut g = handle.state.lock();
                                g.poe2_characters_loading = false;
                                g.poe2_status_banner =
                                    "Connect GGG OAuth 2.1 in Settings to load PoE 2 characters."
                                        .to_string();
                                drop(g);
                                handle.request_repaint();
                                continue;
                            }
                            Some(bundle) if bundle.is_access_valid() => bundle.access_token,
                            Some(bundle) if bundle.can_refresh() => {
                                match crate::oauth::refresh_oauth_token(&http_pool, &bundle).await {
                                    Ok(refreshed) => {
                                        let tok = refreshed.access_token.clone();
                                        let _ = save_oauth_tokens(Some(&refreshed));
                                        oauth_tokens = Some(refreshed);
                                        tok
                                    }
                                    Err(err) => {
                                        let mut g = handle.state.lock();
                                        g.oauth_connected = false;
                                        g.poe2_characters_loading = false;
                                        g.oauth_error = Some(format!(
                                            "OAuth token refresh failed: {err:#}"
                                        ));
                                        drop(g);
                                        handle.request_repaint();
                                        continue;
                                    }
                                }
                            }
                            Some(_) => {
                                let mut g = handle.state.lock();
                                g.oauth_connected = false;
                                g.poe2_characters_loading = false;
                                g.oauth_error = Some(
                                    "OAuth access token expired. Sign in again in Settings."
                                        .to_string(),
                                );
                                drop(g);
                                handle.request_repaint();
                                continue;
                            }
                        };

                        {
                            let mut g = handle.state.lock();
                            g.poe2_characters_loading = true;
                            g.oauth_error = None;
                            g.poe2_status_banner =
                                "Fetching PoE 2 profile, leagues, and characters from GGG..."
                                    .to_string();
                        }
                        handle.request_repaint();
                        let tx = handle.cmd_tx.clone();
                        let http_c = http_pool.clone();
                        tokio::spawn(async move {
                            let (prof_res, leagues_res, chars_res) = tokio::join!(
                                fetch_oauth_profile(&http_c, &active_token),
                                fetch_oauth_poe2_account_leagues(&http_c, &active_token),
                                fetch_oauth_poe2_characters(&http_c, &active_token),
                            );
                            let _ = tx.send(TrackerCommand::Poe2AccountDataLoaded {
                                profile: prof_res.map_err(|e| format!("{e:#}")),
                                leagues: leagues_res.map_err(|e| format!("{e:#}")),
                                characters: chars_res.map_err(|e| format!("{e:#}")),
                            });
                        });
                    }
                    TrackerCommand::Poe2AccountDataLoaded {
                        profile,
                        leagues,
                        characters,
                    } => {
                        let mut g = handle.state.lock();
                        g.poe2_characters_loading = false;
                        if let Ok(prof) = profile {
                            let pname = prof.name.trim().to_string();
                            if !pname.is_empty() {
                                g.oauth_account_name = pname.clone();
                                if let Some(ref mut tok) = oauth_tokens {
                                    if tok.account_name != pname || tok.account_uuid != prof.uuid {
                                        tok.account_name = pname.clone();
                                        tok.account_uuid = prof.uuid.clone();
                                        let _ = save_oauth_tokens(Some(tok));
                                    }
                                }
                                if g.config.account_name.trim().is_empty() {
                                    g.config.account_name = pname;
                                }
                            }
                        }
                        if let Ok(acct_leagues) = leagues {
                            g.poe2_account_leagues = acct_leagues;
                        }
                        match characters {
                            Ok(chars) => {
                                let _ = db.replace_poe2_characters(&chars);
                                let total_chars = chars.len();
                                let distinct_leagues: HashSet<String> = chars
                                    .iter()
                                    .map(|c| c.league.to_ascii_lowercase())
                                    .filter(|l| !l.is_empty())
                                    .collect();
                                g.poe2_characters = Arc::new(chars);
                                rebuild_poe2_available_leagues(&mut g);

                                // Auto-select the highest-priority league that actually has PoE 2 characters
                                let mut switched_league = false;
                                let has_in_cur = g.poe2_characters.iter().any(|c| {
                                    c.league.eq_ignore_ascii_case(&g.config.poe2_league)
                                });
                                if !has_in_cur {
                                    if let Some(best_lg) = g.poe2_available_leagues.iter().find(|l| {
                                        g.poe2_characters
                                            .iter()
                                            .any(|c| c.league.eq_ignore_ascii_case(l))
                                    }) {
                                        g.config.poe2_league = best_lg.clone();
                                        g.poe2_goals = Arc::new(
                                            db.load_goals(&poe2_goal_db_league_key(
                                                &g.config.poe2_league,
                                            ))
                                            .unwrap_or_default(),
                                        );
                                        reload_poe2_stash_from_db(&mut g, &db);
                                        switched_league = true;
                                    }
                                }
                                g.config.poe2_character_name = pick_default_poe2_character(
                                    &g.poe2_characters,
                                    &g.config.poe2_league,
                                    &g.config.poe2_character_name,
                                );
                                let _ = save_config(&g.config);
                                g.oauth_error = None;
                                g.poe2_status_banner = if total_chars == 0 {
                                    "OAuth 2.1 connected. No PoE 2 characters found on this account."
                                        .to_string()
                                } else {
                                    format!(
                                        "Loaded {total_chars} PoE 2 characters across {} leagues.",
                                        distinct_leagues.len().max(1)
                                    )
                                };
                                drop(g);
                                if switched_league {
                                    let _ = handle
                                        .cmd_tx
                                        .send(TrackerCommand::RefreshPoe2Prices { force: false });
                                }
                                handle.request_repaint();
                                continue;
                            }
                            Err(err) => {
                                rebuild_poe2_available_leagues(&mut g);
                                g.oauth_error = Some(err);
                                g.poe2_status_banner =
                                    "Could not load PoE 2 characters from GGG.".to_string();
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SelectPoe2League(league) => {
                        let lg = league.trim().to_string();
                        if !lg.is_empty() {
                            let cfg_to_save = {
                                let mut g = handle.state.lock();
                                g.config.poe2_league = lg.clone();
                                g.config.poe2_character_name = pick_default_poe2_character(
                                    &g.poe2_characters,
                                    &lg,
                                    &g.config.poe2_character_name,
                                );
                                g.poe2_goals = Arc::new(
                                    db.load_goals(&poe2_goal_db_league_key(&lg))
                                        .unwrap_or_default(),
                                );
                                reload_poe2_stash_from_db(&mut g, &db);
                                rebuild_poe2_available_leagues(&mut g);
                                g.poe2_status_banner = if g.config.poe2_character_name.is_empty() {
                                    format!("Active PoE 2 league: {lg}.")
                                } else {
                                    format!(
                                        "Active PoE 2 league: {lg} ({}).",
                                        g.config.poe2_character_name
                                    )
                                };
                                g.config.clone()
                            };
                            let _ = save_config(&cfg_to_save);
                            let _ = handle
                                .cmd_tx
                                .send(TrackerCommand::RefreshPoe2Prices { force: false });
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::SelectPoe2Character(name) => {
                        let ch = name.trim().to_string();
                        let mut switched_league = false;
                        if !ch.is_empty() {
                            let cfg_to_save = {
                                let mut g = handle.state.lock();
                                if let Some(found) = g
                                    .poe2_characters
                                    .iter()
                                    .find(|c| c.name.eq_ignore_ascii_case(&ch))
                                    .cloned()
                                {
                                    g.config.poe2_character_name = found.name.clone();
                                    if !found.league.trim().is_empty()
                                        && !found.league.eq_ignore_ascii_case(&g.config.poe2_league)
                                    {
                                        g.config.poe2_league = found.league.clone();
                                        g.poe2_goals = Arc::new(
                                            db.load_goals(&poe2_goal_db_league_key(&found.league))
                                                .unwrap_or_default(),
                                        );
                                        reload_poe2_stash_from_db(&mut g, &db);
                                        switched_league = true;
                                    }
                                    rebuild_poe2_available_leagues(&mut g);
                                    g.poe2_status_banner = format!(
                                        "Active PoE 2 character: {} (Lv. {} {}, {}).",
                                        found.name, found.level, found.class, found.league
                                    );
                                } else {
                                    g.config.poe2_character_name = ch.clone();
                                    g.poe2_status_banner =
                                        format!("Active PoE 2 character: {ch}.");
                                }
                                g.config.clone()
                            };
                            let _ = save_config(&cfg_to_save);
                        }
                        if switched_league {
                            let _ = handle
                                .cmd_tx
                                .send(TrackerCommand::RefreshPoe2Prices { force: false });
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::SavePoe2Settings {
                        account_name,
                        poe2_league,
                        poe2_character_name,
                        poe2_client_log_path,
                    } => {
                        let cfg_to_save = {
                            let mut g = handle.state.lock();
                            let acct = account_name.trim().to_string();
                            if !acct.is_empty() {
                                g.config.account_name = acct;
                            }
                            let lg = poe2_league.trim().to_string();
                            if !lg.is_empty() {
                                g.config.poe2_league = lg;
                            }
                            g.config.poe2_character_name = if poe2_character_name.trim().is_empty()
                            {
                                pick_default_poe2_character(
                                    &g.poe2_characters,
                                    &g.config.poe2_league,
                                    "",
                                )
                            } else {
                                poe2_character_name.trim().to_string()
                            };
                            let prev_p2_log = g.config.poe2_client_log_path.clone();
                            g.config.poe2_client_log_path = poe2_client_log_path.trim().to_string();
                            g.poe2_goals = Arc::new(
                                db.load_goals(&poe2_goal_db_league_key(&g.config.poe2_league))
                                    .unwrap_or_default(),
                            );
                            reload_poe2_stash_from_db(&mut g, &db);
                            if g.config.poe2_client_log_path != prev_p2_log {
                                if let Some(stop) = poe2_watcher_stop.take() {
                                    let _ = stop.send(());
                                }
                                if !g.config.poe2_client_log_path.is_empty() {
                                    poe2_watcher_stop = Some(spawn_client_log_watcher(
                                        PathBuf::from(&g.config.poe2_client_log_path),
                                        poe2_zone_tx.clone(),
                                    ));
                                }
                            }
                            rebuild_poe2_available_leagues(&mut g);
                            g.oauth_error = None;
                            g.poe2_status_banner = format!(
                                "Saved PoE 2 settings (League: {}).",
                                g.config.poe2_league
                            );
                            g.config.clone()
                        };
                        let _ = save_config(&cfg_to_save);
                        let _ = handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPoe2Prices { force: false });
                        handle.request_repaint();
                    }
                    TrackerCommand::RefreshPoe2Prices { force } => {
                        let (req_league, resolved_league, already_loading) = {
                            let g = handle.state.lock();
                            let resolved = resolve_poe2_pricing_league(
                                &g.config.poe2_league,
                                &g.poe2_league_catalog,
                            );
                            (
                                g.config.poe2_league.clone(),
                                resolved,
                                g.poe2_prices_loading,
                            )
                        };
                        if already_loading {
                            continue;
                        }
                        if !force {
                            if let Some(cached) = Poe2PriceTable::load_cached(&resolved_league, 25)
                            {
                                let stale_ids = {
                                    let mut g = handle.state.lock();
                                    g.poe2_status_banner = format!(
                                        "Loaded {} {} PoE 2 prices from cache (1 div = {} ex, {} icons)",
                                        cached.total_entries,
                                        cached.league,
                                        format_poe2_rate(cached.divine_exalted),
                                        cached.icons_by_name.len()
                                    );
                                    g.poe2_prices = Arc::new(cached);
                                    g.poe2_prices_gen = g.poe2_prices_gen.wrapping_add(1);
                                    g.recompute_poe2_valuation();
                                    check_and_fire_poe2_goal_notifications(&mut g, &db);
                                    stale_poe2_goal_ids_for_prices(&g.poe2_goals, &g.poe2_prices)
                                };
                                for gid in stale_ids {
                                    spawn_poe2_goal_details_fetch(&handle, gid, &http_pool);
                                }
                                handle.request_repaint();
                                continue;
                            }
                        }
                        {
                            let mut g = handle.state.lock();
                            g.poe2_prices_loading = true;
                            g.poe2_status_banner = format!(
                                "Fetching poe.ninja/poe2 prices and icons for {resolved_league}..."
                            );
                        }
                        handle.request_repaint();

                        let http_c = http_pool.clone();
                        let tx = handle.cmd_tx.clone();
                        tokio::spawn(async move {
                            let fallback_perm = if resolved_league.to_ascii_lowercase().starts_with("hc ")
                                || resolved_league.to_ascii_lowercase().contains("hardcore")
                            {
                                "Hardcore"
                            } else {
                                "Standard"
                            };
                            let res = match Poe2PriceTable::fetch_live_with_client(
                                &http_c,
                                &resolved_league,
                            )
                            .await
                            {
                                Ok(t) if t.total_entries > 0 => Ok(Box::new(t)),
                                _ if !resolved_league.eq_ignore_ascii_case(fallback_perm) => {
                                    Poe2PriceTable::fetch_live_with_client(&http_c, fallback_perm)
                                        .await
                                        .map(Box::new)
                                        .map_err(|e| format!("{e:#}"))
                                }
                                Ok(t) => Ok(Box::new(t)),
                                Err(e) => Err(format!("{e:#}")),
                            };
                            let _ = tx.send(TrackerCommand::Poe2PricesLoaded {
                                requested_league: req_league,
                                result: res,
                            });
                        });
                    }
                    TrackerCommand::Poe2PricesLoaded {
                        requested_league,
                        result,
                    } => {
                        let stale_ids = {
                            let mut g = handle.state.lock();
                            g.poe2_prices_loading = false;
                            if !requested_league.eq_ignore_ascii_case(&g.config.poe2_league) {
                                Vec::new()
                            } else {
                                match result {
                                    Ok(table_box) => {
                                        let table = *table_box;
                                        if table.total_entries > 0 {
                                            g.poe2_status_banner = if table
                                                .league
                                                .eq_ignore_ascii_case(&requested_league)
                                            {
                                                format!(
                                                    "Synced {} {} PoE 2 prices (1 div = {} ex, {} icons)",
                                                    table.total_entries,
                                                    table.league,
                                                    format_poe2_rate(table.divine_exalted),
                                                    table.icons_by_name.len()
                                                )
                                            } else {
                                                format!(
                                                    "Synced {} {} reference PoE 2 prices for {} (1 div = {} ex)",
                                                    table.total_entries,
                                                    table.league,
                                                    requested_league,
                                                    format_poe2_rate(table.divine_exalted)
                                                )
                                            };
                                            g.poe2_prices = Arc::new(table);
                                            g.poe2_prices_gen = g.poe2_prices_gen.wrapping_add(1);
                                            g.recompute_poe2_valuation();
                                            check_and_fire_poe2_goal_notifications(&mut g, &db);
                                            stale_poe2_goal_ids_for_prices(
                                                &g.poe2_goals,
                                                &g.poe2_prices,
                                            )
                                        } else {
                                            g.poe2_status_banner = format!(
                                                "No poe.ninja/poe2 prices returned for {requested_league}."
                                            );
                                            Vec::new()
                                        }
                                    }
                                    Err(err) => {
                                        g.poe2_status_banner =
                                            format!("poe.ninja/poe2 error: {err}");
                                        Vec::new()
                                    }
                                }
                            }
                        };
                        for gid in stale_ids {
                            spawn_poe2_goal_details_fetch(&handle, gid, &http_pool);
                        }
                        handle.request_repaint();
                    }
                    TrackerCommand::UpdatePoe2CurrencyRatePairs(mut pairs) => {
                        pairs.retain(|p| !p.base.trim().is_empty() && !p.quote.trim().is_empty());
                        pairs.truncate(3);
                        if pairs.is_empty() {
                            pairs = crate::config::default_poe2_currency_rate_pairs();
                        }
                        let mut g = handle.state.lock();
                        g.config.poe2_currency_rate_pairs = pairs;
                        let _ = save_config(&g.config);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::AddPoe2TrackedGoal { name, raw_category } => {
                        let p2_league = handle.state.lock().config.poe2_league.clone();
                        let db_key = poe2_goal_db_league_key(&p2_league);
                        match db.upsert_tracked_goal(&db_key, &name, "", &raw_category) {
                            Ok(id) => {
                                let seed_payload = {
                                    let g = handle.state.lock();
                                    let matched =
                                        g.poe2_prices.by_name.get(&name.trim().to_ascii_lowercase());
                                    let fallback_icon = g
                                        .poe2_prices
                                        .icon_for(&name)
                                        .unwrap_or("")
                                        .to_string();
                                    let last_unit_ex = matched
                                        .map(|e| e.exalted_value)
                                        .filter(|&v| v > 0.0)
                                        .unwrap_or(0.0);
                                    let spark_hist = matched
                                        .map(|e| {
                                            build_history_from_sparkline(
                                                e.exalted_value,
                                                &e.sparkline,
                                            )
                                        })
                                        .unwrap_or_default();
                                    let base_type = matched
                                        .map(|e| e.base_type.clone())
                                        .unwrap_or_default();
                                    let listing_count = matched
                                        .map(|e| {
                                            if e.listing_count > 0 {
                                                e.listing_count
                                            } else {
                                                e.volume_divine
                                                    .round()
                                                    .clamp(0.0, u32::MAX as f64)
                                                    as u32
                                            }
                                        })
                                        .unwrap_or(0);
                                    if !fallback_icon.is_empty()
                                        || !spark_hist.is_empty()
                                        || last_unit_ex > 0.0
                                        || !base_type.is_empty()
                                    {
                                        Some(GoalDetailsPayload {
                                            icon: fallback_icon,
                                            base_type,
                                            level_required: None,
                                            item_class: crate::goals::canonical_item_class(
                                                &raw_category,
                                                None,
                                            ),
                                            properties: Vec::new(),
                                            enchant_mods: Vec::new(),
                                            implicit_mods: Vec::new(),
                                            explicit_mods: Vec::new(),
                                            mutated_mods: Vec::new(),
                                            sec_descr: String::new(),
                                            corrupted: false,
                                            flavour_text: String::new(),
                                            description: String::new(),
                                            tooltip_rev: 0,
                                            listing_count,
                                            last_unit_chaos: last_unit_ex,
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
                                g.poe2_goals = Arc::new(db.load_goals(&db_key).unwrap_or_default());
                                g.poe2_status_banner = format!(
                                    "Added \"{name}\" to PoE 2 goals. Loading poe2db.tw stats..."
                                );
                                drop(g);
                                handle.request_repaint();
                                spawn_poe2_goal_details_fetch(&handle, id, &http_pool);
                            }
                            Err(err) => {
                                handle.state.lock().poe2_status_banner =
                                    format!("Failed tracking PoE 2 goal: {err}");
                                handle.request_repaint();
                            }
                        }
                    }
                    TrackerCommand::RemovePoe2TrackedGoal(id) => {
                        let _ = db.delete_goal(id);
                        let mut g = handle.state.lock();
                        Arc::make_mut(&mut g.poe2_goals).retain(|x| x.id != id);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetPoe2ActiveGoal(id) => {
                        let db_key = poe2_goal_db_league_key(&handle.state.lock().config.poe2_league);
                        let _ = db.set_active_goal(&db_key, id);
                        let mut g = handle.state.lock();
                        let list = Arc::make_mut(&mut g.poe2_goals);
                        for x in list.iter_mut() {
                            x.is_active_goal = x.id == id;
                        }
                        list.sort_by(|a, b| b.is_active_goal.cmp(&a.is_active_goal).then_with(|| b.id.cmp(&a.id)));
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetPoe2GoalQuantity { id, qty } => {
                        let clamped = qty.clamp(1, 9999);
                        let _ = db.set_goal_qty(id, clamped);
                        let mut g = handle.state.lock();
                        if let Some(goal) = Arc::make_mut(&mut g.poe2_goals).iter_mut().find(|x| x.id == id) {
                            goal.target_qty = clamped;
                            goal.notified_reached = false;
                        }
                        check_and_fire_poe2_goal_notifications(&mut g, &db);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::SetPoe2GoalVariant { id, variant } => {
                        let (db_key, goal_name) = {
                            let g = handle.state.lock();
                            let name = g
                                .poe2_goals
                                .iter()
                                .find(|x| x.id == id)
                                .map(|x| x.name.clone())
                                .unwrap_or_default();
                            (poe2_goal_db_league_key(&g.config.poe2_league), name)
                        };
                        let canonical_var = if crate::goals::is_poe2_mageblood_goal(&goal_name) {
                            let slots = crate::goals::parse_poe2_mageblood_slots(&variant);
                            crate::goals::format_poe2_mageblood_variant(&slots)
                        } else {
                            variant.trim().to_string()
                        };
                        let target_id = db.set_goal_variant(id, &canonical_var).unwrap_or(id);
                        {
                            let mut g = handle.state.lock();
                            g.poe2_goals = Arc::new(db.load_goals(&db_key).unwrap_or_default());
                            g.poe2_status_banner = if canonical_var.is_empty() {
                                format!("Cleared {goal_name} affix filters. Refreshing base price...")
                            } else {
                                format!(
                                    "Fetching live Trade 2 listings for {goal_name} ({canonical_var})..."
                                )
                            };
                        }
                        handle.request_repaint();
                        spawn_poe2_goal_details_fetch(&handle, target_id, &http_pool);
                    }
                    TrackerCommand::TogglePoe2GoalNotify(id) => {
                        let next_enabled = {
                            let g = handle.state.lock();
                            let cur = g
                                .poe2_goals
                                .iter()
                                .find(|x| x.id == id)
                                .map(|x| x.notify_on_reach)
                                .unwrap_or(false);
                            !cur
                        };
                        let _ = db.set_goal_notify(id, next_enabled);
                        let mut g = handle.state.lock();
                        let mut goal_name = String::new();
                        if let Some(goal) = Arc::make_mut(&mut g.poe2_goals).iter_mut().find(|x| x.id == id) {
                            goal.notify_on_reach = next_enabled;
                            goal.notified_reached = false;
                            goal_name = goal.name.clone();
                        }
                        if !goal_name.is_empty() {
                            g.poe2_status_banner = if next_enabled {
                                format!(
                                    "PoE 2 goal alert armed for {goal_name} (right-click bell to test)."
                                )
                            } else {
                                format!("PoE 2 goal alert muted for {goal_name}.")
                            };
                        }
                        check_and_fire_poe2_goal_notifications(&mut g, &db);
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::TestPoe2GoalNotification(id) => {
                        let g = handle.state.lock();
                        if let Some(goal) = g.poe2_goals.iter().find(|x| x.id == id) {
                            let div_ex = g.poe2_divine_exalted();
                            let unit_ex = g.poe2_goal_unit_exalted(goal);
                            let target_ex = unit_ex * goal.target_qty.max(1) as f64;
                            let target_str = if div_ex > 0.0 && target_ex >= div_ex {
                                format!("{:.2} div", target_ex / div_ex)
                            } else {
                                format!("{target_ex:.0} ex")
                            };
                            send_goal_reached_notification(
                                &format!("PoE 2 Goal Alert Test: {}", goal.name),
                                &format!("Desktop alert active. Target cost: {target_str}."),
                            );
                        }
                    }
                    TrackerCommand::RefreshPoe2GoalDetails(id) => {
                        spawn_poe2_goal_details_fetch(&handle, id, &http_pool);
                    }
                    TrackerCommand::Poe2GoalDetailsLoaded {
                        id,
                        db_league_key,
                        payload,
                    } => {
                        let _ = db.update_goal_details(id, &payload);
                        let mut g = handle.state.lock();
                        let cur_key = poe2_goal_db_league_key(&g.config.poe2_league);
                        if cur_key == db_league_key {
                            g.poe2_goals = Arc::new(db.load_goals(&cur_key).unwrap_or_default());
                            if let Some(goal) = g.poe2_goals.iter().find(|x| x.id == id) {
                                g.poe2_status_banner = if !goal.variant.trim().is_empty()
                                    && crate::goals::is_poe2_mageblood_goal(&goal.name)
                                {
                                    if goal.listing_count > 0 {
                                        let div_ex = g.poe2_divine_exalted();
                                        let price_s = if div_ex > 0.0 && goal.last_unit_chaos >= div_ex
                                        {
                                            format!("{:.1} div", goal.last_unit_chaos / div_ex)
                                        } else {
                                            format!("{:.0} ex", goal.last_unit_chaos)
                                        };
                                        format!(
                                            "Updated {} ({}): {} ({} live Trade 2 listings)",
                                            goal.name, goal.variant, price_s, goal.listing_count
                                        )
                                    } else {
                                        format!(
                                            "No live Trade 2 listings found for {} ({}); showing base price.",
                                            goal.name, goal.variant
                                        )
                                    }
                                } else {
                                    format!(
                                        "Updated PoE 2 goal details for {} ({} historic points)",
                                        goal.name,
                                        goal.history.len()
                                    )
                                };
                            }
                            check_and_fire_poe2_goal_notifications(&mut g, &db);
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::AcceptScreenshotConsent(typed) => {
                        let mut g = handle.state.lock();
                        match save_screenshot_consent(&typed) {
                            Ok(consent) => {
                                g.screenshot_consent = Some(consent);
                                g.poe2_parse_error = None;
                                // Seed a default Currency tab if the active PoE 2 league has no virtual tabs yet
                                if g.poe2_tabs.is_empty() {
                                    let lg = g.config.poe2_league.clone();
                                    let _ = db.create_poe2_tab(&lg, "Currency", "Currency");
                                    reload_poe2_stash_from_db(&mut g, &db);
                                }
                                g.poe2_status_banner = format!(
                                    "Offline screenshot import enabled (saved {}).",
                                    crate::config::screenshot_consent_path().display()
                                );
                            }
                            Err(err) => {
                                g.poe2_parse_error = Some(format!("{err:#}"));
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::RevokeScreenshotConsent => {
                        let _ = revoke_screenshot_consent();
                        let mut g = handle.state.lock();
                        g.screenshot_consent = None;
                        g.poe2_pending_parse = None;
                        g.poe2_parsing_screenshot = false;
                        g.poe2_parse_error = None;
                        g.poe2_status_banner =
                            "Screenshot import consent revoked and consent file deleted."
                                .to_string();
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::CreatePoe2Tab { name, tab_kind } => {
                        let mut g = handle.state.lock();
                        let lg = g.config.poe2_league.clone();
                        match db.create_poe2_tab(&lg, &name, &tab_kind) {
                            Ok(tab) => {
                                reload_poe2_items_only_from_db(&mut g, &db);
                                g.poe2_status_banner = format!(
                                    "Created PoE 2 virtual tab \"{}\" ({}).",
                                    tab.name, tab.tab_kind
                                );
                            }
                            Err(err) => {
                                g.poe2_parse_error = Some(format!("Failed creating tab: {err:#}"));
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::UpdatePoe2TabMeta {
                        tab_id,
                        name,
                        tab_kind,
                    } => {
                        let mut g = handle.state.lock();
                        if db.update_poe2_tab_meta(&tab_id, &name, &tab_kind).is_ok() {
                            reload_poe2_items_only_from_db(&mut g, &db);
                            g.poe2_status_banner =
                                format!("Updated tab \"{}\" ({}).", name.trim(), tab_kind.trim());
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::TogglePoe2TabIncluded { tab_id, included } => {
                        let mut g = handle.state.lock();
                        if db.set_poe2_tab_included(&tab_id, included).is_ok() {
                            reload_poe2_items_only_from_db(&mut g, &db);
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::DeletePoe2Tab(tab_id) => {
                        let mut g = handle.state.lock();
                        if db.delete_poe2_tab(&tab_id).is_ok() {
                            if g.poe2_pending_parse
                                .as_ref()
                                .is_some_and(|p| p.tab_id == tab_id)
                            {
                                g.poe2_pending_parse = None;
                            }
                            reload_poe2_items_only_from_db(&mut g, &db);
                            g.poe2_status_banner = "Deleted PoE 2 virtual tab.".to_string();
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::ParsePoe2ScreenshotBytes {
                        tab_id,
                        tab_kind,
                        source_label,
                        bytes,
                    } => {
                        let (consent_ok, prices_arc) = {
                            let mut g = handle.state.lock();
                            if g.screenshot_consent.is_none() {
                                g.poe2_parse_error = Some(
                                    "Please accept offline screenshot import consent before importing."
                                        .to_string(),
                                );
                                (false, g.poe2_prices.clone())
                            } else {
                                g.poe2_parsing_screenshot = true;
                                g.poe2_parse_error = None;
                                g.poe2_status_banner = format!(
                                    "Parsing \"{source_label}\" offline against cached PoE 2 icons..."
                                );
                                (true, g.poe2_prices.clone())
                            }
                        };
                        handle.request_repaint();
                        if !consent_ok {
                            continue;
                        }
                        let http_c = http_pool.clone();
                        let tx = handle.cmd_tx.clone();
                        tokio::spawn(async move {
                            // Ensure local icon cache is warm for this specialty tab kind (only fetches missing icons)
                            warm_poe2_icons_for_tab_kind(&http_c, &prices_arc, &tab_kind).await;
                            let res = tokio::task::spawn_blocking(move || {
                                parse_poe2_stash_screenshot_bytes(
                                    &bytes,
                                    &tab_id,
                                    &tab_kind,
                                    &source_label,
                                    &prices_arc,
                                )
                            })
                            .await
                            .map_err(|e| format!("Screenshot worker failed: {e}"))
                            .and_then(|r| r.map_err(|e| format!("{e:#}")))
                            .map(Box::new);
                            let _ = tx.send(TrackerCommand::Poe2ScreenshotParsed(res));
                        });
                    }
                    TrackerCommand::Poe2ScreenshotParsed(res) => {
                        let mut g = handle.state.lock();
                        g.poe2_parsing_screenshot = false;
                        match res {
                            Ok(parsed_box) => {
                                let parsed = *parsed_box;
                                let matched = parsed.slots.len();
                                let detected = parsed.detected_slot_count;
                                let ms = parsed.elapsed_ms;
                                g.poe2_pending_parse = Some(Arc::new(parsed));
                                g.poe2_parse_seq = g.poe2_parse_seq.saturating_add(1);
                                g.poe2_parse_error = None;
                                g.poe2_status_banner = format!(
                                    "Parsed {matched} item(s) across {detected} occupied slot(s) in {ms}ms. Review and click Apply to Tab."
                                );
                            }
                            Err(err) => {
                                g.poe2_parse_error = Some(err.clone());
                                g.poe2_status_banner =
                                    format!("Screenshot parse failed: {err}");
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::DismissPoe2ScreenshotPreview => {
                        let mut g = handle.state.lock();
                        g.poe2_pending_parse = None;
                        g.poe2_parse_error = None;
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::ApplyPoe2ParsedTab {
                        tab_id,
                        items,
                        take_snapshot,
                    } => {
                        let mut g = handle.state.lock();
                        let lg = g.config.poe2_league.clone();
                        match db.replace_poe2_tab_items(&tab_id, &lg, &items) {
                            Ok(()) => {
                                g.poe2_pending_parse = None;
                                g.poe2_parse_error = None;
                                reload_poe2_items_only_from_db(&mut g, &db);
                                if take_snapshot {
                                    let snap_items = build_poe2_snapshot_entries(&g);
                                    let _ = db.insert_poe2_snapshot(
                                        &lg,
                                        g.poe2_total_exalted,
                                        g.poe2_divine_exalted(),
                                        "screenshot",
                                        &snap_items,
                                    );
                                    reload_poe2_snapshots_only_from_db(&mut g, &db);
                                }
                                let tab_name = g
                                    .poe2_tabs
                                    .iter()
                                    .find(|t| t.id == tab_id)
                                    .map(|t| t.name.clone())
                                    .unwrap_or_else(|| "tab".to_string());
                                g.poe2_status_banner = if take_snapshot {
                                    format!(
                                        "Updated \"{tab_name}\" ({} stack(s)) and recorded PoE 2 snapshot.",
                                        items.len()
                                    )
                                } else {
                                    format!(
                                        "Updated \"{tab_name}\" ({} stack(s)).",
                                        items.len()
                                    )
                                };
                            }
                            Err(err) => {
                                g.poe2_parse_error =
                                    Some(format!("Failed saving parsed items: {err:#}"));
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::AddPoe2ManualItem {
                        tab_id,
                        name,
                        quantity,
                    } => {
                        let mut g = handle.state.lock();
                        let lg = g.config.poe2_league.clone();
                        let key = name.trim().to_ascii_lowercase();
                        let (canon_name, cat, icon) =
                            if let Some(e) = g.poe2_prices.by_name.get(&key) {
                                (
                                    e.name.clone(),
                                    e.category.clone(),
                                    g.poe2_prices
                                        .icon_for(&e.name)
                                        .unwrap_or(&e.icon)
                                        .to_string(),
                                )
                            } else {
                                (
                                    name.trim().to_string(),
                                    "Currency".to_string(),
                                    g.poe2_prices
                                        .icon_for(name.trim())
                                        .unwrap_or("")
                                        .to_string(),
                                )
                            };
                        if !canon_name.is_empty() && quantity > 0 {
                            if let Err(err) = db.upsert_poe2_tab_item(
                                &tab_id,
                                &lg,
                                &canon_name,
                                &cat,
                                quantity,
                                &icon,
                            ) {
                                g.poe2_parse_error = Some(format!("Failed adding item: {err:#}"));
                            } else {
                                reload_poe2_items_only_from_db(&mut g, &db);
                                g.poe2_status_banner =
                                    format!("Added {quantity}x {canon_name} to PoE 2 stash.");
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::DeletePoe2Item(item_id) => {
                        let mut g = handle.state.lock();
                        if db.delete_poe2_item(item_id).is_ok() {
                            reload_poe2_items_only_from_db(&mut g, &db);
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::TakePoe2Snapshot => {
                        let mut g = handle.state.lock();
                        let lg = g.config.poe2_league.clone();
                        let snap_items = build_poe2_snapshot_entries(&g);
                        match db.insert_poe2_snapshot(
                            &lg,
                            g.poe2_total_exalted,
                            g.poe2_divine_exalted(),
                            "manual",
                            &snap_items,
                        ) {
                            Ok(_) => {
                                reload_poe2_snapshots_only_from_db(&mut g, &db);
                                let div_ex = g.poe2_divine_exalted();
                                g.poe2_status_banner = format!(
                                    "Recorded PoE 2 snapshot ({:.2} div / {} ex).",
                                    g.poe2_total_exalted / div_ex,
                                    format_grouped_int(g.poe2_total_exalted)
                                );
                            }
                            Err(err) => {
                                g.poe2_parse_error =
                                    Some(format!("Failed recording PoE 2 snapshot: {err:#}"));
                            }
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                    TrackerCommand::DeletePoe2Snapshot(snapshot_id) => {
                        let mut g = handle.state.lock();
                        if db.delete_poe2_snapshot(snapshot_id).is_ok() {
                            reload_poe2_snapshots_only_from_db(&mut g, &db);
                            g.poe2_status_banner = "Deleted PoE 2 snapshot.".to_string();
                        }
                        drop(g);
                        handle.request_repaint();
                    }
                }
            }

            Some(zone_ev) = zone_rx.recv() => {
                // Live zone status readout from Client.txt (economy diffs are tracked cleanly via periodic full Snapshots)
                let mut g = handle.state.lock();
                g.current_zone = zone_ev.zone_name;
                g.in_safe_zone = zone_ev.is_safe_zone;
                drop(g);
                handle.request_repaint();
            }

            Some(p2_zone_ev) = poe2_zone_rx.recv() => {
                let mut g = handle.state.lock();
                g.poe2_current_zone = p2_zone_ev.zone_name;
                g.poe2_in_safe_zone = p2_zone_ev.is_safe_zone;
                drop(g);
                handle.request_repaint();
            }

            _ = auto_stash_tick.tick() => {
                let (snap_interval, price_interval, can_snapshot, can_price) = {
                    let g = handle.state.lock();
                    let idle = !handle.is_stash_sync_running() && g.busy_message.is_none();
                    (
                        g.config.auto_snapshot_mins,
                        g.config.auto_price_refresh_mins,
                        !poesessid.is_empty()
                            && !g.config.account_name.trim().is_empty()
                            && !g.config.tracked_tab_ids.is_empty()
                            && idle,
                        idle,
                    )
                };

                // Lightweight automatic poe.ninja price refresh (default every 5m, zero GGG quota)
                if price_interval > 0 && can_price {
                    mins_since_price_refresh += 1;
                    if mins_since_price_refresh >= price_interval {
                        mins_since_price_refresh = 0;
                        let _ = handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPrices { force: true });
                        let _ = handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPoe2Prices { force: true });
                    } else {
                        let rem = price_interval.saturating_sub(mins_since_price_refresh);
                        handle.state.lock().next_price_refresh_at =
                            Some(Utc::now() + chrono::Duration::minutes(rem as i64));
                    }
                }

                // Automatic full-economy snapshot (default every 30m to stay cleanly inside GGG's 1800s quota)
                if snap_interval > 0 && can_snapshot {
                    mins_since_auto_stash += 1;
                    if mins_since_auto_stash >= snap_interval {
                        mins_since_auto_stash = 0;
                        let _ = handle.cmd_tx.send(TrackerCommand::TakeAutoSnapshot);
                    } else {
                        let rem = snap_interval.saturating_sub(mins_since_auto_stash);
                        handle.state.lock().next_auto_snapshot_at =
                            Some(Utc::now() + chrono::Duration::minutes(rem as i64));
                        handle.request_repaint();
                    }
                }
            }
        }
    }
}

async fn refresh_tracked_stash_flow(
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

fn detect_active_session_anchor(
    snapshots: &[EconomySnapshot],
    now: DateTime<Utc>,
) -> (DateTime<Utc>, f64) {
    let Some(last) = snapshots.last() else {
        return (now, 0.0);
    };
    if now.signed_duration_since(last.timestamp).num_minutes() > 120 {
        return (now, last.total_chaos);
    }
    let mut anchor_idx = snapshots.len() - 1;
    while anchor_idx > 0 {
        let gap_mins = snapshots[anchor_idx]
            .timestamp
            .signed_duration_since(snapshots[anchor_idx - 1].timestamp)
            .num_minutes();
        if gap_mins <= 120 {
            anchor_idx -= 1;
        } else {
            break;
        }
    }
    (
        snapshots[anchor_idx].timestamp,
        snapshots[anchor_idx].total_chaos,
    )
}

fn snapshot_physical_flow_chaos(snap: &EconomySnapshot, prev_total_chaos: f64) -> f64 {
    if !snap.deltas.is_empty() && snap.deltas.len() < 120 {
        snap.deltas.iter().map(|d| d.total_chaos).sum()
    } else if snap.deltas.is_empty() && !snap.price_deltas.is_empty() {
        0.0
    } else {
        let price_shift: f64 = snap.price_deltas.iter().map(|p| p.total_chaos).sum();
        (snap.total_chaos - prev_total_chaos) - price_shift
    }
}

fn accumulate_rolling_hour_interval(
    window_start: DateTime<Utc>,
    a: DateTime<Utc>,
    b: DateTime<Utc>,
    flow_gain: f64,
) -> f64 {
    if b <= window_start {
        return 0.0;
    }
    let dur_secs = b.signed_duration_since(a).num_seconds();
    let weight = if dur_secs <= 0 {
        1.0
    } else {
        let overlap_start = a.max(window_start);
        let overlap_secs = b.signed_duration_since(overlap_start).num_seconds().max(0) as f64;
        (overlap_secs / (dur_secs as f64)).clamp(0.0, 1.0)
    };
    weight * flow_gain
}

fn recompute_session_from_snapshots(g: &mut TrackerState) {
    g.net_worth_history = Arc::new(
        g.snapshots
            .iter()
            .map(EconomySnapshot::to_net_worth_point)
            .collect(),
    );

    let in_session: Vec<&EconomySnapshot> = g
        .snapshots
        .iter()
        .filter(|s| s.timestamp >= g.session_started_at)
        .collect();
    if in_session.is_empty() {
        g.session_profit_chaos = 0.0;
        g.session_elapsed_secs = 0;
        g.hourly_rate_chaos = 0.0;
        return;
    }

    let first = in_session[0];
    let last = *in_session.last().unwrap();
    let has_prior_snapshot = g
        .snapshots
        .iter()
        .any(|s| s.timestamp < g.session_started_at);

    let anchored_to_first = if first.timestamp == g.session_started_at {
        g.session_baseline_chaos = first.total_chaos;
        true
    } else if has_prior_snapshot {
        false
    } else {
        // Original baseline snapshot was deleted (no earlier snapshot exists): re-anchor cleanly
        // to the earliest surviving session snapshot so Session & div/hr update live.
        g.session_started_at = first.timestamp;
        g.session_baseline_chaos = first.total_chaos;
        true
    };

    if anchored_to_first && in_session.len() < 2 {
        g.session_profit_chaos = 0.0;
        g.session_elapsed_secs = 0;
        g.hourly_rate_chaos = 0.0;
        return;
    }

    if anchored_to_first {
        g.session_profit_chaos = last.total_chaos - first.total_chaos;
        g.session_elapsed_secs = last
            .timestamp
            .signed_duration_since(first.timestamp)
            .num_seconds()
            .max(1) as u64;
    } else {
        g.session_profit_chaos = last.total_chaos - g.session_baseline_chaos;
        g.session_elapsed_secs = last
            .timestamp
            .signed_duration_since(g.session_started_at)
            .num_seconds()
            .max(1) as u64;
    }

    // Trailing 60-minute normalized `Item Flow` window (`[last - 60m, last]`):
    // - Sub-hour sessions normalize over a full 1.0-hour unit (preventing +20 div/hr spikes on 3m gaps).
    // - Multi-hour sessions slide smoothly over the trailing 60 minutes, linearly weighting straddling intervals.
    // - Market repricings (`price_deltas`) are excluded so `poe.ninja` swings never inflate farming speed.
    let window_start = (last.timestamp - chrono::Duration::seconds(3600)).max(g.session_started_at);
    let mut window_chaos = 0.0;
    if !anchored_to_first {
        let first_gain = snapshot_physical_flow_chaos(first, g.session_baseline_chaos);
        window_chaos += accumulate_rolling_hour_interval(
            window_start,
            g.session_started_at,
            first.timestamp,
            first_gain,
        );
    }
    for pair in in_session.windows(2) {
        let prev = pair[0];
        let curr = pair[1];
        let gain = snapshot_physical_flow_chaos(curr, prev.total_chaos);
        window_chaos +=
            accumulate_rolling_hour_interval(window_start, prev.timestamp, curr.timestamp, gain);
    }
    g.hourly_rate_chaos = window_chaos.max(0.0);
}

fn fallback_raw_category(item: &NormalizedItem) -> &'static str {
    match item.frame_type {
        6 => "Div Card",
        3 => "Unique",
        4 => "Skill Gem",
        5 => "Currency",
        _ => "Item",
    }
}

/// Collects all active filtered / clamped / quarantined API price anomalies on currently held
/// stash items (`>= 1 Divine` total avoided inflation) so the saved snapshot preserves a transparent
/// audit trail under `Snapshots -> Price Changes -> Filtered Spikes`.
pub(crate) fn collect_snapshot_filtered_spikes<T: std::borrow::Borrow<NormalizedItem>>(
    raw_stash_items: &[T],
    prices: &PriceTable,
    guards: &HashMap<String, PriceSpikeGuardRow>,
    divine_chaos: f64,
) -> Vec<SnapshotFilteredSpike> {
    struct AggRow {
        label: String,
        category: String,
        qty: u32,
        applied_unit: f64,
        raw_api_unit: Option<f64>,
        action_kind: &'static str,
        reason: String,
        icon: String,
    }

    let min_avoided = divine_chaos.max(20.0);
    let mut map: HashMap<String, AggRow> = HashMap::new();

    for raw_item in raw_stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let Some(m) = prices.price_item(item) else {
            continue;
        };
        let (key, label) = raw_baseline_identity_and_label(item);

        // 1. Deterministic 3:1 vendor or Divination Card turn-in clamp
        let mut hit: Option<(f64, f64, &'static str, String)> = prices
            .inspect_item_clamp(item, m.unit_chaos)
            .map(|(raw_c, kind, note)| (raw_c, m.unit_chaos, kind, note));

        // 2. Quarantined (`pending`) or user-clamped (`rejected`) spike guard
        if hit.is_none() {
            if let Some(gr) = guards.get(&key) {
                if (gr.decision == "pending" || gr.decision == "rejected")
                    && m.unit_chaos > gr.safe_unit_chaos + 1.0
                {
                    let (kind, note) = if gr.decision == "pending" {
                        (
                            "quarantined",
                            "Held at historic price pending 7-day graph confirmation".to_string(),
                        )
                    } else {
                        (
                            "rejected",
                            "Excluded speculative API spike (kept historic price)".to_string(),
                        )
                    };
                    hit = Some((m.unit_chaos, gr.safe_unit_chaos.max(0.0), kind, note));
                }
            }
        }

        if let Some((raw_u, safe_u, kind, reason)) = hit {
            if guards
                .get(&key)
                .is_some_and(|gr| gr.decision == "confirmed" && gr.safe_unit_chaos >= raw_u * 0.9)
            {
                continue;
            }
            map.entry(key)
                .and_modify(|e| {
                    e.qty = e.qty.saturating_add(item.stack_size);
                    if e.icon.is_empty() && !item.icon.is_empty() {
                        e.icon = item.icon.clone();
                    }
                })
                .or_insert_with(|| AggRow {
                    label,
                    category: m.category,
                    qty: item.stack_size,
                    applied_unit: safe_u,
                    raw_api_unit: Some(raw_u),
                    action_kind: kind,
                    reason,
                    icon: item.icon.clone(),
                });
        }
    }

    let mut out: Vec<SnapshotFilteredSpike> = map
        .into_values()
        .filter_map(|r| {
            let raw_u = r.raw_api_unit?;
            let avoided = (raw_u - r.applied_unit).max(0.0) * (r.qty as f64);
            if avoided < min_avoided {
                return None;
            }
            Some(SnapshotFilteredSpike {
                name: r.label,
                category: r.category,
                quantity: r.qty,
                raw_unit_chaos: raw_u,
                safe_unit_chaos: r.applied_unit,
                avoided_chaos: avoided,
                action_kind: r.action_kind.to_string(),
                reason: r.reason,
                icon: r.icon,
            })
        })
        .collect();
    out.sort_by(|a, b| b.avoided_chaos.total_cmp(&a.avoided_chaos));
    out
}

/// Mutates a character item, skill gem, or Viscera estimate row by `item_id` across
/// `character_unique_estimates`, `character_gem_estimates`, and `character_viscera_estimates`,
/// optionally re-sorting gem estimates when modified.
fn mutate_character_estimate_row<T>(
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

fn spawn_batch_character_estimates(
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

/// Detects legacy baseline keys predating v2 variant-discriminated raw keys (`v2|...`).
fn is_legacy_baseline(map: &HashMap<String, BaselineStack>) -> bool {
    !map.is_empty() && map.keys().any(|k| !k.starts_with("v2|"))
}

fn raw_baseline_identity_and_label(item: &NormalizedItem) -> (String, String) {
    let name_lower = item.display_name.to_ascii_lowercase();
    let mut key = format!("v2|{name_lower}|ft{}", item.frame_type);
    let mut label = item.display_name.clone();

    if item.frame_type == 4 {
        let lvl = item.gem_level.unwrap_or(1);
        let qual = item.gem_quality.unwrap_or(0);
        let corr = if item.corrupted { "c" } else { "" };
        key.push_str(&format!("|{lvl}/{qual}{corr}"));
        if let Some(imp) = item.tooltip.implicit_mods.first() {
            if !imp.trim().is_empty() {
                key.push_str(&format!("|{}", imp.trim().to_ascii_lowercase()));
            }
        }
        if lvl > 1 || qual > 0 || item.corrupted {
            label = format!("{} ({lvl}/{qual}{corr})", item.display_name);
        }
    } else if matches!(item.frame_type, 3 | 9 | 10) {
        let link_tag = if item.links >= 6 {
            "6l"
        } else if item.links == 5 {
            "5l"
        } else {
            "0l"
        };
        let flasks = item.flask_count_hint.unwrap_or(0);
        let voices =
            crate::trade_pricing::extract_voices_passive_count(&item.tooltip.explicit_mods)
                .unwrap_or(0);
        key.push_str(&format!(
            "|{}|{link_tag}|f{flasks}|v{voices}",
            item.base_type.to_ascii_lowercase()
        ));
    } else if item.frame_type == 15 {
        if let Some(imp) = item.tooltip.implicit_mods.first() {
            key.push('|');
            key.push_str(&crate::pricing::normalize_poe_mod_template(imp));
        }
    } else if item.is_map() {
        key.push_str(&format!(
            "|t{}|{}",
            item.map_tier.unwrap_or(0),
            item.map_hint.as_deref().unwrap_or("").to_ascii_lowercase()
        ));
    }

    (key, label)
}

/// Builds a price-independent canonical economy baseline directly from raw SQLite `stash_items`
/// across the checked tabs (never filtered by `min_item_chaos` or transient `poe.ninja` delistings),
/// discriminated by physical item variant dimensions (gem level/quality/corrupted, unique links/flasks/
/// Voices passives/base, map tier/influence, Viscera implicit).
#[cfg(test)]
pub fn build_raw_economy_baseline(
    raw_stash_items: &[NormalizedItem],
    prices: &PriceTable,
) -> HashMap<String, BaselineStack> {
    build_raw_economy_baseline_guarded(raw_stash_items, prices, &HashMap::new())
}

/// Guard-aware economy baseline builder: substitutes `guard.safe_unit_chaos` whenever an item
/// is quarantined (`pending`) or user-clamped (`rejected`), ensuring neither `Item Flow` (`Divine/hr`)
/// nor `Price Changes` nor `snapshot_baseline_items` ever records an unconfirmed spike.
pub fn build_raw_economy_baseline_guarded<T: std::borrow::Borrow<NormalizedItem>>(
    raw_stash_items: &[T],
    prices: &PriceTable,
    guards: &HashMap<String, PriceSpikeGuardRow>,
) -> HashMap<String, BaselineStack> {
    let mut map: HashMap<String, BaselineStack> = HashMap::new();
    for raw_item in raw_stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let (key, label) = raw_baseline_identity_and_label(item);
        let (category, mut unit_chaos) = match prices.price_item(item) {
            Some(m) => (m.category, m.unit_chaos),
            None => (fallback_raw_category(item).to_string(), 0.0),
        };
        if let Some(gr) = guards.get(&key) {
            if gr.decision == "pending" || gr.decision == "rejected" {
                unit_chaos = gr.safe_unit_chaos.max(0.0);
            } else if gr.decision == "confirmed"
                && gr.safe_unit_chaos > unit_chaos
                && prices.inspect_item_clamp(item, unit_chaos).is_some()
            {
                unit_chaos = gr.safe_unit_chaos;
            }
        }
        map.entry(key)
            .and_modify(|e| {
                e.quantity = e.quantity.saturating_add(item.stack_size);
                if e.icon.is_empty() && !item.icon.is_empty() {
                    e.icon = item.icon.clone();
                }
                if unit_chaos > 0.0 || e.unit_chaos > unit_chaos {
                    e.unit_chaos = unit_chaos;
                    e.category = category.clone();
                }
            })
            .or_insert_with(|| BaselineStack {
                name: label,
                category,
                quantity: item.stack_size,
                unit_chaos,
                icon: item.icon.clone(),
            });
    }
    map
}

/// Aggregates canonical full-economy stacks (excluding temporary Backpack items to prevent
/// stash-to-bag transfer double-counting) into a compact `(name|category) -> BaselineStack` map.
#[cfg(test)]
pub fn build_economy_baseline(items: &[PricedItemRow]) -> HashMap<String, BaselineStack> {
    let mut map: HashMap<String, BaselineStack> = HashMap::new();
    for row in items {
        if row.source_tab == "Backpack" {
            continue;
        }
        let key = format!("{}|{}", row.name.to_ascii_lowercase(), row.category);
        map.entry(key)
            .and_modify(|e| {
                e.quantity = e.quantity.saturating_add(row.quantity);
                if e.icon.is_empty() && !row.icon.is_empty() {
                    e.icon = row.icon.clone();
                }
                if row.unit_chaos > 0.0 {
                    e.unit_chaos = row.unit_chaos;
                }
            })
            .or_insert_with(|| BaselineStack {
                name: row.name.clone(),
                category: row.category.clone(),
                quantity: row.quantity,
                unit_chaos: row.unit_chaos,
                icon: row.icon.clone(),
            });
    }
    map
}

/// Computes exact signed per-item economy deltas (`curr - prev`) across the full stash:
/// - Positive quantities: gained/farmed/bought items since the previous snapshot.
/// - Negative quantities: spent/consumed/sold items since the previous snapshot.
///
/// Capped to top 120 largest changes by absolute Chaos value so SQLite stays compact.
pub fn diff_economy_snapshots(
    prev: &HashMap<String, BaselineStack>,
    curr: &HashMap<String, BaselineStack>,
    min_item_chaos: f64,
) -> Vec<SnapshotItemDelta> {
    let mut all_keys: HashSet<&str> = HashSet::new();
    for k in prev.keys() {
        all_keys.insert(k.as_str());
    }
    for k in curr.keys() {
        all_keys.insert(k.as_str());
    }

    let threshold = min_item_chaos.max(0.1);
    let mut deltas = Vec::new();
    for key in all_keys {
        let p = prev.get(key);
        let c = curr.get(key);
        let pq = p.map(|x| x.quantity).unwrap_or(0) as i64;
        let cq = c.map(|x| x.quantity).unwrap_or(0) as i64;
        let dq = cq - pq;
        if dq == 0 {
            continue;
        }
        let (name, category, unit_chaos, icon) = match (c, p) {
            (Some(cs), Some(ps)) => (
                cs.name.clone(),
                cs.category.clone(),
                if cs.unit_chaos > 0.0 {
                    cs.unit_chaos
                } else {
                    ps.unit_chaos
                },
                if !cs.icon.is_empty() {
                    cs.icon.clone()
                } else {
                    ps.icon.clone()
                },
            ),
            (Some(cs), None) => (
                cs.name.clone(),
                cs.category.clone(),
                cs.unit_chaos,
                cs.icon.clone(),
            ),
            (None, Some(ps)) => (
                ps.name.clone(),
                ps.category.clone(),
                ps.unit_chaos,
                ps.icon.clone(),
            ),
            (None, None) => continue,
        };
        let total_chaos = unit_chaos * (dq as f64);
        if total_chaos.abs() < threshold {
            continue;
        }
        deltas.push(SnapshotItemDelta {
            name,
            category,
            quantity: dq.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            unit_chaos,
            total_chaos,
            icon,
        });
    }

    deltas.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
    });
    deltas.truncate(120);
    deltas
}

/// Computes exact per-item market price shifts on held stacks (`q0 * (p1 - p0)`) so
/// `Item Flow + Price Changes` reconciles cleanly against total snapshot net worth delta.
pub fn diff_economy_price_changes(
    prev: &HashMap<String, BaselineStack>,
    curr: &HashMap<String, BaselineStack>,
    min_item_chaos: f64,
) -> Vec<SnapshotPriceDelta> {
    let threshold = min_item_chaos.max(0.5);
    let mut shifts = Vec::new();
    for (key, p) in prev {
        if p.quantity == 0 {
            continue;
        }
        let Some(c) = curr.get(key) else {
            continue;
        };
        let unit_diff = c.unit_chaos - p.unit_chaos;
        if !unit_diff.is_finite() || unit_diff.abs() < 0.01 {
            continue;
        }
        let total_chaos = unit_diff * (p.quantity as f64);
        if !total_chaos.is_finite() || total_chaos.abs() < threshold {
            continue;
        }
        shifts.push(SnapshotPriceDelta {
            name: c.name.clone(),
            category: if !c.category.is_empty() {
                c.category.clone()
            } else {
                p.category.clone()
            },
            quantity: p.quantity,
            prev_unit_chaos: p.unit_chaos,
            curr_unit_chaos: c.unit_chaos,
            total_chaos,
            icon: if !c.icon.is_empty() {
                c.icon.clone()
            } else {
                p.icon.clone()
            },
        });
    }
    shifts.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
    });
    shifts.truncate(120);
    shifts
}

fn compute_item_variant_label(item: &NormalizedItem, matched: &PricedMatch) -> String {
    if item.frame_type == 4 {
        let lvl = item.gem_level.unwrap_or(1);
        let qual = item.gem_quality.unwrap_or(0);
        let corr = if item.corrupted { "c" } else { "" };
        if let Some(ref imbued) = matched.variant_hint {
            if !imbued.is_empty() {
                return format!("{lvl}/{qual}{corr} ({imbued})");
            }
        }
        return format!("{lvl}/{qual}{corr}");
    }
    if item.frame_type == 15 || matched.category == "Viscera" {
        if !item.tooltip.implicit_mods.is_empty() {
            return item.tooltip.implicit_mods.join(" / ");
        }
        if let Some(ref hint) = matched.variant_hint {
            return hint.clone();
        }
        return String::new();
    }
    if matches!(item.frame_type, 3 | 9) {
        if let Some(flasks) = item.flask_count_hint {
            return format!("{flasks} Flasks");
        }
        if item.links >= 5 {
            return format!("{}L", item.links);
        }
    }
    String::new()
}

const SPIKE_MIN_STACK_DIVINES: f64 = 2.0;
const SPIKE_HISTORIC_MULTIPLIER: f64 = 8.0;
const SPIKE_SPARSE_GRAPH_MAX_DAYS: usize = 2;
const SPIKE_MATURE_LEAGUE_MIN_DAYS: usize = 4;

/// Evaluates all currently held stash items against historic safe unit baselines and 7-day
/// `poe.ninja` graph liquidity, quarantining sudden spikes (`>= 2 Divines` stack jump AND
/// (`>= 8x` historic unit price OR `<= 2` active 7d graph days in a mature league)) until confirmed.
fn sync_price_spike_guards_for_stash<T: std::borrow::Borrow<NormalizedItem>>(
    g: &mut TrackerState,
    stash_items: &[T],
    prev_baseline: Option<&HashMap<String, BaselineStack>>,
) -> Vec<PriceSpikeGuardRow> {
    if g.prices.total_entries == 0 {
        return Vec::new();
    }
    let div_rate = g.divine_chaos().max(1.0);
    let min_jump_chaos = SPIKE_MIN_STACK_DIVINES * div_rate;
    let league_horizon = g.prices.league_graph_horizon();

    struct StashAgg {
        display_name: String,
        variant_label: String,
        icon: String,
        qty: u32,
        matched: PricedMatch,
        clamp_hit: Option<(f64, &'static str, String)>,
    }

    let mut by_key: HashMap<String, StashAgg> = HashMap::new();
    for raw_item in stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let nm_lc = item.display_name.trim().to_ascii_lowercase();
        if nm_lc == "chaos orb" || nm_lc == "divine orb" {
            continue;
        }
        let Some(m) = g.prices.price_item(item) else {
            continue;
        }
        ;
        if !m.unit_chaos.is_finite() || m.unit_chaos <= 0.0 {
            continue;
        }
        let clamp_hit = g.prices.inspect_item_clamp(item, m.unit_chaos);
        let (key, _) = raw_baseline_identity_and_label(item);
        let variant_label = compute_item_variant_label(item, &m);
        by_key
            .entry(key)
            .and_modify(|e| {
                e.qty = e.qty.saturating_add(item.stack_size);
                if e.icon.is_empty() && !item.icon.is_empty() {
                    e.icon = item.icon.clone();
                }
                if e.clamp_hit.is_none() && clamp_hit.is_some() {
                    e.clamp_hit = clamp_hit.clone();
                }
            })
            .or_insert_with(|| StashAgg {
                display_name: item.display_name.clone(),
                variant_label,
                icon: item.icon.clone(),
                qty: item.stack_size,
                matched: m,
                clamp_hit,
            });
    }

    let now = Utc::now();
    let mut dirty_rows: Vec<PriceSpikeGuardRow> = Vec::new();
    let mut pending_list: Vec<PendingPriceSpike> = Vec::new();
    let mut badge_map: HashMap<String, ItemSpikeBadge> = HashMap::new();

    for (item_key, agg) in by_key {
        let clamped_spike = agg.clamp_hit.as_ref().and_then(|(raw_c, _kind, note)| {
            let avoided = (*raw_c - agg.matched.unit_chaos).max(0.0) * (agg.qty as f64);
            (avoided >= div_rate.max(20.0)).then_some((*raw_c, agg.matched.unit_chaos, note.clone()))
        });
        let live_c = clamped_spike
            .as_ref()
            .map(|(raw_c, _, _)| *raw_c)
            .unwrap_or(agg.matched.unit_chaos);
        let active_days = if !agg.matched.graph_slots.is_empty() {
            agg.matched
                .graph_slots
                .iter()
                .filter(|s| s.is_some())
                .count()
        } else {
            agg.matched.sparkline.len()
        };
        let is_sparse_graph = league_horizon >= SPIKE_MATURE_LEAGUE_MIN_DAYS
            && active_days <= SPIKE_SPARSE_GRAPH_MAX_DAYS;

        let existing = g.price_spike_guards.get(&item_key);
        let historic_safe_c = if let Some((_, safe_cap_c, _)) = clamped_spike {
            safe_cap_c.max(0.0)
        } else if let Some(gr) = existing {
            gr.safe_unit_chaos.max(0.0)
        } else if let Some(pb) = prev_baseline.and_then(|b| b.get(&item_key)) {
            if is_sparse_graph && pb.unit_chaos * (agg.qty as f64) >= min_jump_chaos {
                0.0
            } else {
                pb.unit_chaos.max(0.0)
            }
        } else if is_sparse_graph {
            0.0
        } else if let Some(pct) = agg
            .matched
            .change_7d_pct
            .filter(|&p| p >= (SPIKE_HISTORIC_MULTIPLIER - 1.0) * 100.0)
        {
            (live_c / (1.0 + pct / 100.0)).max(0.01)
        } else {
            live_c
        };

        let stack_jump = (live_c - historic_safe_c).max(0.0) * (agg.qty as f64);
        let is_8x_jump = if historic_safe_c > 0.0 {
            live_c >= historic_safe_c * SPIKE_HISTORIC_MULTIPLIER
        } else {
            live_c > 0.0
        };
        let triggers_spike = clamped_spike.is_some()
            || (stack_jump >= min_jump_chaos && (is_8x_jump || is_sparse_graph));

        let prev_decision = existing.map(|r| r.decision.as_str()).unwrap_or("none");
        let prev_decided_c = existing.map(|r| r.decided_chaos).unwrap_or(0.0);

        let (new_safe_c, new_decision, new_decided_c) = if !triggers_spike {
            (live_c, "none", 0.0)
        } else if prev_decision == "confirmed"
            && prev_decided_c > 0.0
            && live_c < prev_decided_c * SPIKE_HISTORIC_MULTIPLIER
        {
            (live_c, "confirmed", prev_decided_c.max(live_c))
        } else if prev_decision == "rejected" {
            badge_map.insert(
                spike_badge_lookup_key(
                    &agg.display_name,
                    &agg.matched.category,
                    &agg.variant_label,
                ),
                ItemSpikeBadge {
                    item_key: item_key.clone(),
                    is_pending: false,
                    historic_unit_chaos: historic_safe_c,
                    spiked_unit_chaos: live_c,
                    stack_jump_chaos: stack_jump,
                },
            );
            (historic_safe_c, "rejected", live_c)
        } else {
            let reason_summary = if let Some((_, _, ref cap_note)) = clamped_spike {
                cap_note.clone()
            } else if is_sparse_graph && historic_safe_c <= 0.0 {
                format!("Low liquidity ({active_days}/7 days traded on poe.ninja)")
            } else if is_sparse_graph && is_8x_jump {
                format!(
                    "{:.0}× jump + low liquidity ({active_days}/7 days traded)",
                    live_c / historic_safe_c.max(0.01)
                )
            } else if is_8x_jump {
                format!(
                    "{:.1}× jump over historic price",
                    live_c / historic_safe_c.max(0.01)
                )
            } else {
                format!("Low liquidity ({active_days}/7 days traded on poe.ninja)")
            };
            let slots = if !agg.matched.graph_slots.is_empty() {
                agg.matched.graph_slots.clone()
            } else {
                agg.matched.sparkline.iter().copied().map(Some).collect()
            };
            pending_list.push(PendingPriceSpike {
                item_key: item_key.clone(),
                name: agg.display_name.clone(),
                variant_label: agg.variant_label.clone(),
                category: agg.matched.category.clone(),
                icon: agg.icon.clone(),
                quantity: agg.qty,
                historic_unit_chaos: historic_safe_c,
                spiked_unit_chaos: live_c,
                stack_jump_chaos: stack_jump,
                graph_slots: slots,
                change_7d_pct: agg.matched.change_7d_pct,
                active_trade_days: active_days,
                reason_summary,
            });
            badge_map.insert(
                spike_badge_lookup_key(
                    &agg.display_name,
                    &agg.matched.category,
                    &agg.variant_label,
                ),
                ItemSpikeBadge {
                    item_key: item_key.clone(),
                    is_pending: true,
                    historic_unit_chaos: historic_safe_c,
                    spiked_unit_chaos: live_c,
                    stack_jump_chaos: stack_jump,
                },
            );
            (historic_safe_c, "pending", live_c)
        };

        let changed = match existing {
            Some(gr) => {
                (gr.safe_unit_chaos - new_safe_c).abs() > 1e-4
                    || gr.decision != new_decision
                    || (gr.decided_chaos - new_decided_c).abs() > 1e-4
            }
            None => true,
        };
        if changed {
            dirty_rows.push(PriceSpikeGuardRow {
                item_key,
                item_name: agg.display_name,
                category: agg.matched.category,
                safe_unit_chaos: new_safe_c,
                decision: new_decision.to_string(),
                decided_chaos: new_decided_c,
                updated_at: now,
            });
        }
    }

    if !dirty_rows.is_empty() {
        let guards_map = Arc::make_mut(&mut g.price_spike_guards);
        for row in &dirty_rows {
            guards_map.insert(row.item_key.clone(), row.clone());
        }
    }

    pending_list.sort_by(|a, b| {
        b.stack_jump_chaos
            .total_cmp(&a.stack_jump_chaos)
            .then_with(|| a.name.cmp(&b.name))
    });
    g.pending_price_spikes = Arc::new(pending_list);
    g.active_spike_badges = Arc::new(badge_map);
    dirty_rows
}

fn recompute_valuation<T: std::borrow::Borrow<NormalizedItem>>(
    g: &mut TrackerState,
    stash_items: &[T],
) {
    let min_c = g.config.min_item_chaos.max(0.0);

    let mut grouped: HashMap<(String, String, String, String, String), PricedItemRow> =
        HashMap::new();
    let mut stash_chaos = 0.0f64;
    let mut cat_totals: HashMap<String, f64> = HashMap::new();

    for raw_item in stash_items {
        let item = raw_item.borrow();
        if crate::poe_api::is_ignored_scroll_item(item) {
            continue;
        }
        let Some(m) = g.prices.price_item(item) else {
            continue;
        };
        let (item_key, _) = raw_baseline_identity_and_label(item);
        let (effective_unit_chaos, is_guarded_spike) = match g.price_spike_guards.get(&item_key) {
            Some(gr) if gr.decision == "pending" || gr.decision == "rejected" => {
                (gr.safe_unit_chaos.max(0.0), true)
            }
            Some(gr)
                if gr.decision == "confirmed"
                    && gr.safe_unit_chaos > m.unit_chaos
                    && g.prices.inspect_item_clamp(item, m.unit_chaos).is_some() =>
            {
                (gr.safe_unit_chaos, false)
            }
            _ => (m.unit_chaos, false),
        };
        let row_chaos = effective_unit_chaos * (item.stack_size as f64);
        // Keep quarantined / clamped rows visible in the Stash table even when their historic floor
        // is `0.0c` (< `min_item_chaos`) so their `SPIKE ?` / `CLAMPED` badge remains accessible!
        if row_chaos < min_c && !is_guarded_spike {
            continue;
        }
        stash_chaos += row_chaos;
        if row_chaos > 0.0 {
            *cat_totals.entry(m.category.clone()).or_insert(0.0) += row_chaos;
        }

        let variant_label = compute_item_variant_label(item, &m);
        let key = (
            item.display_name.clone(),
            item.source_tab.clone(),
            item.tab_id.clone(),
            m.category.clone(),
            variant_label.clone(),
        );
        let entry = grouped.entry(key).or_insert_with(|| PricedItemRow {
            name: item.display_name.clone(),
            base_type: item.base_type.clone(),
            category: m.category.clone(),
            source_tab: item.source_tab.clone(),
            tab_id: item.tab_id.clone(),
            quantity: 0,
            unit_chaos: effective_unit_chaos,
            total_chaos: 0.0,
            change_7d_pct: m.change_7d_pct,
            sparkline: m.sparkline,
            frame_type: item.frame_type,
            links: item.links,
            ilvl: item.ilvl,
            corrupted: item.corrupted,
            identified: item.identified,
            gem_level: item.gem_level,
            gem_quality: item.gem_quality,
            map_tier: item.map_tier,
            map_hint: item.map_hint.clone(),
            variant_label,
            icon: item.icon.clone(),
            tooltip: item.tooltip.clone(),
        });
        if entry.icon.is_empty() && !item.icon.is_empty() {
            entry.icon = item.icon.clone();
        }
        if entry.tooltip.is_empty() && !item.tooltip.is_empty() {
            entry.tooltip = item.tooltip.clone();
        }
        entry.quantity = entry.quantity.saturating_add(item.stack_size);
        entry.total_chaos += row_chaos;
    }

    let mut rows: Vec<PricedItemRow> = grouped.into_values().collect();
    rows.sort_by(|a, b| b.total_chaos.total_cmp(&a.total_chaos));

    let mut cats: Vec<(String, f64)> = cat_totals.into_iter().collect();
    cats.sort_by(|a, b| b.1.total_cmp(&a.1));

    g.stash_chaos = stash_chaos;
    g.backpack_chaos = 0.0;
    g.total_chaos = stash_chaos;
    g.character_item_count = 0;
    g.items = Arc::new(rows);
    g.items_gen = g.items_gen.wrapping_add(1);
    g.category_totals = Arc::new(cats);
}

fn set_busy(handle: &TrackerHandle, msg: Option<String>) {
    handle.state.lock().busy_message = msg;
    handle.request_repaint();
}

fn set_sync_status(handle: &TrackerHandle, msg: Option<String>, progress: Option<SyncProgress>) {
    let mut g = handle.state.lock();
    g.busy_message = msg;
    g.sync_progress = progress;
    drop(g);
    handle.request_repaint();
}

fn spawn_goal_details_fetch(handle: &TrackerHandle, goal_id: i64, http_pool: &reqwest::Client) {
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
        let price_league = if is_private_league(&goal.league)
            && g.prices.league.eq_ignore_ascii_case(&goal.league)
            && g.prices.total_entries > 0
        {
            goal.league.clone()
        } else {
            resolve_pricing_league(&goal.league, &g.league_catalog)
        };
        (
            price_league,
            goal.name.clone(),
            goal.variant.clone(),
            goal.raw_category.clone(),
            fallback_entry,
            fallback_icon,
            g.divine_chaos(),
        )
    };

    let tx = handle.cmd_tx.clone();
    let client = http_pool.clone();
    tokio::spawn(async move {
        if let Ok(mut payload) = crate::goals::fetch_goal_item_details_with_client(
            &client,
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

/// Identifies PoE 2 goals whose persisted tooltip/history are stale or scaled against an older
/// or cross-league Divine/Exalted ratio so chart points always agree with live Goal Tracking.
fn stale_poe2_goal_ids_for_prices(goals: &[TrackedGoal], prices: &Poe2PriceTable) -> Vec<i64> {
    let mut out = Vec::new();
    for g in goals {
        if crate::goals::goal_needs_refresh(g) {
            out.push(g.id);
            continue;
        }
        if prices.total_entries > 0
            && prices.divine_exalted > 0.0
            && g.variant.trim().is_empty()
        {
            if let Some(entry) = prices.by_name.get(&g.name.trim().to_ascii_lowercase()) {
                if entry.exalted_value > 0.0 {
                    let hist_last = g.history.last().map(|p| p.chaos_value).unwrap_or(0.0);
                    let hist_drift = hist_last > 0.0
                        && ((hist_last - entry.exalted_value).abs() / entry.exalted_value) > 0.08;
                    let unit_drift = g.last_unit_chaos > 0.0
                        && ((g.last_unit_chaos - entry.exalted_value).abs() / entry.exalted_value)
                            > 0.08;
                    if hist_drift || unit_drift {
                        out.push(g.id);
                    }
                }
            }
        }
    }
    out
}

fn spawn_poe2_goal_details_fetch(
    handle: &TrackerHandle,
    goal_id: i64,
    http_pool: &reqwest::Client,
) {
    let (
        db_league_key,
        price_league,
        name,
        variant,
        raw_cat,
        api_type,
        details_id,
        scout_league,
        scout_item_id,
        scout_exalted_scale,
        fallback_base_type,
        fallback_listing_count,
        fallback_exalted,
        divine_exalted,
        divine_chaos,
        mirror_divine,
        fallback_icon,
        fallback_sparkline,
    ) = {
        let g = handle.state.lock();
        let Some(goal) = g.poe2_goals.iter().find(|x| x.id == goal_id) else {
            return;
        };
        let resolved_league =
            resolve_poe2_pricing_league(&g.config.poe2_league, &g.poe2_league_catalog);
        // Never hydrate a goal using an empty or mismatched league's price table while a fresh
        // league price sync is in flight (`Poe2PricesLoaded` will automatically hydrate once ready).
        if g.poe2_prices_loading
            && (g.poe2_prices.total_entries == 0
                || !g.poe2_prices.league.eq_ignore_ascii_case(&resolved_league))
        {
            return;
        }
        let db_league_key = poe2_goal_db_league_key(&g.config.poe2_league);
        let entry = g.lookup_poe2_goal_price(goal);
        let api_type = entry
            .map(|e| e.api_type.clone())
            .unwrap_or_else(|| "Currency".to_string());
        let details_id = entry.map(|e| e.details_id.clone()).unwrap_or_default();
        let scout_item_id = entry.and_then(|e| e.scout_item_id);
        let fallback_base_type = entry
            .map(|e| e.base_type.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| goal.base_type.clone());
        let fallback_listing_count = entry
            .map(|e| e.listing_count)
            .filter(|&c| c > 0)
            .unwrap_or(goal.listing_count);
        let fallback_exalted = entry
            .map(|e| e.exalted_value)
            .filter(|&v| v > 0.0)
            .unwrap_or(goal.last_unit_chaos);
        let fallback_icon = g
            .poe2_prices
            .icon_for(&goal.name)
            .unwrap_or(&goal.icon)
            .to_string();
        let fallback_sparkline = entry.map(|e| e.sparkline.clone()).unwrap_or_default();
        let price_league =
            if !g.poe2_prices.league.trim().is_empty() && g.poe2_prices.total_entries > 0 {
                g.poe2_prices.league.clone()
            } else {
                resolved_league
            };
        let divine_exalted = g.poe2_divine_exalted();
        let divine_chaos = g.poe2_prices.divine_chaos;
        let mirror_divine = g
            .poe2_prices
            .divine_value_of("Mirror of Kalandra")
            .unwrap_or(0.0);
        let scout_league = g.poe2_prices.scout_league.clone();
        let scout_div = g.poe2_prices.scout_divine_exalted;
        let scout_exalted_scale = if scout_league.eq_ignore_ascii_case(&price_league)
            || scout_div <= 0.0
            || divine_exalted <= 0.0
        {
            1.0
        } else {
            divine_exalted / scout_div
        };
        (
            db_league_key,
            price_league,
            goal.name.clone(),
            goal.variant.clone(),
            goal.raw_category.clone(),
            api_type,
            details_id,
            scout_league,
            scout_item_id,
            scout_exalted_scale,
            fallback_base_type,
            fallback_listing_count,
            fallback_exalted,
            divine_exalted,
            divine_chaos,
            mirror_divine,
            fallback_icon,
            fallback_sparkline,
        )
    };

    let tx = handle.cmd_tx.clone();
    let client = http_pool.clone();
    let trade_search_limiter = handle.trade_search_limiter.clone();
    let trade_fetch_limiter = handle.trade_fetch_limiter.clone();
    tokio::spawn(async move {
        let payload = crate::goals::fetch_poe2_goal_item_details_with_client(
            &client,
            &trade_search_limiter,
            &trade_fetch_limiter,
            &price_league,
            &name,
            &variant,
            &raw_cat,
            &api_type,
            &details_id,
            &scout_league,
            scout_item_id,
            scout_exalted_scale,
            &fallback_base_type,
            fallback_listing_count,
            fallback_exalted,
            divine_exalted,
            divine_chaos,
            mirror_divine,
            &fallback_icon,
            &fallback_sparkline,
        )
        .await;
        let _ = tx.send(TrackerCommand::Poe2GoalDetailsLoaded {
            id: goal_id,
            db_league_key,
            payload,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn economy_snapshot_diff_computes_exact_gains_spends_and_ignores_backpack() {
        let make_row = |name: &str, cat: &str, tab: &str, qty: u32, unit: f64| PricedItemRow {
            name: name.into(),
            base_type: name.into(),
            category: cat.into(),
            source_tab: tab.into(),
            tab_id: tab.into(),
            quantity: qty,
            unit_chaos: unit,
            total_chaos: unit * qty as f64,
            change_7d_pct: None,
            sparkline: Vec::new(),
            frame_type: 5,
            links: 0,
            ilvl: 0,
            corrupted: false,
            identified: true,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            variant_label: String::new(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };

        let before_rows = vec![
            make_row("Divine Orb", "Currency", "Currency", 10, 190.0),
            make_row("Chaos Orb", "Currency", "Currency", 200, 1.0),
            make_row("Vaal Orb", "Currency", "Currency", 50, 2.0),
            // Backpack items must be excluded from snapshot baseline to avoid double-counting
            make_row("Divine Orb", "Currency", "Backpack", 5, 190.0),
        ];
        let after_rows = vec![
            make_row("Divine Orb", "Currency", "Currency", 12, 190.0),
            make_row("Chaos Orb", "Currency", "Currency", 240, 1.0),
            make_row("Vaal Orb", "Currency", "Currency", 45, 2.0),
            make_row("Faceted Fossil", "Delve", "Delve", 2, 215.0),
            make_row("Divine Orb", "Currency", "Backpack", 1, 190.0),
        ];

        let prev = build_economy_baseline(&before_rows);
        let curr = build_economy_baseline(&after_rows);
        assert_eq!(prev["divine orb|Currency"].quantity, 10);
        assert_eq!(curr["divine orb|Currency"].quantity, 12);

        let deltas = diff_economy_snapshots(&prev, &curr, 1.0);
        assert_eq!(deltas.len(), 4);
        assert_eq!(deltas[0].name, "Faceted Fossil");
        assert_eq!(deltas[0].quantity, 2);
        assert_eq!(deltas[1].name, "Divine Orb");
        assert_eq!(deltas[1].quantity, 2);
        assert_eq!(deltas[2].name, "Chaos Orb");
        assert_eq!(deltas[2].quantity, 40);
        assert_eq!(deltas[3].name, "Vaal Orb");
        assert_eq!(deltas[3].quantity, -5);
        assert!((deltas[3].total_chaos - (-10.0)).abs() < 0.01);
        let net: f64 = deltas.iter().map(|d| d.total_chaos).sum();
        assert!((net - (430.0 + 380.0 + 40.0 - 10.0)).abs() < 0.01);

        // Verify withdrawing currency from stash into backpack never double-counts global net worth
        let mut prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "divine orb".into(),
            vec![PriceEntry {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 190.0,
                change_7d_pct: Some(5.0),
                sparkline: vec![0.0; 7],
            }],
        );
        let make_item = |name: &str, qty: u32, inv: &str, tab: &str| NormalizedItem {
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
            map_hint: None,
            flask_count_hint: None,
            inventory_id: inv.into(),
            source_tab: tab.into(),
            tab_id: tab.into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };
        let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
        st.prices = Arc::new(prices);
        let stash = vec![make_item("Divine Orb", 10, "", "Currency")];
        recompute_valuation(&mut st, &stash);
        assert!((st.stash_chaos - 1900.0).abs() < 0.01);
        assert_eq!(st.backpack_chaos, 0.0);
        assert!((st.total_chaos - 1900.0).abs() < 0.01);
    }

    #[test]
    fn session_recomputes_live_across_snapshot_add_delete_and_reset() {
        let now = Utc::now();
        let mk = |id: i64, mins_ago: i64, total: f64| EconomySnapshot {
            id,
            timestamp: now - chrono::Duration::minutes(mins_ago),
            duration_secs: 600,
            total_chaos: total,
            delta_chaos: 0.0,
            divine_chaos: 190.0,
            stash_chaos: total,
            backpack_chaos: 0.0,
            item_count: 10,
            trigger_kind: "manual".into(),
            archive_tier: 0,
            flow_count: 0,
            price_count: 0,
            deltas: Vec::new(),
            price_deltas: Vec::new(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            gear_events: Vec::new(),
        };

        let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
        Arc::make_mut(&mut st.prices).divine_chaos = 190.0;
        st.snapshots = Arc::new(vec![
            mk(1, 90, 1000.0),
            mk(2, 60, 1380.0),
            mk(3, 30, 1570.0),
        ]);

        // Auto-detected play session anchors at snapshot 1 (90m ago -> 30m ago = 1h span, +570c = +3 div/hr)
        let (anchor_ts, anchor_base) = detect_active_session_anchor(&st.snapshots, now);
        st.session_started_at = anchor_ts;
        st.session_baseline_chaos = anchor_base;
        recompute_session_from_snapshots(&mut st);
        assert!((st.session_profit_chaos - 570.0).abs() < 0.01);
        assert_eq!(st.session_elapsed_secs, 3600);
        assert!((st.session_div_per_hour() - 3.0).abs() < 0.01);

        // Adding a new snapshot immediately updates Session profit & div/hr in lockstep
        Arc::make_mut(&mut st.snapshots).push(mk(4, 0, 1950.0));
        recompute_session_from_snapshots(&mut st);
        assert!((st.session_profit_chaos - 950.0).abs() < 0.01);
        assert_eq!(st.session_elapsed_secs, 5400);

        // Deleting the oldest snapshot re-anchors cleanly to snapshot 2 (1380 -> 1950 = +570c / 1h = 3 div/hr)
        Arc::make_mut(&mut st.snapshots).remove(0);
        recompute_session_from_snapshots(&mut st);
        assert!((st.session_profit_chaos - 570.0).abs() < 0.01);
        assert_eq!(st.session_elapsed_secs, 3600);

        // Reset Session zeroes profit & elapsed until a new snapshot arrives
        st.session_started_at = now + chrono::Duration::seconds(1);
        st.session_baseline_chaos = 1950.0;
        recompute_session_from_snapshots(&mut st);
        assert_eq!(st.session_profit_chaos, 0.0);
        assert_eq!(st.session_elapsed_secs, 0);
        assert_eq!(st.session_div_per_hour(), 0.0);
    }

    #[test]
    fn hourly_rate_normalizes_short_snapshots_slides_60m_and_ignores_price_swings() {
        let now = Utc::now();
        let mk_snap = |id: i64,
                       mins_ago: i64,
                       total_chaos: f64,
                       delta_chaos: f64,
                       flow: Vec<SnapshotItemDelta>,
                       prices: Vec<SnapshotPriceDelta>| EconomySnapshot {
            id,
            timestamp: now - chrono::Duration::minutes(mins_ago),
            duration_secs: 0,
            total_chaos,
            delta_chaos,
            divine_chaos: 190.0,
            stash_chaos: total_chaos,
            backpack_chaos: 0.0,
            item_count: 10,
            trigger_kind: "manual".into(),
            archive_tier: 0,
            flow_count: flow.len(),
            price_count: prices.len(),
            deltas: flow,
            price_deltas: prices,
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            gear_events: Vec::new(),
        };

        let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
        Arc::make_mut(&mut st.prices).divine_chaos = 190.0;

        // 1. Short 3-minute snapshot (+190c = +1 div): normalized over 1h -> 1.00 div/hr (NEVER +20.00 div/hr!)
        st.snapshots = Arc::new(vec![
            mk_snap(1, 3, 1000.0, 0.0, Vec::new(), Vec::new()),
            mk_snap(
                2,
                0,
                1190.0,
                190.0,
                vec![SnapshotItemDelta {
                    name: "Divine Orb".into(),
                    category: "Currency".into(),
                    quantity: 1,
                    unit_chaos: 190.0,
                    total_chaos: 190.0,
                    icon: String::new(),
                }],
                Vec::new(),
            ),
        ]);
        st.session_started_at = st.snapshots[0].timestamp;
        st.session_baseline_chaos = 1000.0;
        recompute_session_from_snapshots(&mut st);
        assert!(
            (st.session_div_per_hour() - 1.0).abs() < 0.01,
            "3-minute +1 div drop must normalize to 1.00 div/hr, got {}",
            st.session_div_per_hour()
        );

        // 2. Market repricing (+1900c price_deltas with zero physical item flow) -> 0.00 div/hr!
        st.snapshots = Arc::new(vec![
            mk_snap(1, 20, 1000.0, 0.0, Vec::new(), Vec::new()),
            mk_snap(
                2,
                0,
                2900.0,
                1900.0,
                Vec::new(),
                vec![SnapshotPriceDelta {
                    name: "Mageblood".into(),
                    category: "Unique".into(),
                    quantity: 1,
                    prev_unit_chaos: 1000.0,
                    curr_unit_chaos: 2900.0,
                    total_chaos: 1900.0,
                    icon: String::new(),
                }],
            ),
        ]);
        st.session_started_at = st.snapshots[0].timestamp;
        st.session_baseline_chaos = 1000.0;
        recompute_session_from_snapshots(&mut st);
        assert_eq!(
            st.session_div_per_hour(),
            0.0,
            "Held-item poe.ninja price swings must not inflate div/hr"
        );

        // 3. Sliding 60-minute window: [90m -> 45m] +380c (+2 div), [45m -> 0m] +570c (+3 div)
        // Trailing 60m [60m -> 0m] captures (15/45)*2 div + 3 div = 3.6667 div/hr!
        st.snapshots = Arc::new(vec![
            mk_snap(1, 90, 1000.0, 0.0, Vec::new(), Vec::new()),
            mk_snap(2, 45, 1380.0, 380.0, Vec::new(), Vec::new()),
            mk_snap(3, 0, 1950.0, 570.0, Vec::new(), Vec::new()),
        ]);
        st.session_started_at = st.snapshots[0].timestamp;
        st.session_baseline_chaos = 1000.0;
        recompute_session_from_snapshots(&mut st);
        assert!(
            (st.session_div_per_hour() - (11.0 / 3.0)).abs() < 0.02,
            "Expected ~3.67 div/hr over trailing 60m window, got {}",
            st.session_div_per_hour()
        );
    }

    #[test]
    fn raw_economy_baseline_ignores_poe_ninja_delisting_and_threshold_dips() {
        let mk_raw = |name: &str, qty: u32, frame_type: u8, tab: &str| NormalizedItem {
            id: format!("{name}-{tab}"),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: qty,
            frame_type,
            ilvl: 0,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: tab.into(),
            tab_id: tab.into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };

        let mut prev_prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        for (name, cat, chaos) in [
            ("Loyalty", "DivinationCard", 1.94),
            ("The Master Artisan", "DivinationCard", 2.90),
            ("Chaos Orb", "Currency", 1.0),
            ("Divine Orb", "Currency", 190.0),
        ] {
            prev_prices.by_name.insert(
                name.to_ascii_lowercase(),
                vec![PriceEntry {
                    name: name.into(),
                    category: cat.into(),
                    variant: String::new(),
                    chaos,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                }],
            );
        }

        // Next price tick: poe.ninja drops low-volume `Loyalty` completely, and `The Master Artisan`
        // dips to 0.33c (below min_item_chaos = 1.0c). Neither card stack was touched in stash!
        let mut curr_prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        for (name, cat, chaos) in [
            ("The Master Artisan", "DivinationCard", 0.33),
            ("Chaos Orb", "Currency", 1.0),
            ("Divine Orb", "Currency", 190.0),
        ] {
            curr_prices.by_name.insert(
                name.to_ascii_lowercase(),
                vec![PriceEntry {
                    name: name.into(),
                    category: cat.into(),
                    variant: String::new(),
                    chaos,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                }],
            );
        }

        let prev_raw = vec![
            mk_raw("Loyalty", 8, 6, "Cards"),
            mk_raw("The Master Artisan", 1, 6, "Cards"),
            mk_raw("Chaos Orb", 100, 5, "Currency"),
            mk_raw("Divine Orb", 5, 5, "Currency"),
        ];
        // User farmed +41 Chaos and spent -1 Divine; untouched Divination Cards remain 8 & 1!
        let curr_raw = vec![
            mk_raw("Loyalty", 8, 6, "Cards"),
            mk_raw("The Master Artisan", 1, 6, "Cards"),
            mk_raw("Chaos Orb", 141, 5, "Currency"),
            mk_raw("Divine Orb", 4, 5, "Currency"),
        ];

        let prev_base = build_raw_economy_baseline(&prev_raw, &prev_prices);
        let curr_base = build_raw_economy_baseline(&curr_raw, &curr_prices);
        let deltas = diff_economy_snapshots(&prev_base, &curr_base, 1.0);

        assert!(
            !deltas.iter().any(|d| d.name == "Loyalty" || d.name == "The Master Artisan"),
            "Untouched Divination Cards must NEVER show up as lost when delisted or below threshold; got: {:?}",
            deltas
        );
        assert_eq!(deltas.len(), 2);
        assert_eq!(deltas[0].name, "Chaos Orb");
        assert_eq!(deltas[0].quantity, 41);
        assert_eq!(deltas[1].name, "Divine Orb");
        assert_eq!(deltas[1].quantity, -1);

        // Verify pure price shift on held items produces exact Price Changes with zero Item Flow
        let mut price_before = prev_base.clone();
        let mut price_after = prev_base.clone();
        price_before
            .get_mut("v2|divine orb|ft5")
            .unwrap()
            .unit_chaos = 190.9;
        price_after.get_mut("v2|divine orb|ft5").unwrap().unit_chaos = 190.5;
        price_before.get_mut("v2|divine orb|ft5").unwrap().quantity = 100;
        price_after.get_mut("v2|divine orb|ft5").unwrap().quantity = 100;
        assert!(diff_economy_snapshots(&price_before, &price_after, 1.0).is_empty());
        let p_changes = diff_economy_price_changes(&price_before, &price_after, 1.0);
        assert_eq!(p_changes.len(), 1);
        assert_eq!(p_changes[0].name, "Divine Orb");
        assert_eq!(p_changes[0].quantity, 100);
        assert!((p_changes[0].total_chaos - (-40.0)).abs() < 0.01);

        // Selling a Lv 1 Enlighten while still holding a Lv 4 Enlighten must report -30c Item Flow (never -2850c!)
        let mut gem_prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        gem_prices.by_name.insert(
            "enlighten support".into(),
            vec![
                PriceEntry {
                    name: "Enlighten Support".into(),
                    category: "SkillGem".into(),
                    variant: "4".into(),
                    chaos: 2850.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
                PriceEntry {
                    name: "Enlighten Support".into(),
                    category: "SkillGem".into(),
                    variant: "1".into(),
                    chaos: 30.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
            ],
        );
        let mut lv4 = mk_raw("Enlighten Support", 1, 4, "Gems");
        lv4.gem_level = Some(4);
        lv4.corrupted = true;
        let mut lv1 = mk_raw("Enlighten Support", 1, 4, "Gems");
        lv1.gem_level = Some(1);
        let before_gems = build_raw_economy_baseline(&[lv4.clone(), lv1], &gem_prices);
        let after_gems = build_raw_economy_baseline(&[lv4], &gem_prices);
        let gem_flow = diff_economy_snapshots(&before_gems, &after_gems, 1.0);
        assert_eq!(gem_flow.len(), 1);
        assert_eq!(gem_flow[0].quantity, -1);
        assert!((gem_flow[0].total_chaos - (-30.0)).abs() < 0.01);
        assert!(diff_economy_price_changes(&before_gems, &after_gems, 1.0).is_empty());
    }

    #[test]
    fn recompute_valuation_separates_gem_qualities_and_viscera_implicit_mods() {
        let handle = TrackerHandle::dummy_for_test();
        let mut g = handle.state.lock().clone();
        g.config.min_item_chaos = 1.0;
        Arc::make_mut(&mut g.prices).by_name.insert(
            "penance brand of dissipation".into(),
            vec![
                PriceEntry {
                    name: "Penance Brand of Dissipation".into(),
                    category: "SkillGem".into(),
                    variant: "20/20".into(),
                    chaos: 190.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
                PriceEntry {
                    name: "Penance Brand of Dissipation".into(),
                    category: "SkillGem".into(),
                    variant: "1/20".into(),
                    chaos: 30.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
                PriceEntry {
                    name: "Penance Brand of Dissipation".into(),
                    category: "SkillGem".into(),
                    variant: "1".into(),
                    chaos: 8.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
            ],
        );
        Arc::make_mut(&mut g.prices).by_name.insert(
            "greater gemling torso".into(),
            vec![
                PriceEntry {
                    name: "Greater Gemling Torso".into(),
                    category: "Viscera".into(),
                    variant: "#% increased Energy Shield from Equipped Body Armour".into(),
                    chaos: 1905.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
                PriceEntry {
                    name: "Greater Gemling Torso".into(),
                    category: "Viscera".into(),
                    variant: "#% increased Evasion Rating from Equipped Body Armour".into(),
                    chaos: 4.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
            ],
        );

        let mk_item = |name: &str,
                       frame_type: u8,
                       lvl: Option<u8>,
                       qual: Option<u8>,
                       corr: bool,
                       imps: Vec<&str>,
                       tab: &str| NormalizedItem {
            id: "x".into(),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: 1,
            frame_type,
            ilvl: 82,
            corrupted: corr,
            identified: true,
            links: 0,
            gem_level: lvl,
            gem_quality: qual,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: tab.into(),
            tab_id: tab.into(),
            icon: String::new(),
            tooltip: ItemTooltipData {
                implicit_mods: imps.into_iter().map(str::to_string).collect(),
                ..Default::default()
            },
        };

        let items = vec![
            mk_item(
                "Penance Brand of Dissipation",
                4,
                Some(20),
                Some(20),
                false,
                vec![],
                "Gems",
            ),
            mk_item(
                "Penance Brand of Dissipation",
                4,
                Some(19),
                Some(20),
                true,
                vec![],
                "Gems",
            ),
            mk_item(
                "Penance Brand of Dissipation",
                4,
                Some(1),
                None,
                false,
                vec![],
                "Gems",
            ),
            mk_item(
                "Greater Gemling Torso",
                15,
                None,
                None,
                false,
                vec!["18% increased Energy Shield from Equipped Body Armour"],
                "Viscera",
            ),
            mk_item(
                "Greater Gemling Torso",
                15,
                None,
                None,
                false,
                vec!["16% increased Evasion Rating from Equipped Body Armour"],
                "Viscera",
            ),
        ];

        recompute_valuation(&mut g, &items);
        assert_eq!(
            g.items.len(),
            5,
            "distinct gem qualities and Viscera mods must stay separate"
        );
        assert_eq!(g.items[0].name, "Greater Gemling Torso");
        assert_eq!(g.items[0].unit_chaos, 1905.0);
        assert_eq!(
            g.items[0].variant_label,
            "18% increased Energy Shield from Equipped Body Armour"
        );
        assert_eq!(g.items[0].effective_item_class(), 15);

        let gem_variants: Vec<(&str, f64)> = g
            .items
            .iter()
            .filter(|r| r.category == "Skill Gem")
            .map(|r| (r.variant_label.as_str(), r.unit_chaos))
            .collect();
        assert_eq!(
            gem_variants,
            vec![("20/20", 190.0), ("19/20c", 30.0), ("1/0", 8.0)]
        );
    }

    #[test]
    fn price_spike_quarantine_gates_net_worth_div_hr_and_snapshots_until_confirmed() {
        let mut prices = PriceTable {
            divine_chaos: 200.0,
            total_entries: 100,
            ..PriceTable::default()
        };
        // Mature 7-day league currency horizon
        prices.by_name.insert(
            "divine orb".into(),
            vec![PriceEntry {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 200.0,
                change_7d_pct: Some(15.0),
                sparkline: vec![0.0, 2.0, 5.0, 7.0, 10.0, 12.0, 15.0],
            }],
        );
        // 1. Genuine high-value chase item (7/7 active trade days, +25% 7d change) -> NEVER quarantined!
        prices.by_name.insert(
            "the apothecary".into(),
            vec![PriceEntry {
                name: "The Apothecary".into(),
                category: "DivinationCard".into(),
                variant: String::new(),
                chaos: 12_000.0,
                change_7d_pct: Some(25.0),
                sparkline: vec![0.0, 4.0, 8.0, 11.0, 15.0, 20.0, 25.0],
            }],
        );
        // 2. Illiquid 1-point Faustus wash-trade spike (1/7 active days, 74,000c = 370 div)
        prices.by_name.insert(
            "deafening essence of scorn".into(),
            vec![PriceEntry {
                name: "Deafening Essence of Scorn".into(),
                category: "Essence".into(),
                variant: String::new(),
                chaos: 74_000.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0],
            }],
        );
        prices.graph_slots.insert(
            "Essence\x1fdeafening essence of scorn\x1f".into(),
            vec![None, None, None, None, None, None, Some(0.0)],
        );
        // 3. 15x overnight jump on a held stack (historic 3.0c -> 45.0c across 20x Scarabs = +840c = +4.2 div)
        prices.by_name.insert(
            "containment scarab".into(),
            vec![PriceEntry {
                name: "Containment Scarab".into(),
                category: "Scarab".into(),
                variant: String::new(),
                chaos: 45.0,
                change_7d_pct: Some(1400.0),
                sparkline: vec![0.0, 10.0, 45.0, 120.0, 380.0, 810.0, 1400.0],
            }],
        );

        let mk_stack = |id: &str, name: &str, qty: u32, ft: u8| NormalizedItem {
            id: id.into(),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: qty,
            frame_type: ft,
            ilvl: 0,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Currency".into(),
            tab_id: "t1".into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };

        let apoth = mk_stack("a1", "The Apothecary", 1, 6);
        let scorn_prev = mk_stack("e1", "Deafening Essence of Scorn", 1, 5);
        let scorn_looted = mk_stack("e1", "Deafening Essence of Scorn", 2, 5); // +1 looted!
        let scarab = mk_stack("s1", "Containment Scarab", 20, 5);

        let mut prev_base = HashMap::new();
        let (scorn_key, scorn_lbl) = raw_baseline_identity_and_label(&scorn_prev);
        let (scarab_key, scarab_lbl) = raw_baseline_identity_and_label(&scarab);
        prev_base.insert(
            scorn_key.clone(),
            BaselineStack {
                name: scorn_lbl,
                category: "Essence".into(),
                quantity: 1,
                unit_chaos: 4.0,
                icon: String::new(),
            },
        );
        prev_base.insert(
            scarab_key.clone(),
            BaselineStack {
                name: scarab_lbl,
                category: "Scarab".into(),
                quantity: 20,
                unit_chaos: 3.0,
                icon: String::new(),
            },
        );

        let handle = TrackerHandle::dummy_for_test();
        let mut g = handle.state.lock().clone();
        g.prices = Arc::new(prices);
        g.config.min_item_chaos = 1.0;

        let stash = vec![apoth.clone(), scorn_looted, scarab];
        let _ = sync_price_spike_guards_for_stash(&mut g, &stash, Some(&prev_base));
        recompute_valuation(&mut g, &stash);

        // The Apothecary (12,000c) is liquid & organic -> counted immediately; BOTH spikes are quarantined!
        assert_eq!(g.pending_price_spikes.len(), 2);
        assert_eq!(g.pending_price_spikes[0].name, "Deafening Essence of Scorn");
        assert_eq!(g.pending_price_spikes[1].name, "Containment Scarab");

        // Total Net Worth = 12,000 (Apothecary) + 2 * 4.0 (historic Scorn) + 20 * 3.0 (historic Scarab) = 12,068c (ZERO 74,000c leak!)
        assert!(
            (g.total_chaos - 12_068.0).abs() < 0.01,
            "Unconfirmed spikes must NOT inflate Total Net Worth; got {}",
            g.total_chaos
        );

        // Snapshot baseline & Item Flow (`Divine/hr`) ALSO use guarded historic prices:
        // Looting +1 Scorn records +4.0c (NOT +74,000c!), and Price Changes records 0 fake shift!
        let curr_base =
            build_raw_economy_baseline_guarded(&stash, &g.prices, &g.price_spike_guards);
        let flow = diff_economy_snapshots(&prev_base, &curr_base, 1.0);
        let price_shifts = diff_economy_price_changes(&prev_base, &curr_base, 1.0);
        assert!(
            price_shifts.is_empty(),
            "Quarantined items must record ZERO price_deltas before confirmation; got {:?}",
            price_shifts
        );
        let scorn_flow = flow
            .iter()
            .find(|d| d.name == "Deafening Essence of Scorn")
            .expect("+1 looted essence still tracked at historic price");
        assert!(
            (scorn_flow.total_chaos - 4.0).abs() < 0.01,
            "Looted quarantined item must value at historic 4.0c (never +74,000c in Divine/hr!); got {}",
            scorn_flow.total_chaos
        );

        // Simulate user clicking `Confirm Organic` on Containment Scarab (45.0c) and `Keep Historic` on Scorn (74,000c)
        {
            let map = Arc::make_mut(&mut g.price_spike_guards);
            map.get_mut(&scarab_key).unwrap().decision = "confirmed".into();
            map.get_mut(&scarab_key).unwrap().safe_unit_chaos = 45.0;
            map.get_mut(&scarab_key).unwrap().decided_chaos = 45.0;
            map.get_mut(&scorn_key).unwrap().decision = "rejected".into();
        }
        let _ = sync_price_spike_guards_for_stash(&mut g, &stash, Some(&prev_base));
        recompute_valuation(&mut g, &stash);

        // Pending review banner is now completely empty (zero repeat nagging!)
        assert!(g.pending_price_spikes.is_empty());
        // Net Worth now includes confirmed Scarabs (20 * 45 = 900c) while keeping rejected Scorn at historic (2 * 4 = 8c)!
        assert!((g.total_chaos - 12_908.0).abs() < 0.01);
        let scorn_row = g
            .items
            .iter()
            .find(|r| r.name == "Deafening Essence of Scorn")
            .unwrap();
        let badge = g
            .spike_badge_for_row(scorn_row)
            .expect("Rejected spike shows CLAMPED badge on Stash row");
        assert!(!badge.is_pending);
    }

    #[test]
    fn collect_snapshot_filtered_spikes_records_vendor_card_quarantined_and_rejected_anomalies() {
        let mut prices = PriceTable {
            divine_chaos: 200.0,
            total_entries: 10,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "divine orb".into(),
            vec![PriceEntry {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 200.0,
                change_7d_pct: Some(5.0),
                sparkline: vec![0.0; 7],
            }],
        );
        prices.by_name.insert(
            "orb of fusing".into(),
            vec![PriceEntry {
                name: "Orb of Fusing".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 0.25,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
            }],
        );
        prices.by_name.insert(
            "lucky connections".into(),
            vec![PriceEntry {
                name: "Lucky Connections".into(),
                category: "DivinationCard".into(),
                variant: String::new(),
                chaos: 20_000.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0],
            }],
        );
        prices.by_name.insert(
            "wailing essence of loathing".into(),
            vec![PriceEntry {
                name: "Wailing Essence of Loathing".into(),
                category: "Essence".into(),
                variant: String::new(),
                chaos: 0.33,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0],
            }],
        );
        prices.vendor_clamps.insert(
            "wailing essence of loathing".into(),
            (
                74_000.0,
                "Capped via 3:1 Essence vendor upgrade rule against Deafening Essence of Loathing"
                    .into(),
            ),
        );
        prices.by_name.insert(
            "deafening essence of scorn".into(),
            vec![PriceEntry {
                name: "Deafening Essence of Scorn".into(),
                category: "Essence".into(),
                variant: String::new(),
                chaos: 50_000.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0],
            }],
        );

        let mk_item = |id: &str, name: &str, qty: u32, frame_type: u8, tab: &str| NormalizedItem {
            id: id.into(),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: qty,
            frame_type,
            ilvl: 0,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: tab.into(),
            tab_id: tab.into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };

        let mut lucky = mk_item("lc1", "Lucky Connections", 5, 6, "Div");
        lucky.tooltip.properties = vec!["Stack Size: 5/7".into()];
        lucky.tooltip.card_reward_raw = vec!["<currencyitem>{20x Orb of Fusing}".into()];

        let wailing = mk_item("we1", "Wailing Essence of Loathing", 1, 5, "Essence");
        let scorn = mk_item("de1", "Deafening Essence of Scorn", 2, 5, "Essence");

        let (scorn_key, _) = raw_baseline_identity_and_label(&scorn);
        let mut guards = HashMap::new();
        guards.insert(
            scorn_key.clone(),
            crate::db::PriceSpikeGuardRow {
                item_key: scorn_key,
                item_name: "Deafening Essence of Scorn".into(),
                category: "Essence".into(),
                safe_unit_chaos: 4.0,
                decision: "pending".into(),
                decided_chaos: 0.0,
                updated_at: Utc::now(),
            },
        );

        let spikes =
            collect_snapshot_filtered_spikes(&[lucky, wailing, scorn], &prices, &guards, 200.0);
        assert_eq!(
            spikes.len(),
            3,
            "Expected 3 filtered spikes, got {spikes:?}"
        );
        assert!(spikes
            .iter()
            .any(|s| s.name == "Lucky Connections" && s.action_kind == "card_cap"));
        assert!(spikes
            .iter()
            .any(|s| s.name == "Wailing Essence of Loathing" && s.action_kind == "vendor_cap"));
        assert!(spikes
            .iter()
            .any(|s| s.name == "Deafening Essence of Scorn" && s.action_kind == "quarantined"));
    }

    #[test]
    fn per_character_equipment_cache_restores_gear_gems_and_trade_prices_across_switches() {
        let db = WealthDb::open_in_memory().unwrap();
        let rolls = UniqueRollIndex::default();

        let char_a_json = r#"{
            "character": {"name": "DweatideBrand", "league": "Covens", "class": "Elementalist", "level": 97},
            "items": [
                {
                    "id": "mb_a",
                    "name": "Mageblood",
                    "typeLine": "Heavy Belt",
                    "baseType": "Heavy Belt",
                    "frameType": 3,
                    "ilvl": 85,
                    "w": 2,
                    "h": 1,
                    "inventoryId": "Belt",
                    "explicitMods": ["Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"]
                },
                {
                    "id": "helm_a",
                    "name": "Grim Brow",
                    "typeLine": "Lich's Circlet",
                    "baseType": "Lich's Circlet",
                    "frameType": 2,
                    "ilvl": 86,
                    "w": 2,
                    "h": 2,
                    "inventoryId": "Helm",
                    "sockets": [{"group": 0, "sColour": "R"}],
                    "socketedItems": [
                        {
                            "id": "gem_a",
                            "name": "",
                            "typeLine": "Awakened Empower Support",
                            "baseType": "Awakened Empower Support",
                            "frameType": 4,
                            "support": true,
                            "socket": 0,
                            "properties": [{"name": "Level", "values": [["4", 0]]}]
                        }
                    ]
                }
            ]
        }"#;
        let char_b_json = r#"{
            "character": {"name": "BossPathfinder", "league": "Covens", "class": "Pathfinder", "level": 100},
            "items": [
                {
                    "id": "prog_b",
                    "name": "Progenesis",
                    "typeLine": "Amethyst Flask",
                    "baseType": "Amethyst Flask",
                    "frameType": 3,
                    "ilvl": 85,
                    "w": 1,
                    "h": 2,
                    "x": 0,
                    "inventoryId": "Flask"
                }
            ]
        }"#;

        let snap_a =
            crate::poe_api::parse_character_items_response(char_a_json, "DweatideBrand").unwrap();
        let snap_b =
            crate::poe_api::parse_character_items_response(char_b_json, "BossPathfinder").unwrap();

        db.save_character_equipment_cache("Covens", "DweatideBrand", &snap_a)
            .unwrap();
        db.save_character_equipment_cache("Covens", "BossPathfinder", &snap_b)
            .unwrap();

        db.sync_character_gear_ledger("Covens", "DweatideBrand", &snap_a, 200.0)
            .unwrap();
        db.save_character_gear_trade_estimate(
            "Covens",
            "DweatideBrand",
            "mb_a",
            Some(80_800.0),
            7,
            Some("https://www.pathofexile.com/trade/search/Covens/abc"),
            "Trade (7)",
        )
        .unwrap();
        db.set_character_gear_cost(
            "Covens",
            "DweatideBrand",
            "mb_a",
            Some(375.0),
            "div",
            Some(75_000.0),
        )
        .unwrap();
        db.save_character_gear_trade_estimate(
            "Covens",
            "DweatideBrand",
            "gem_a",
            Some(18_000.0),
            12,
            Some("https://www.pathofexile.com/trade/search/Covens/gem"),
            "Trade (12)",
        )
        .unwrap();

        db.sync_character_gear_ledger("Covens", "BossPathfinder", &snap_b, 200.0)
            .unwrap();
        db.save_character_gear_trade_estimate(
            "Covens",
            "BossPathfinder",
            "prog_b",
            Some(12_400.0),
            19,
            Some("https://www.pathofexile.com/trade/search/Covens/prog"),
            "Trade (19)",
        )
        .unwrap();

        let handle = TrackerHandle::dummy_for_test();
        let mut g = handle.state.lock().clone();
        g.config.league = "Covens".into();

        // 1. Switch to Character B: restores Progenesis + 12,400c Trade price instantaneously
        g.config.character_name = "BossPathfinder".into();
        assert!(restore_cached_character_view(&mut g, &db, &rolls));
        assert_eq!(
            g.character_gear.as_ref().unwrap().character_name,
            "BossPathfinder"
        );
        assert_eq!(g.character_unique_estimates.len(), 1);
        assert_eq!(g.character_unique_estimates[0].trade_chaos, Some(12_400.0));
        assert!(g.character_gem_estimates.is_empty());

        // 2. Switch back to Character A: restores Mageblood (80,800c + 75,000c paid) AND Awakened Empower (18,000c)
        g.config.character_name = "DweatideBrand".into();
        assert!(restore_cached_character_view(&mut g, &db, &rolls));
        assert_eq!(
            g.character_gear.as_ref().unwrap().character_name,
            "DweatideBrand"
        );
        let mb_row = g
            .character_unique_estimates
            .iter()
            .find(|r| r.item_id == "mb_a")
            .expect("Mageblood restored");
        assert_eq!(mb_row.trade_chaos, Some(80_800.0));
        assert_eq!(mb_row.paid_chaos, Some(75_000.0));
        assert_eq!(g.character_gem_estimates.len(), 1);
        assert_eq!(g.character_gem_estimates[0].trade_chaos, Some(18_000.0));
    }

    #[test]
    fn deterministic_card_and_vendor_spikes_surface_in_confirmation_gate_and_filtered_spikes() {
        let mut prices = PriceTable {
            divine_chaos: 200.0,
            total_entries: 10,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "divine orb".into(),
            vec![PriceEntry {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 200.0,
                change_7d_pct: Some(5.0),
                sparkline: vec![0.0; 7],
            }],
        );
        prices.by_name.insert(
            "orb of fusing".into(),
            vec![PriceEntry {
                name: "Orb of Fusing".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 0.25,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
            }],
        );
        prices.by_name.insert(
            "lucky connections".into(),
            vec![PriceEntry {
                name: "Lucky Connections".into(),
                category: "DivinationCard".into(),
                variant: String::new(),
                chaos: 20_000.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0],
            }],
        );

        let mut lucky = NormalizedItem {
            id: "lc1".into(),
            display_name: "Lucky Connections".into(),
            base_type: "Lucky Connections".into(),
            stack_size: 5,
            frame_type: 6,
            ilvl: 0,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Div".into(),
            tab_id: "Div".into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };
        lucky.tooltip.properties = vec!["Stack Size: 5/7".into()];
        lucky.tooltip.card_reward_raw = vec!["<currencyitem>{20x Orb of Fusing}".into()];

        let handle = TrackerHandle::dummy_for_test();
        let mut g = handle.state.lock().clone();
        g.prices = Arc::new(prices);
        g.config.min_item_chaos = 1.0;

        let stash = vec![lucky.clone()];
        let _ = sync_price_spike_guards_for_stash(&mut g, &stash, None);
        recompute_valuation(&mut g, &stash);

        // 1. Surfaces in the interactive confirmation gate (`PendingPriceSpike`)
        assert_eq!(g.pending_price_spikes.len(), 1);
        assert_eq!(g.pending_price_spikes[0].name, "Lucky Connections");
        assert!((g.pending_price_spikes[0].spiked_unit_chaos - 20_000.0).abs() < 0.01);

        // 2. Does NOT inflate Net Worth (~3.57c safe turn-in value instead of 100,000c)
        assert!(
            g.total_chaos < 10.0,
            "Unconfirmed card spike must not bloat Net Worth; got {}",
            g.total_chaos
        );

        // 3. Recorded in Filtered Spikes for the snapshot
        let filtered =
            collect_snapshot_filtered_spikes(&stash, &g.prices, &g.price_spike_guards, 200.0);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "Lucky Connections");

        // 4. Dismissing (`Keep Historic`) clears the prompt while keeping Filtered Spikes populated
        let (lc_key, _) = raw_baseline_identity_and_label(&lucky);
        Arc::make_mut(&mut g.price_spike_guards)
            .get_mut(&lc_key)
            .unwrap()
            .decision = "rejected".into();
        let _ = sync_price_spike_guards_for_stash(&mut g, &stash, None);
        recompute_valuation(&mut g, &stash);
        assert!(g.pending_price_spikes.is_empty());
        assert!(g.total_chaos < 10.0);
        let filtered_after =
            collect_snapshot_filtered_spikes(&stash, &g.prices, &g.price_spike_guards, 200.0);
        assert_eq!(filtered_after.len(), 1);
    }

    #[test]
    fn exchange_rate_watchdog_decomposes_chaos_gain_with_divine_purchasing_power_drop() {
        let mk_snap =
            |id: i64, dur: u64, total_c: f64, delta_c: f64, div_c: f64, held_divs: u32| {
                EconomySnapshot {
                    id,
                    timestamp: Utc::now(),
                    duration_secs: dur,
                    total_chaos: total_c,
                    delta_chaos: delta_c,
                    divine_chaos: div_c,
                    stash_chaos: total_c,
                    backpack_chaos: 0.0,
                    item_count: 832,
                    trigger_kind: "auto".into(),
                    archive_tier: 0,
                    flow_count: 2,
                    price_count: usize::from(held_divs > 0),
                    deltas: Vec::new(),
                    price_deltas: if held_divs > 0 {
                        vec![SnapshotPriceDelta {
                            name: "Divine Orb".into(),
                            category: "Currency".into(),
                            quantity: held_divs,
                            prev_unit_chaos: 206.0,
                            curr_unit_chaos: div_c,
                            total_chaos: (held_divs as f64) * (div_c - 206.0),
                            icon: String::new(),
                        }]
                    } else {
                        Vec::new()
                    },
                    gear_chaos: 0.0,
                    gems_chaos: 0.0,
                    build_character: String::new(),
                    build_chaos: 0.0,
                    build_delta_chaos: 0.0,
                    gear_events: Vec::new(),
                }
            };

        // 1. Exact #72 -> #73 scenario: 96,685.3c @ 206.0c/d (469.35d) -> 102,457.1c @ 232.7c/d (440.30d), delta +5,771.8c (+24.80d)
        let s72 = mk_snap(72, 1800, 96_685.3, 779.6, 206.0, 0);
        let s73 = mk_snap(73, 66_469, 102_457.1, 5_771.8, 232.7, 153);
        let wd = analyze_snapshot_divergence(&s72, &s73, None).expect("Watchdog must trigger");
        assert!(wd.is_sign_inversion);
        assert!((wd.nominal_div_delta - 24.80).abs() < 0.05);
        assert!((wd.real_div_delta - (-29.05)).abs() < 0.05);
        assert!(
            (wd.nominal_div_delta + wd.fx_dilution_div - wd.real_div_delta).abs() < 1e-6,
            "Exact currency-decomposition identity must hold"
        );
        assert!(wd.summary_lines[0].contains("+5,772c"));
        assert!(wd.summary_lines[0].contains("153 held Divines"));
        assert!(wd.summary_lines[1].contains("29.0 fewer Divines"));

        // 2. Stable Divine rate (206.0 -> 206.2): quiet, zero Watchdog noise
        let s_quiet = mk_snap(74, 1800, 97_200.0, 514.7, 206.2, 0);
        assert!(analyze_snapshot_divergence(&s72, &s_quiet, None).is_none());

        // 3. Reverse sign inversion: Chaos total down (-2,000c) while cheaper Divine (220c -> 185c) lifts Divine total!
        let s_high_d = mk_snap(80, 1800, 88_000.0, 0.0, 220.0, 0); // 400.0 div
        let s_cheaper_d = mk_snap(81, 1800, 86_000.0, -2_000.0, 185.0, 0); // 464.86 div (+64.86 div!)
        let wd_rev =
            analyze_snapshot_divergence(&s_high_d, &s_cheaper_d, None).expect("Reverse inversion");
        assert!(wd_rev.is_sign_inversion);
        assert!(wd_rev.real_div_delta > 64.0 && wd_rev.nominal_div_delta < -10.0);
    }

    #[test]
    fn poe2_goal_drift_detection_and_custom_mageblood_price_priority_work() {
        let now = Utc::now();
        let mut prices = Poe2PriceTable {
            league: "Standard".to_string(),
            divine_exalted: 1492.0,
            scout_league: "Forbidden Rites".to_string(),
            scout_divine_exalted: 292.7,
            ..Poe2PriceTable::default()
        };
        prices.by_name.insert(
            "mageblood".to_string(),
            crate::poe2_pricing::Poe2PriceEntry {
                name: "Mageblood".to_string(),
                id: "14035".to_string(),
                details_id: String::new(),
                api_type: "poe2scout:accessory".to_string(),
                category: "UniqueAccessory".to_string(),
                divine_value: 280.0,
                exalted_value: 280.0 * 1492.0,
                volume_divine: 0.0,
                change_7d_pct: Some(5.0),
                sparkline: Vec::new(),
                icon: String::new(),
                base_type: "Utility Belt".to_string(),
                scout_item_id: Some(14035),
                listing_count: 4537,
            },
        );
        prices.finalize();

        // Goal 1: Base Mageblood whose persisted history drifted by > 20% (old Standard 1208 ex/div rate)
        let drifted_goal = TrackedGoal {
            id: 21,
            league: poe2_goal_db_league_key("Standard"),
            name: "Mageblood".to_string(),
            variant: String::new(),
            raw_category: "UniqueAccessory".to_string(),
            target_qty: 1,
            is_active_goal: true,
            notify_on_reach: false,
            notified_reached: false,
            added_at: now,
            icon: "https://web.poecdn.com/mb.png".to_string(),
            base_type: "Utility Belt".to_string(),
            level_required: Some(68),
            item_class: 3,
            properties: vec!["Belts".to_string()],
            enchant_mods: Vec::new(),
            implicit_mods: vec!["Has (1-3) Charm Slots".to_string()],
            explicit_mods: vec!["Rolls 4 Random Mage's Legacies (duplicates stack)".to_string()],
            mutated_mods: Vec::new(),
            sec_descr: String::new(),
            corrupted: false,
            flavour_text: String::new(),
            description: String::new(),
            tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
            listing_count: 4537,
            last_unit_chaos: 338_321.0,
            history: vec![crate::goals::GoalHistoryPoint {
                timestamp: now,
                chaos_value: 338_321.0,
                listing_count: 4537,
            }],
        };

        // Goal 2: Custom 2x Quicksilver Mageblood priced via live Trade 2 at 988 div
        let mut custom_mb = drifted_goal.clone();
        custom_mb.id = 22;
        custom_mb.variant = "2x Quicksilver".to_string();
        custom_mb.last_unit_chaos = 988.0 * 1492.0;
        custom_mb.listing_count = 152;

        // Drift detector flags the base goal for auto-healing, but NOT the custom Trade 2 variant
        let stale = stale_poe2_goal_ids_for_prices(&[drifted_goal.clone(), custom_mb.clone()], &prices);
        assert_eq!(stale, vec![21]);

        // TrackerState::poe2_goal_unit_exalted uses live poe2scout for base goal & live Trade 2 for custom roll
        let handle = TrackerHandle::dummy_for_test();
        let mut st = handle.state.lock().clone();
        st.poe2_prices = Arc::new(prices);
        assert!((st.poe2_goal_unit_exalted(&drifted_goal) - 280.0 * 1492.0).abs() < 1.0);
        assert!((st.poe2_goal_unit_exalted(&custom_mb) - 988.0 * 1492.0).abs() < 1.0);
    }
}
