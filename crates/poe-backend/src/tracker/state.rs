//! Shared reactive UI-readable tracker state (`TrackerState`) and valuation row DTOs.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use chrono::{DateTime, Utc};
#[allow(unused_imports)]
use serde::{Deserialize, Serialize};
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use crate::config::{AppConfig, ScreenshotConsent};
#[allow(unused_imports)]
use crate::db::{CharacterGearEvent, PendingGearUpgrade, Poe2Snapshot, Poe2VirtualItem, Poe2VirtualTab, PriceSpikeGuardRow, SnapshotFilteredSpike};
#[allow(unused_imports)]
use crate::goals::TrackedGoal;
#[allow(unused_imports)]
use crate::poe2_api::{GggAccountProfile, Poe2LeagueCatalog};
#[allow(unused_imports)]
use crate::poe2_pricing::Poe2PriceTable;
#[allow(unused_imports)]
use crate::poe2_screenshot::ScreenshotParseResult;
#[allow(unused_imports)]
use crate::poe_api::{CharacterGearSnapshot, CharacterSummary, ItemTooltipData, StashTabMeta};
#[allow(unused_imports)]
use crate::pricing::{LeagueCatalog, PriceEntry, PriceTable};
#[allow(unused_imports)]
use crate::rate_limit::QuotaSnapshot;
#[allow(unused_imports)]
use crate::trade_pricing::CharacterItemEstimate;
#[allow(unused_imports)]
use crate::updater::UpdateInstallStatus;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    #[serde(default)]
    pub sub_tab: String,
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

pub use poe_core::models::snapshot::*;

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
    /// Monotonic `(seq, tab_id)` recorded when a new PoE 2 virtual tab is created so the UI auto-selects it.
    pub poe2_last_created_tab: Option<(u64, String)>,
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
    /// Live in-app release check and (Linux-only) atomic self-update status.
    pub update_status: UpdateInstallStatus,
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
                sub_tab: it.sub_tab.clone(),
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

