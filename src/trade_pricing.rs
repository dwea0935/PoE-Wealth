//! Hybrid Character Gear Price Estimator (`poe.ninja` + GGG Official Trade API),
//! incorporating Awakened PoE Trade's (MIT, Alexander Drozdov / SnosMe) complete filter engine:
//! - Lists active equipped Uniques, Rares, Magic items, Flasks, Tinctures, and Passive/Cluster
//!   Jewels with an expandable per-item modifier checklist and per-mod `Exact` roll toggles.
//! - Uses GGG 3.29+ structured `ItemModMeta` (`hash`, `(roll_min, roll_max)`, `tier`) with a
//!   24h-cached `poe.ninja` `UniqueRollIndex` fallback so every variable Unique mod knows its
//!   true `(min..max)` roll range and Rare/Magic items prioritize T1/T2 rolls.
//! - Full 62-entry `unique.fixedStats` table, exact Timeless/Historic jewel seed matching,
//!   standard-unique `countVisible <= 3`, `isFoulborn`, Max-Roll exact-floor (`percent = 0`),
//!   and `percentRollDelta` rules.
//! - Full APT Q20 Weapon DPS/pDPS/eDPS/APS/Crit (`calc-q20` + 67% dominance), Q20 Armour
//!   AR/EV/ES/Ward/Block (`isSingleAttrArmour`), Pseudo-stat aggregation (`+#% total Elemental
//!   Resistance`, `+#% total to Chaos Resistance`, `+# total maximum Life`, attributes, spell
//!   crit/damage), Golden/Silver Oil anointment rules (98 expensive notables), Adorned Magic Jewel
//!   filters, Cluster Jewel `ilvl` brackets (`[1, 50, 68, 75, 84]`), Influence pseudo filters,
//!   Enkindling vs Instilling Flask rules + `NOT increased effect`, Tinctures, and full Trade
//!   hygiene (`collapse`, `mirrored`, `foulborn_item`, `vestigial`, `twice_corrupted`,
//!   `fractured_item`, `split`).

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

use crate::app_info::{GGG_USER_AGENT, USER_AGENT};
use crate::config::{trade_items_cache_path, trade_stats_cache_path, unique_rolls_cache_path};
use crate::poe_api::{
    extract_mageblood_flask_count, strip_poe_markup, CharacterGearSnapshot, CharacterItem,
    ItemModMeta,
};
use crate::pricing::{normalize_poe_mod_template, PriceEntry, PriceTable};
use crate::rate_limit::GggRateLimiter;

const TRADE_BASE_URL: &str = "https://www.pathofexile.com";
const STATS_CACHE_TTL_HOURS: i64 = 24;
const UNIQUE_ROLLS_CACHE_TTL_HOURS: i64 = 24;
const FLASK_INCR_EFFECT_STAT_ID: &str = "explicit.stat_2448920197";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UniqueEstimateSource {
    /// Instant baseline from `poe.ninja` (no-brainers & base unique floor).
    PoeNinja,
    /// Live GGG Trade API query matching selected modifiers.
    TradeMatched,
    /// Live GGG Trade API base query (no modifier filters).
    TradeBase,
    /// Rare / unpriced item awaiting manual Trade check.
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryModKind {
    DefenceEs,
    DefenceArmour,
    DefenceEvasion,
    DefenceWard,
    DefenceBlock,
    WeaponTotalDps,
    WeaponPhysDps,
    WeaponEleDps,
    WeaponAps,
    WeaponCrit,
    ItemLevel,
    GemLevel,
    Links,
    Quality,
    Influence,
    Pseudo,
    Enchant,
    Implicit,
    Fractured,
    Explicit,
    Crafted,
}

impl QueryModKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::DefenceEs => "ES",
            Self::DefenceArmour => "AR",
            Self::DefenceEvasion => "EV",
            Self::DefenceWard => "WARD",
            Self::DefenceBlock => "BLK",
            Self::WeaponTotalDps => "DPS",
            Self::WeaponPhysDps => "PDPS",
            Self::WeaponEleDps => "EDPS",
            Self::WeaponAps => "APS",
            Self::WeaponCrit => "CRIT",
            Self::ItemLevel => "ILVL",
            Self::GemLevel => "LVL",
            Self::Links => "LINK",
            Self::Quality => "QUAL",
            Self::Influence => "INFL",
            Self::Pseudo => "PSEUDO",
            Self::Enchant => "ENCH",
            Self::Implicit => "IMPL",
            Self::Fractured => "FRAC",
            Self::Explicit => "",
            Self::Crafted => "CRAFT",
        }
    }

    fn is_property_kind(self) -> bool {
        matches!(
            self,
            Self::DefenceEs
                | Self::DefenceArmour
                | Self::DefenceEvasion
                | Self::DefenceWard
                | Self::DefenceBlock
                | Self::WeaponTotalDps
                | Self::WeaponPhysDps
                | Self::WeaponEleDps
                | Self::WeaponAps
                | Self::WeaponCrit
                | Self::ItemLevel
                | Self::GemLevel
                | Self::Links
                | Self::Quality
                | Self::Influence
        )
    }

    fn domain_str(self) -> Option<&'static str> {
        match self {
            Self::Pseudo | Self::Influence => Some("pseudo"),
            Self::Enchant => Some("enchant"),
            Self::Implicit => Some("implicit"),
            Self::Fractured => Some("fractured"),
            Self::Explicit => Some("explicit"),
            Self::Crafted => Some("crafted"),
            _ => None,
        }
    }
}

/// A single checkable modifier or property row inside an item's expandable Trade query drawer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckableQueryMod {
    pub id: String,
    pub kind: QueryModKind,
    pub raw_text: String,
    pub short_label: String,
    pub template: String,
    pub exact_lower: String,
    /// Direct GGG 3.29+ Trade stat ID (`explicit.stat_...`, `explicit.stat_1190333629|57197`, etc.).
    #[serde(default)]
    pub trade_hash: Option<String>,
    pub rolled_value: Option<f64>,
    #[serde(default)]
    pub roll_min: Option<f64>,
    #[serde(default)]
    pub roll_max: Option<f64>,
    #[serde(default)]
    pub is_max_roll: bool,
    #[serde(default)]
    pub is_constant_unique_mod: bool,
    /// True for Awakened PoE Trade `FilterTag.Variant` mods (unique-identifying rolls outside
    /// `fixedStats`, Timeless Jewel seeds, Forbidden Flame/Flesh, Light of Meaning, Impossible
    /// Escape, Thread of Hope rings, Megalomaniac notables, Watcher's Eye auras, Voices, etc.).
    #[serde(default)]
    pub is_variant_mod: bool,
    /// True for Timeless / Historic Jewel seed lines (`min = seed, max = seed`, `NotComparable`).
    #[serde(default)]
    pub is_timeless_seed: bool,
    /// Range-loosened bounds (Awakened `percentRollDelta` on Uniques, `-10%` on Rares).
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    /// Exact rolled-value floor/ceiling bounds (e.g. `>= 140`, `>= 16`, `<= 8`).
    pub exact_min: Option<f64>,
    pub exact_max: Option<f64>,
    /// When true, queries the exact rolled value floor (`exact_min`/`exact_max`) instead of range.
    pub exact_roll: bool,
    /// Optional option-table lookup text (e.g. Amulet Anoint `Allocates <Notable>`).
    pub option_text: Option<String>,
    pub priority: u8,
    /// User-toggleable checkbox state (initialized by the smart mod guesser).
    pub selected: bool,
    /// Whether our mod guesser auto-checked this modifier by default.
    pub auto_selected: bool,
}

impl CheckableQueryMod {
    pub fn active_min_filter(&self) -> Option<f64> {
        if self.exact_roll {
            self.exact_min.or(self.range_min)
        } else {
            self.range_min.or(self.exact_min)
        }
    }

    pub fn active_max_filter(&self) -> Option<f64> {
        if self.exact_roll {
            self.exact_max.or(self.range_max)
        } else {
            self.range_max.or(self.exact_max)
        }
    }

    /// True when this numeric row supports switching between a loosened roll range and the exact
    /// rolled value floor via the per-mod `Exact` checkbox.
    pub fn has_exact_toggle(&self) -> bool {
        if self.rolled_value.is_none()
            || self.is_timeless_seed
            || matches!(
                self.kind,
                QueryModKind::Links
                    | QueryModKind::Quality
                    | QueryModKind::ItemLevel
                    | QueryModKind::GemLevel
                    | QueryModKind::Influence
            )
        {
            return false;
        }
        let min_differs = match (self.range_min, self.exact_min) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-4,
            (None, Some(_)) | (Some(_), None) => true,
            _ => false,
        };
        let max_differs = match (self.range_max, self.exact_max) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-4,
            (None, Some(_)) | (Some(_), None) => true,
            _ => false,
        };
        min_differs || max_differs || self.is_max_roll
    }

    pub fn bound_preview(&self) -> String {
        let fmt_num = |n: f64| -> String {
            if (n - n.round()).abs() < 0.01 {
                format!("{}", n.round() as i64)
            } else {
                format!("{n:.1}")
            }
        };
        match (self.active_min_filter(), self.active_max_filter()) {
            (Some(mn), Some(mx)) if (mn - mx).abs() < 0.01 => format!("= {}", fmt_num(mn)),
            (Some(mn), Some(mx)) => format!("{}..{}", fmt_num(mn), fmt_num(mx)),
            (None, Some(mx)) => format!("<= {}", fmt_num(mx)),
            (Some(mn), None) => format!(">= {}", fmt_num(mn)),
            (None, None) => String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterItemEstimate {
    pub item_id: String,
    pub slot_id: String,
    pub slot_label: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub ilvl: u16,
    pub icon: String,
    pub links: u8,
    pub corrupted: bool,
    pub is_relic: bool,
    /// All checkable properties & modifiers for this item (auto-checked by our mod guesser).
    pub mods: Vec<CheckableQueryMod>,
    /// When true, Trade queries add `corrupted: false` (non-corrupted listings only).
    pub include_non_corrupted: bool,
    /// When true, Trade queries filter by exact `base_type` (e.g. `Quicksilver Flask`,
    /// `Large Cluster Jewel`, `Lich's Circlet`); when false on Rares, queries by slot category.
    pub match_base_type: bool,
    /// Instant `poe.ninja` baseline price in Chaos (for Uniques).
    pub ninja_chaos: Option<f64>,
    pub ninja_variant: Option<String>,
    /// Live GGG Trade API estimate in Chaos.
    pub trade_chaos: Option<f64>,
    pub trade_listing_count: u32,
    pub trade_query_url: Option<String>,
    pub last_queried_mods: Vec<String>,
    /// True for Uniques whose `poe.ninja` variant price is already authoritative (e.g. 4-Flask Mageblood).
    pub is_ninja_nobrainer: bool,
    pub source: UniqueEstimateSource,
    pub note: String,
    pub checking: bool,
    pub error: Option<String>,
    /// User-recorded purchase price / cost basis persisted in SQLite (`character_gear_items`).
    #[serde(default)]
    pub paid_amount: Option<f64>,
    #[serde(default)]
    pub paid_currency: Option<String>,
    #[serde(default)]
    pub paid_chaos: Option<f64>,
    /// True once the user has manually edited this item's checkboxes/options (persisted in SQLite).
    #[serde(default)]
    pub user_customized: bool,
    /// True for socketed Skill Gems (`frame_type == 4`) listed in the Character `Gems` sub-tab.
    #[serde(default)]
    pub is_gem: bool,
    /// True for Support Gems (`Awakened ... Support`, `Enlighten Support`, etc.) so `Gems` groups
    /// Active gems first, then Support gems.
    #[serde(default)]
    pub is_support_gem: bool,
    #[serde(default)]
    pub gem_level: Option<u8>,
    #[serde(default)]
    pub gem_quality: Option<u8>,
    #[serde(default)]
    pub gem_imbued: bool,
    /// True for equipped Wickerman / league-mechanic Viscera (`frame_type == 15`) listed in the
    /// Character `Viscera` sub-tab.
    #[serde(default)]
    pub is_viscera: bool,
}

impl CharacterItemEstimate {
    pub fn to_query_prefs(&self) -> crate::db::GearQueryPrefs {
        crate::db::GearQueryPrefs {
            include_non_corrupted: self.include_non_corrupted,
            match_base_type: self.match_base_type,
            mods: self
                .mods
                .iter()
                .map(|m| crate::db::GearModPref {
                    id: m.id.clone(),
                    selected: m.selected,
                    exact_roll: m.exact_roll,
                })
                .collect(),
        }
    }
    pub fn is_unique(&self) -> bool {
        matches!(self.frame_type, 3 | 9 | 10)
    }

    /// Best available estimated value in Chaos (prefers live Trade price, then `poe.ninja`, then user-recorded Paid cost).
    pub fn effective_chaos(&self) -> Option<f64> {
        self.trade_chaos.or(self.ninja_chaos).or(self.paid_chaos)
    }

    /// Formats the user-recorded purchase cost (e.g. `"18 div"`, `"450c"`, `"Self-Found"`).
    pub fn formatted_paid(&self) -> Option<String> {
        match self.paid_currency.as_deref() {
            Some("self_found") => Some("Self-Found".to_string()),
            Some("divine") => self.paid_amount.map(|amt| {
                if (amt - amt.round()).abs() < 0.01 {
                    format!("{} div", amt.round() as i64)
                } else {
                    format!("{amt:.1} div")
                }
            }),
            Some("chaos") => self.paid_amount.map(|amt| format!("{}c", amt.round() as i64)),
            _ => None,
        }
    }

    pub fn selected_mod_summaries(&self) -> Vec<String> {
        self.mods
            .iter()
            .filter(|m| m.selected)
            .map(|m| {
                if m.is_max_roll {
                    format!("{} [MAX]", m.short_label)
                } else {
                    m.short_label.clone()
                }
            })
            .collect()
    }

    /// True when every toggleable numeric modifier on this item currently uses its exact roll floor.
    pub fn all_exact_rolls(&self) -> bool {
        let mut saw_any = false;
        for m in &self.mods {
            if m.has_exact_toggle() {
                saw_any = true;
                if !m.exact_roll {
                    return false;
                }
            }
        }
        saw_any
    }

    pub fn has_any_exact_toggle(&self) -> bool {
        self.mods.iter().any(CheckableQueryMod::has_exact_toggle)
    }
}

/// Official Unique roll range for one modifier template, cached from `poe.ninja`'s Unique overviews.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniqueModRange {
    pub template: String,
    pub min: f64,
    pub max: f64,
    pub is_constant: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedUniqueRollsFile {
    fetched_at: DateTime<Utc>,
    by_name: HashMap<String, Vec<UniqueModRange>>,
}

/// Fast lookup index of Unique item `(min, max)` roll bounds (fallback when GGG character-window
/// JSON omits `mods[].magnitudes`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UniqueRollIndex {
    pub by_name: HashMap<String, Vec<UniqueModRange>>,
}

impl UniqueRollIndex {
    pub fn load_cached_sync() -> Self {
        let path = unique_rolls_cache_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(parsed) = serde_json::from_str::<CachedUniqueRollsFile>(&raw) else {
            return Self::default();
        };
        Self {
            by_name: parsed.by_name,
        }
    }

    pub fn is_cache_fresh() -> bool {
        let path = unique_rolls_cache_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return false;
        };
        let Ok(parsed) = serde_json::from_str::<CachedUniqueRollsFile>(&raw) else {
            return false;
        };
        let age_h = Utc::now()
            .signed_duration_since(parsed.fetched_at)
            .num_hours();
        age_h <= UNIQUE_ROLLS_CACHE_TTL_HOURS && !parsed.by_name.is_empty()
    }

    pub fn lookup(&self, unique_name: &str, template: &str) -> Option<&UniqueModRange> {
        let list = self.by_name.get(&unique_name.trim().to_ascii_lowercase())?;
        let alt = template
            .strip_prefix('+')
            .map(str::to_string)
            .unwrap_or_else(|| format!("+{template}"));
        // Prefer a variable range entry if `poe.ninja` contains both legacy/variant entries
        let mut best_const: Option<&UniqueModRange> = None;
        for entry in list {
            if entry.template == template || entry.template == alt {
                if !entry.is_constant {
                    return Some(entry);
                }
                best_const = Some(entry);
            }
        }
        best_const
    }
}

/// Parses a `poe.ninja` unique modifier range string like `"(40-140)% increased Cold Damage"` or
/// `"+(1-4) to Level of all Cold Spell Skill Gems"` into a `UniqueModRange`.
pub fn parse_unique_mod_range(raw: &str) -> Option<UniqueModRange> {
    let clean = strip_poe_markup(raw);
    if clean.is_empty() {
        return None;
    }
    let lower = clean.to_ascii_lowercase();
    let template = normalize_trade_template(&clean);
    if template.is_empty() {
        return None;
    }

    // Extract first `(min-max)` range inside parentheses (supporting signed floats like `(-10--5)` or `(40-140)`)
    let mut ranges: Vec<(f64, f64)> = Vec::new();
    let mut rest = clean.as_str();
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let inner = after[..close].trim();
        if let Some((a, b)) = parse_parenthesized_range(inner) {
            ranges.push((a.min(b), a.max(b)));
        }
        rest = &after[close + 1..];
    }

    if !ranges.is_empty() {
        let (min, max) = if ranges.len() == 1 {
            ranges[0]
        } else {
            // `Adds (X-Y) to (Z-W) Damage`: average bounds
            let lo = ranges.iter().map(|r| r.0).sum::<f64>() / ranges.len() as f64;
            let hi = ranges.iter().map(|r| r.1).sum::<f64>() / ranges.len() as f64;
            (lo, hi)
        };
        return Some(UniqueModRange {
            template,
            min,
            max,
            is_constant: (max - min).abs() < 1e-6,
        });
    }

    // Never mark variable-variant mods (Forbidden Flame/Flesh, Watcher's Eye, Voices, Mageblood) as constant
    if lower.starts_with("allocates ")
        || lower.contains("while affected by ")
        || lower.contains("passives in radius of ")
        || lower.starts_with("1 added passive skill is ")
        || is_voices_empty_passives_mod(&lower)
        || lower.contains("magic utility flasks constantly apply")
    {
        return None;
    }

    Some(UniqueModRange {
        template,
        min: 0.0,
        max: 0.0,
        is_constant: true,
    })
}

fn parse_parenthesized_range(inner: &str) -> Option<(f64, f64)> {
    // Find separator `-` / `–` / `—` AFTER the first number (ignoring leading minus sign)
    let bytes = inner.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    if bytes[i] == b'-' || bytes[i] == b'+' {
        i += 1;
    }
    let num1_start = 0;
    let mut saw1 = false;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        saw1 = true;
        i += 1;
    }
    if !saw1 {
        return None;
    }
    let a = inner[num1_start..i].parse::<f64>().ok()?;
    let tail = inner[i..].trim_start();
    let after_dash = tail
        .strip_prefix('-')
        .or_else(|| tail.strip_prefix('\u{2013}'))
        .or_else(|| tail.strip_prefix('\u{2014}'))?
        .trim();
    let b = after_dash.parse::<f64>().ok()?;
    Some((a, b))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedStatsFile {
    fetched_at: DateTime<Utc>,
    groups: Vec<TradeStatGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TradeStatGroup {
    id: String,
    #[serde(default)]
    entries: Vec<TradeStatEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TradeStatEntry {
    id: String,
    text: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    option: Option<TradeStatOptionList>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TradeStatOptionList {
    #[serde(default)]
    options: Vec<TradeStatOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TradeStatOption {
    id: serde_json::Value,
    text: String,
}

#[derive(Debug, Clone)]
struct IndexedStat {
    id: String,
    group: String,
    is_local: bool,
    options: Vec<(String, serde_json::Value)>,
}

#[derive(Debug, Clone)]
struct ResolvedTradeStatId {
    stat_id: String,
    option_id: Option<serde_json::Value>,
    /// True when matched via Awakened-style `reduced <-> increased` / `less <-> more` negation,
    /// requiring sign inversion + min/max swap in the Trade JSON filter.
    negated: bool,
}

/// Fast in-memory lookup index built from GGG's `/api/trade/data/stats` table.
/// Stores each `IndexedStat` (including option lists) exactly once in `stats` and maps all 4
/// lookup tables (`by_exact`, `by_template`, `by_exact_first`, `by_template_first`) to compact
/// `u32` handles, eliminating 2-4x RAM duplication (~40-80 MB saved).
#[derive(Debug, Clone, Default)]
pub struct TradeStatsIndex {
    stats: Vec<IndexedStat>,
    by_exact: HashMap<String, Vec<u32>>,
    by_template: HashMap<String, Vec<u32>>,
    /// First-line fallbacks for multi-line GGG Trade stats (e.g. `Impossible Escape`,
    /// `Bound By Destiny`, `The Dark Monarch`, multi-line Flask immunity lines) when item
    /// tooltip lines were split on `\n`.
    by_exact_first: HashMap<String, Vec<u32>>,
    by_template_first: HashMap<String, Vec<u32>>,
}

impl TradeStatsIndex {
    fn from_groups(groups: Vec<TradeStatGroup>) -> Self {
        let mut stats: Vec<IndexedStat> = Vec::new();
        let mut by_exact: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_template: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_exact_first: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_template_first: HashMap<String, Vec<u32>> = HashMap::new();
        for group in groups {
            if !matches!(
                group.id.as_str(),
                "explicit" | "implicit" | "enchant" | "fractured" | "crafted" | "pseudo"
            ) {
                continue;
            }
            for entry in group.entries {
                let raw_t = entry.text.trim();
                if raw_t.is_empty() {
                    continue;
                }
                let is_local = raw_t.to_ascii_lowercase().contains("(local)");
                let clean_t = raw_t
                    .replace(" (Local)", "")
                    .replace(" (local)", "")
                    .replace(" (Hidden)", "");
                let exact_l = clean_t
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_lowercase();
                let norm = normalize_trade_template(&clean_t);
                let options = entry
                    .option
                    .map(|ol| {
                        ol.options
                            .into_iter()
                            .map(|o| (o.text.trim().to_ascii_lowercase(), o.id))
                            .collect()
                    })
                    .unwrap_or_default();
                let idx = stats.len() as u32;
                stats.push(IndexedStat {
                    id: entry.id,
                    group: group.id.clone(),
                    is_local,
                    options,
                });
                if let Some(first_raw) = clean_t.split('\n').next() {
                    if clean_t.contains('\n') {
                        let first_exact = first_raw
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_ascii_lowercase();
                        let first_norm = normalize_trade_template(first_raw);
                        if !first_exact.is_empty() {
                            by_exact_first.entry(first_exact).or_default().push(idx);
                        }
                        if !first_norm.is_empty() {
                            by_template_first.entry(first_norm).or_default().push(idx);
                        }
                    }
                }
                by_exact.entry(exact_l).or_default().push(idx);
                by_template.entry(norm).or_default().push(idx);
            }
        }
        Self {
            stats,
            by_exact,
            by_template,
            by_exact_first,
            by_template_first,
        }
    }

    /// Resolves a checkable mod into `(stat_id, optional option_id, negated)`.
    fn resolve(&self, m: &CheckableQueryMod, prefer_local: bool) -> Option<ResolvedTradeStatId> {
        let want_group = m.kind.domain_str()?;

        if let Some(ref direct_hash) = m.trade_hash {
            if !direct_hash.is_empty() {
                let negated = self.is_direct_hash_negated(direct_hash, &m.raw_text);
                return Some(ResolvedTradeStatId {
                    stat_id: direct_hash.clone(),
                    option_id: None,
                    negated,
                });
            }
        }

        let pick_best = |candidates: &[u32],
                         want_group: &str,
                         prefer_local: bool|
         -> Option<&IndexedStat> {
            let pick = |prefer_group: &str| -> Option<&IndexedStat> {
                candidates
                    .iter()
                    .filter_map(|&idx| self.stats.get(idx as usize))
                    .filter(|c| c.group == prefer_group)
                    .min_by_key(|c| usize::from(c.is_local != prefer_local))
            };
            pick(want_group)
                .or_else(|| {
                    if want_group == "crafted" {
                        pick("explicit")
                    } else {
                        None
                    }
                })
                .or_else(|| pick("explicit"))
                .or_else(|| pick("implicit"))
                .or_else(|| pick("enchant"))
                .or_else(|| candidates.first().and_then(|&idx| self.stats.get(idx as usize)))
        };

        // 1. Exact literal match first (NEVER require `stat.options` for exact literal entries!)
        let lookup_exact = |key: &str| -> Option<&[u32]> {
            self.by_exact
                .get(key)
                .or_else(|| self.by_exact_first.get(key))
                .map(Vec::as_slice)
        };
        if let Some(cands) = lookup_exact(&m.exact_lower).or_else(|| {
            m.exact_lower
                .strip_prefix("passives in radius ")
                .and_then(|rest| lookup_exact(&format!("passive skills in radius {rest}")))
        }) {
            if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                return Some(ResolvedTradeStatId {
                    stat_id: stat.id.clone(),
                    option_id: None,
                    negated: false,
                });
            }
        }

        fn lookup_template_in<'a>(
            map: &'a HashMap<String, Vec<u32>>,
            tmpl: &str,
        ) -> Option<&'a [u32]> {
            map.get(tmpl)
                .or_else(|| {
                    if let Some(stripped) = tmpl.strip_prefix('+') {
                        map.get(stripped)
                    } else {
                        map.get(&format!("+{tmpl}"))
                    }
                })
                .map(Vec::as_slice)
        }
        let lookup_template = |tmpl: &str| -> Option<&[u32]> {
            lookup_template_in(&self.by_template, tmpl)
                .or_else(|| lookup_template_in(&self.by_template_first, tmpl))
                .or_else(|| {
                    tmpl.strip_prefix("passives in radius ").and_then(|rest| {
                        let aliased = format!("passive skills in radius {rest}");
                        lookup_template_in(&self.by_template, &aliased)
                            .or_else(|| lookup_template_in(&self.by_template_first, &aliased))
                    })
                })
        };

        // 2. `#`-normalized template lookup (with optional option-table resolution for Amulet Anoints)
        if let Some(cands) = lookup_template(&m.template) {
            if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                if let Some(ref opt_txt) = m.option_text {
                    let opt_l = opt_txt.trim().to_ascii_lowercase();
                    if let Some((_, opt_id)) = stat.options.iter().find(|(t, _)| *t == opt_l) {
                        return Some(ResolvedTradeStatId {
                            stat_id: stat.id.clone(),
                            option_id: Some(opt_id.clone()),
                            negated: false,
                        });
                    }
                } else {
                    return Some(ResolvedTradeStatId {
                        stat_id: stat.id.clone(),
                        option_id: None,
                        negated: false,
                    });
                }
            }
        }

        // 3. Awakened-style negated template fallback (`reduced <-> increased`, `less <-> more`)
        if m.option_text.is_none() {
            for flipped in flip_polarity_templates(&m.template) {
                if let Some(cands) = lookup_template(&flipped) {
                    if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                        return Some(ResolvedTradeStatId {
                            stat_id: stat.id.clone(),
                            option_id: None,
                            negated: true,
                        });
                    }
                }
            }
        }

        None
    }

    fn is_direct_hash_negated(&self, hash: &str, raw_text: &str) -> bool {
        let raw_l = raw_text.to_ascii_lowercase();
        if !(raw_l.contains(" reduced ") || raw_l.contains(" less ")) {
            return false;
        }
        let tmpl = normalize_trade_template(raw_text);
        let has_hash = |key: &str| {
            self.by_template.get(key).is_some_and(|v| {
                v.iter()
                    .filter_map(|&idx| self.stats.get(idx as usize))
                    .any(|s| s.id == hash)
            })
        };
        if has_hash(&tmpl) {
            return false;
        }
        for flipped in flip_polarity_templates(&tmpl) {
            if has_hash(&flipped) {
                return true;
            }
        }
        false
    }
}

fn flip_polarity_templates(tmpl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let pairs = [
        (" reduced ", " increased "),
        (" increased ", " reduced "),
        (" less ", " more "),
        (" more ", " less "),
    ];
    for (from, to) in pairs {
        if tmpl.contains(from) {
            out.push(tmpl.replacen(from, to, 1));
        }
    }
    out
}

/// Normalizes a mod string or GGG Trade template into a canonical `#`-placeholder lookup key.
pub fn normalize_trade_template(raw: &str) -> String {
    let clean = strip_poe_markup(raw);
    let tpl = normalize_poe_mod_template(&clean);
    if tpl == "adds # small passive skill which grants nothing" {
        "adds # small passive skills which grant nothing".to_string()
    } else {
        tpl
    }
}

fn extract_mod_numbers(s: &str) -> Vec<f64> {
    let mut nums = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_signed = (bytes[i] == b'+' || bytes[i] == b'-')
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit();
        if bytes[i].is_ascii_digit() || is_signed {
            let start = i;
            if bytes[i] == b'+' || bytes[i] == b'-' {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if let Ok(v) = s[start..i].parse::<f64>() {
                nums.push(v);
            }
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    nums
}

fn is_voices_empty_passives_mod(lower: &str) -> bool {
    lower.contains("small passive skill")
        && (lower.contains("which grant nothing") || lower.contains("which grants nothing"))
}

pub fn extract_voices_passive_count(explicit_mods: &[String]) -> Option<u8> {
    for m in explicit_mods {
        let l = m.to_ascii_lowercase();
        if l.starts_with("adds ") && is_voices_empty_passives_mod(&l) {
            if let Some(n) = extract_mod_numbers(m).first() {
                let c = n.round() as i32;
                if matches!(c, 1 | 3 | 5 | 7) {
                    return Some(c as u8);
                }
            }
        }
    }
    None
}

/// Returns true when a lower numeric roll is strictly BETTER for this modifier
/// (e.g. Voices passive count, Flask `reduced Duration` / `increased Charges used`, downside stats).
fn is_lower_better_mod(lower: &str) -> bool {
    if is_voices_empty_passives_mod(lower) {
        return true;
    }
    if lower.contains("increased charges used") || lower.contains("increased mana cost") {
        return true;
    }
    if lower.contains("increased damage taken") && !lower.contains("enemies") {
        return true;
    }
    if lower.contains("reduced duration") || lower.contains("less duration") {
        return true;
    }
    if lower.contains("reduced movement speed")
        || lower.contains("reduced attack speed")
        || lower.contains("reduced cast speed")
        || lower.contains("reduced maximum life")
        || lower.contains("reduced maximum energy shield")
        || lower.contains("reduced global defences")
        || lower.contains("reduced armour")
        || lower.contains("reduced evasion")
        || lower.contains("reduced charge recovery")
    {
        return true;
    }
    if lower.contains("reduced effect")
        && !lower.contains("effect of curses")
        && !lower.contains("effect of shock")
        && !lower.contains("effect of chill")
        && !lower.contains("effect of ailments")
        && !lower.contains("effect of non-damaging")
        && !lower.contains("effect of freeze")
        && !lower.contains("effect of ignite")
    {
        return true;
    }
    false
}

/// Returns true for Unique items that ALWAYS drop corrupted in Path of Exile (so filtering
/// `corrupted: false` would always yield 0 listings).
fn is_always_corrupted_unique(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "forbidden flame"
            | "forbidden flesh"
            | "the adorned"
            | "skin of the lords"
            | "shadowstitch"
            | "glimpse of chaos"
            | "the utmost"
            | "blood of corruption"
            | "hands of the high templar"
            | "atziri's reign"
            | "maligaro's restraint"
    )
}

/// Complete Awakened PoE Trade `unique.fixedStats` table (all 62 variant-pool Unique entries in PoE,
/// stored as normalized `#`-templates). For any non-Foulborn Unique in this table:
/// - Explicit mods matching a `fixedStats` entry (e.g. `Watcher's Eye`'s `% ES / % Life / % Mana`,
///   `Sublime Vision`'s Aura Effect, `The Balance of Terror`'s All Res, `Split Personality`'s
///   `25% increased effect`, `Megalomaniac`'s `Adds # Passive Skills`) stay **unchecked** by default.
/// - Every other non-boilerplate Explicit mod is a **`Variant`** mod (`is_variant_mod = true`),
///   NEVER hidden as constant even when `min == max`, and **ALWAYS auto-checked**!
fn unique_fixed_stats(unique_name: &str) -> Option<&'static [&'static str]> {
    match unique_name.trim().to_ascii_lowercase().as_str() {
        // --- Variant Unique Jewels (all 21 entries from Awakened PoE Trade `items.ndjson`) ---
        "watcher's eye" => Some(&[
            "#% increased maximum energy shield",
            "#% increased maximum life",
            "#% increased maximum mana",
        ]),
        "sublime vision" => Some(&[
            "auras from your skills have #% increased effect on you",
            "#% increased effect of non-curse auras from your skills on enemies",
        ]),
        "the balance of terror" => Some(&["+#% to all elemental resistances"]),
        "the light of meaning"
        | "the perandus pact"
        | "bound by destiny"
        | "that which was taken"
        | "grand spectrum" => Some(&[]),
        "split personality" => Some(&[
            "this jewel's socket has #% increased effect per allocated passive skill between",
            "it and your class' starting location",
            "this jewel's socket has #% increased effect per allocated passive skill between it and your class' starting location",
        ]),
        "megalomaniac" => Some(&[
            "adds # passive skills",
            "added small passive skills grant nothing",
        ]),
        "voices" => Some(&["adds # jewel socket passive skills"]),
        // All 6 Timeless Jewels + all 5 Historic Abyss Eye Jewels
        "brutal restraint"
        | "elegant hubris"
        | "glorious vanity"
        | "heroic tragedy"
        | "lethal pride"
        | "militant faith"
        | "baleful dominion"
        | "destructive aspiration"
        | "extinguishing grasp"
        | "festering vengeance"
        | "reclaimed malevolence" => Some(&["historic"]),

        // --- All other Awakened PoE Trade `fixedStats` Variant Uniques ---
        "aul's uprising" => Some(&[
            "grants level # envy",
            "enemies within # metres grant #% increased flask charges",
            "hits against enemies within # metres have #% increased critical strike chance",
            "enemies within # metres have #% reduced stun and block recovery",
        ]),
        "beacon of madness" => Some(&[
            "grants level # embrace madness",
            "#% increased movement speed",
        ]),
        "cinderswallow urn" => Some(&[
            "+# to maximum charges",
            "recharges # charge when you consume an ignited corpse",
            "#% increased charges per use",
            "enemies ignited by you during effect take #% increased damage",
        ]),
        "circle of ambition" => Some(&["#% increased mana reservation efficiency of herald skills"]),
        "circle of anguish" => Some(&["adds # to # fire damage"]),
        "circle of fear" => Some(&["adds # to # cold damage"]),
        "circle of guilt" => Some(&["adds # to # physical damage", "+# to armour"]),
        "circle of nostalgia" => Some(&["adds # to # chaos damage", "+#% to chaos resistance"]),
        "circle of regret" => Some(&["adds # to # lightning damage"]),
        "doryani's delusion" => Some(&["+# to maximum life", "#% increased movement speed"]),
        "forbidden shako" => Some(&["+# to all attributes"]),
        "impresence" => Some(&[
            "gain maddening presence for # seconds when you kill a rare or unique enemy",
            "regenerate #% of life per second",
            "regenerate #% of energy shield per second",
            "#% increased stun and block recovery",
            "adds # to # cold damage",
            "adds # to # fire damage",
            "adds # to # lightning damage",
            "adds # to # physical damage",
        ]),
        "legacy of the rose" => Some(&[
            "#% increased physical damage",
            "#% increased cast speed",
            "+# to level of all spell skill gems",
            "gain # remembrance when you spend a total of # energy",
            "shield with no shaper memory summoned",
            "maximum # remembrance",
            "eldritch battery",
        ]),
        "pearl of tsoatha" => Some(&[
            "+#% to all elemental resistances",
            "#% increased elemental damage",
        ]),
        "precursor's emblem" => Some(&[
            "#% increased maximum energy shield",
            "#% increased maximum life",
        ]),
        "ralakesh's impatience" => Some(&[
            "+#% to cold resistance",
            "+#% to chaos resistance",
            "#% increased movement speed",
            "corrupted blood cannot be inflicted on you",
        ]),
        "replica dragonfang's flight" => Some(&[
            "+#% to all elemental resistances",
            "#% increased reservation efficiency of skills",
            "items and gems have #% increased attribute requirements",
        ]),
        "rotmother's mutiny" => Some(&[
            "+#% to all elemental resistances",
            "+#% to all maximum resistances",
            "#% increased light radius",
        ]),
        "screams of the desiccated" => Some(&["+# to intelligence", "+#% to chaos resistance"]),
        "skin of the lords" => Some(&[
            "sockets cannot be modified",
            "+# to level of socketed gems",
            "#% increased global defences",
            "you can only socket corrupted gems in this item",
        ]),
        "subsume the source" => Some(&[
            "#% increased explicit modifier magnitudes",
            "socketed rare abyssal jewels will be consumed",
            "one modifier from consumed jewels will be retained",
            "cannot have non-abyssal sockets",
        ]),
        "the covetous dark" => Some(&[
            "#% chance to blind enemies on hit",
            "blind you inflict is permanent",
        ]),
        "the dark monarch" => Some(&[
            "+# to maximum energy shield",
            "+# to level of all minion skill gems",
            "+#% to chaos resistance",
            "#% increased light radius",
        ]),
        "the first crest" => Some(&["this item is destroyed when applied to a sanctum"]),
        "the unseen hue" => Some(&[
            "#% increased attack and cast speed",
            "#% increased effect of non-damaging ailments",
        ]),
        "tombfist" => Some(&["#% increased attack speed"]),
        "triumvirate authority" => Some(&["+# to level of socketed vaal gems"]),
        "twisted wish" => Some(&[
            "ultimatum modifiers in your maps start a tier higher if possible",
            "ultimatum encounters in your maps get #% increased radius each round",
        ]),
        "vessel of vinktar" => Some(&[
            "#% increased charges per use",
            "shocks enemies within # metres during effect, causing #% increased damage taken",
            "you are shocked during effect, causing #% increased damage taken",
            "#% of lightning damage leeched as life during effect",
        ]),
        "volkuur's guidance" => Some(&[
            "#% less poison duration",
            "cold skills have #% chance to poison on hit",
            "fire skills have #% chance to poison on hit",
            "lightning skills have #% chance to poison on hit",
        ]),
        "vorana's march" => Some(&[
            "has no sockets",
            "triggers level # summon arbalists when equipped",
            "#% increased movement speed",
        ]),
        "zana's ingenuity" => Some(&[
            "#% increased cast speed",
            "#% increased maximum energy shield",
            "+#% to all elemental resistances",
        ]),
        _ => None,
    }
}

fn template_matches_fixed_stats(template: &str, fixed_list: &[&str]) -> bool {
    let stripped = template.strip_prefix('+').unwrap_or(template);
    fixed_list.iter().any(|&f| {
        let f_stripped = f.strip_prefix('+').unwrap_or(f);
        template == f || stripped == f_stripped
    })
}

/// Returns true for all Timeless Jewel & Historic Abyss Eye Jewel seed modifiers
/// (`StatBetter.NotComparable` in Awakened PoE Trade -> ALWAYS auto-checked with exact `min = max = seed`).
fn is_timeless_seed_mod(lower: &str) -> bool {
    lower.starts_with("bathed in the blood of ")
        || lower.starts_with("commanded leadership over ")
        || lower.starts_with("denoted service of ")
        || lower.starts_with("carved to glorify ")
        || lower.starts_with("commissioned ") && lower.contains(" coins to commemorate ")
        || lower.starts_with("remembrancing ") && lower.contains(" songworthy deeds by the line of ")
        || lower.starts_with("subjugating ") && lower.contains(" souls in the thrall of ")
        || lower.starts_with("binding ") && lower.contains(" souls to phylacteries to sustain ")
}

/// Non-searchable boilerplate / continuation lines on Unique Jewels that should never be
/// auto-checked (and continuation fragments that belong to the preceding multi-line Trade stat).
fn is_unique_continuation_fragment(lower: &str) -> bool {
    lower == "without being connected to your tree"
        || lower == "passage"
        || lower == "it and your class' starting location"
        || lower == "cannot have minions other than animated weapons"
}

fn is_unique_boilerplate_line(lower: &str) -> bool {
    lower == "historic"
        || lower.starts_with("limited to:")
        || lower.starts_with("passives in radius are conquered by ")
        || lower.starts_with("passives affected are conquered by ")
        || lower == "corrupted"
        || is_unique_continuation_fragment(lower)
}

/// Universal Awakened PoE Trade `FilterTag.Variant` / `NotComparable` / option explicit stats
/// that uniquely identify a Unique item's rolled variant even on Uniques without a `fixedStats` entry.
fn is_universal_variant_mod(lower: &str) -> bool {
    is_timeless_seed_mod(lower)
        || (lower.starts_with("allocates ") && lower.contains("if you have the matching modifier"))
        || lower.starts_with("allocates ")
        || lower.contains("while affected by ")
        || lower.contains("in radius of ") && lower.contains("can be allocated")
        || lower.starts_with("only affects passives in ")
        || lower.contains("in radius also grant")
        || lower.starts_with("1 added passive skill is ")
        || is_voices_empty_passives_mod(lower)
        || lower.contains("magic utility flasks constantly apply")
        || lower.contains("per grand spectrum")
        || lower.contains("per 10 devotion")
        || lower.contains("if you've cast ")
        || lower.starts_with("count as having maximum ")
        || (lower.starts_with("you have ") && lower.contains(" conflux for "))
        || (lower.starts_with("maximum number of ") && lower.ends_with(" is doubled"))
}

fn shorten_mod_label(raw: &str) -> String {
    let clean = strip_poe_markup(raw);
    let lower = clean.to_ascii_lowercase();
    if is_timeless_seed_mod(&lower) {
        if let Some(seed) = extract_mod_numbers(&clean).first().copied() {
            let leader = clean.split_whitespace().last().unwrap_or("Seed");
            return format!("{leader} #{}", seed.round() as i64);
        }
    }
    if let Some(notable) = clean.strip_prefix("1 Added Passive Skill is ") {
        return notable.trim().to_string();
    }
    if let Some(rest) = clean
        .strip_prefix("Passive Skills in Radius also grant: ")
        .or_else(|| clean.strip_prefix("Passive Skills in Radius also grant "))
        .or_else(|| clean.strip_prefix("Passives in Radius also grant: "))
        .or_else(|| clean.strip_prefix("Passives in Radius also grant "))
    {
        return format!("Radius: {}", rest.trim().replace("Resistance", "Res"));
    }
    if let Some(rest) = clean
        .strip_prefix("Passive Skills in Radius of ")
        .or_else(|| clean.strip_prefix("Passives in Radius of "))
    {
        if let Some(ks) = rest.split(" can be Allocated").next() {
            return format!("Radius: {}", ks.trim());
        }
    }
    if let Some(grant) = clean.strip_prefix("Added Small Passive Skills grant: ") {
        return shorten_mod_label(grant);
    }
    if let Some(rest) = clean.strip_prefix("Allocates ") {
        if let Some(notable) = rest.split(" if you have").next() {
            return format!("Allocates {}", notable.trim());
        }
    }
    let compact = clean
        .replace("to Level of all ", "")
        .replace("to Quality of all ", "Quality ")
        .replace("increased ", "")
        .replace("Damage over Time Multiplier", "DoT Multi")
        .replace("Critical Strike Multiplier", "Crit Multi")
        .replace("Critical Strike Chance", "Crit Chance")
        .replace("Energy Shield", "ES")
        .replace("Resistance", "Res")
        .replace("Resistances", "Res")
        .replace("Damage", "Dmg")
        .replace("Speed", "Spd")
        .replace("Skill Gems", "Gems")
        .replace(" during Effect", "")
        .replace("constantly apply their Flask Effects to you", "")
        .replace("Magic Utility Flasks", "Flasks");
    let trimmed = compact.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > 28 {
        let truncated: String = trimmed.chars().take(26).collect();
        format!("{}..", truncated.trim_end())
    } else {
        trimmed
    }
}

fn parse_property_numeric(item: &CharacterItem, prefix_lower: &str) -> Option<f64> {
    for p in &item.tooltip.properties {
        let l = p.to_ascii_lowercase();
        if let Some(rhs) = l.strip_prefix(prefix_lower) {
            if let Some(n) = extract_mod_numbers(rhs).first() {
                return Some(*n);
            }
        }
    }
    None
}

/// Parses one or more `min-max` damage pairs from a GGG weapon property line such as
/// `Physical Damage: 120-260 (augmented)` or `Elemental Damage: 40-80, 35-75` and returns
/// the summed average hit damage.
fn parse_weapon_damage_avg(item: &CharacterItem, prefix_lower: &str) -> f64 {
    let mut sum = 0.0_f64;
    for p in &item.tooltip.properties {
        let l = p.to_ascii_lowercase();
        if let Some(rhs) = l.strip_prefix(prefix_lower) {
            for seg in rhs.split(',') {
                let cleaned = seg.split('(').next().unwrap_or(seg).trim();
                let mut parts = cleaned.split('-');
                if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                    if let (Ok(lo), Ok(hi)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
                        if lo >= 0.0 && hi >= lo {
                            sum += (lo + hi) * 0.5;
                        }
                    }
                }
            }
        }
    }
    sum
}

/// Awakened PoE Trade `calc-q20.ts` multiplicative Quality normalization factor:
/// Trade Site always indexes Armour & Weapons at `max(20%, item_quality)` unless the item
/// carries a `Quality does not increase ...` Harvest enchant!
fn q20_scale_factor(item: &CharacterItem, for_weapon: bool) -> f64 {
    let suppress_phrase = if for_weapon {
        "quality does not increase physical damage"
    } else {
        "quality does not increase defences"
    };
    if item
        .tooltip
        .enchant_mods
        .iter()
        .any(|e| e.to_ascii_lowercase().contains(suppress_phrase))
    {
        return 1.0;
    }
    let cur_q = parse_property_numeric(item, "quality:").unwrap_or(0.0).clamp(0.0, 50.0);
    let target_q = cur_q.max(20.0);
    (1.0 + target_q / 100.0) / (1.0 + cur_q / 100.0)
}

/// Awakened PoE Trade `item-property.ts:isPdpsImportant` — weapon classes where Physical DPS is
/// a primary value axis (Bows, Axes, Swords, Warstaves).
fn is_pdps_important_weapon(item: &CharacterItem) -> bool {
    let base_l = item.base_type.to_ascii_lowercase();
    let prop_match = item.tooltip.properties.iter().any(|p| {
        let l = p.to_ascii_lowercase();
        l.contains("bow")
            || l.contains("axe")
            || l.contains("sword")
            || l.contains("warstaff")
    });
    prop_match
        || base_l.contains("bow")
        || base_l.contains("axe")
        || base_l.contains("sword")
        || base_l.contains("warstaff")
        || base_l.contains("quarterstaff")
}

/// Awakened PoE Trade `item-property.ts:WEAPON_STATS` — local weapon modifiers already folded
/// into Q20 `Total DPS` / `Physical DPS` / `Elemental DPS` / `APS` / `Crit`.
fn is_local_weapon_dps_mod(lower: &str) -> bool {
    (lower.starts_with("adds ")
        && (lower.ends_with(" physical damage")
            || lower.ends_with(" fire damage")
            || lower.ends_with(" cold damage")
            || lower.ends_with(" lightning damage"))
        && !lower.contains(" to spells")
        && !lower.contains(" to attacks"))
        || lower.ends_with("% increased physical damage")
        || lower.ends_with("% increased attack speed")
        || lower.ends_with("% increased critical strike chance")
}

/// Awakened PoE Trade `create-item-filters.ts:378` Cluster Jewel `ilvl` floor brackets `[1, 50, 68, 75, 84]`.
fn floor_cluster_ilvl_bracket(ilvl: u16) -> u16 {
    if ilvl >= 84 {
        84
    } else if ilvl >= 75 {
        75
    } else if ilvl >= 68 {
        68
    } else if ilvl >= 50 {
        50
    } else {
        1
    }
}

/// Awakened PoE Trade `pathofexile-trade.ts:INFLUENCE_PSEUDO_TEXT` mapping.
fn influence_pseudo_id(raw_inf: &str) -> Option<(&'static str, &'static str)> {
    match raw_inf.trim().to_ascii_lowercase().as_str() {
        "shaper" => Some(("Has Shaper Influence", "pseudo.pseudo_has_shaper_influence")),
        "elder" => Some(("Has Elder Influence", "pseudo.pseudo_has_elder_influence")),
        "crusader" => Some(("Has Crusader Influence", "pseudo.pseudo_has_crusader_influence")),
        "hunter" => Some(("Has Hunter Influence", "pseudo.pseudo_has_hunter_influence")),
        "redeemer" => Some(("Has Redeemer Influence", "pseudo.pseudo_has_redeemer_influence")),
        "warlord" => Some(("Has Warlord Influence", "pseudo.pseudo_has_warlord_influence")),
        _ => None,
    }
}

/// All 98 Golden Oil & Silver Oil Anointment notables from Awakened PoE Trade (`stats.ndjson` /
/// `pseudo/anointments.ts`). Uncorrupted Amulets/Rings only auto-check anointments requiring a
/// Golden or Silver Oil (cheap Clear..Opalescent anointments stay unchecked by default).
const EXPENSIVE_ANOINTMENTS: &[&str] = &[
    "anointed flesh",
    "arcane capacitor",
    "arcane expanse",
    "art of the gladiator",
    "aspect of stone",
    "assassination",
    "atrophy",
    "barbarism",
    "bloodless",
    "born to fight",
    "breath of flames",
    "breath of lightning",
    "brutal blade",
    "brutal skewering",
    "champion of the cause",
    "charisma",
    "claws of the falcon",
    "cleansed thoughts",
    "constitution",
    "crusader",
    "defiant stand",
    "dirty techniques",
    "disciple of the slaughter",
    "disemboweling",
    "dismembering",
    "doom cast",
    "druidic rite",
    "endurance",
    "enduring bond",
    "essence surge",
    "ethereal feast",
    "faith and steel",
    "fingers of frost",
    "foresight",
    "glory of command",
    "golem commander",
    "golem's blood",
    "goliath",
    "growth and decay",
    "harsh lessons",
    "hasty demise",
    "heart and soul",
    "heart of flame",
    "heart of ice",
    "heart of oak",
    "heart of the warrior",
    "heart of thunder",
    "influence",
    "insightfulness",
    "inveterate",
    "jagged wounds",
    "lava lash",
    "leader of the pack",
    "lust for carnage",
    "mana flows",
    "master of blades",
    "measured fury",
    "natural authority",
    "nightstalker",
    "no forgiveness",
    "nomadic teachings",
    "presage",
    "prismatic skin",
    "quick recovery",
    "rallying icon",
    "ravenous horde",
    "reflexes",
    "renowned deeds",
    "revenge of the hunted",
    "sanctum of thought",
    "savage wounds",
    "savagery",
    "season of ice",
    "selective precision",
    "settling ash",
    "shining justice",
    "snowforged",
    "soul of steel",
    "spirit of war",
    "spiritual aid",
    "spiritual command",
    "steadfast",
    "steeped in the profane",
    "survivalist",
    "swift venoms",
    "tenacity",
    "thrill of battle",
    "tranquility",
    "tribal fury",
    "trick shot",
    "unnatural calm",
    "veteran soldier",
    "veteran's wrath",
    "vitality void",
    "void barrier",
    "whispers of doom",
    "wild hunger",
    "written in blood",
];

fn is_expensive_anointment(notable: &str) -> bool {
    let key = notable.trim().to_ascii_lowercase();
    EXPENSIVE_ANOINTMENTS.binary_search(&key.as_str()).is_ok()
}

/// Awakened PoE Trade `pseudo/index.ts` aggregator for non-Unique gear:
/// Combines split resistances, life+strength, attributes, spell crit, and elemental/spell damage
/// across Implicit/Fractured/Explicit/Crafted mods into official GGG `pseudo.*` Trade filters,
/// and marks constituent single-stat lines as superseded (`priority <= 32`) so auto-selection
/// queries broad market comparables instead of over-specific single-element splits!
fn synthesize_apt_pseudo_mods(
    item: &CharacterItem,
    mods: &mut Vec<CheckableQueryMod>,
    is_armour_slot: bool,
) {
    let mut ele_res_sum = 0.0_f64;
    let mut ele_res_idxs: Vec<usize> = Vec::new();
    let mut ele_res_non_crafted = false;

    let mut chaos_res_sum = 0.0_f64;
    let mut chaos_res_idxs: Vec<usize> = Vec::new();
    let mut chaos_res_all_crafted = true;

    let mut flat_life_sum = 0.0_f64;
    let mut has_direct_life = false;
    let mut life_idxs: Vec<usize> = Vec::new();

    let mut str_sum = 0.0_f64;
    let mut str_count = 0usize;
    let mut str_idxs: Vec<usize> = Vec::new();

    let mut dex_sum = 0.0_f64;
    let mut dex_count = 0usize;
    let mut dex_idxs: Vec<usize> = Vec::new();

    let mut int_sum = 0.0_f64;
    let mut int_count = 0usize;
    let mut int_idxs: Vec<usize> = Vec::new();

    let mut spell_crit_sum = 0.0_f64;
    let mut has_spell_crit = false;
    let mut spell_crit_count = 0usize;

    let mut global_es_flat_sum = 0.0_f64;
    let mut global_es_flat_count = 0usize;

    let mut ele_dmg_base = 0.0_f64;
    let mut cold_dmg_sum = 0.0_f64;
    let mut has_cold_dmg = false;
    let mut fire_dmg_sum = 0.0_f64;
    let mut has_fire_dmg = false;
    let mut light_dmg_sum = 0.0_f64;
    let mut has_light_dmg = false;
    let mut spell_dmg_sum = 0.0_f64;
    let mut spell_dmg_count = 0usize;

    for (idx, m) in mods.iter().enumerate() {
        if !matches!(
            m.kind,
            QueryModKind::Implicit
                | QueryModKind::Fractured
                | QueryModKind::Explicit
                | QueryModKind::Crafted
        ) {
            continue;
        }
        let Some(v) = m.rolled_value else {
            continue;
        };
        if v <= 0.0 {
            continue;
        }
        let t = m.template.strip_prefix('+').unwrap_or(&m.template);
        let non_crafted = m.kind != QueryModKind::Crafted;

        // 1. Resistances (`RESISTANCES_INFO` from `pseudo/index.ts`)
        match t {
            "#% to all resistances" => {
                ele_res_sum += v * 3.0;
                ele_res_idxs.push(idx);
                ele_res_non_crafted |= non_crafted;
                chaos_res_sum += v;
                chaos_res_idxs.push(idx);
                if non_crafted {
                    chaos_res_all_crafted = false;
                }
            }
            "#% to all elemental resistances" => {
                ele_res_sum += v * 3.0;
                ele_res_idxs.push(idx);
                ele_res_non_crafted |= non_crafted;
            }
            "#% to fire and lightning resistances"
            | "#% to fire and cold resistances"
            | "#% to cold and lightning resistances" => {
                ele_res_sum += v * 2.0;
                ele_res_idxs.push(idx);
                ele_res_non_crafted |= non_crafted;
            }
            "#% to fire resistance" | "#% to cold resistance" | "#% to lightning resistance" => {
                ele_res_sum += v;
                ele_res_idxs.push(idx);
                ele_res_non_crafted |= non_crafted;
            }
            "#% to fire and chaos resistances"
            | "#% to cold and chaos resistances"
            | "#% to lightning and chaos resistances" => {
                ele_res_sum += v;
                ele_res_idxs.push(idx);
                ele_res_non_crafted |= non_crafted;
                chaos_res_sum += v;
                chaos_res_idxs.push(idx);
                if non_crafted {
                    chaos_res_all_crafted = false;
                }
            }
            "#% to chaos resistance" => {
                chaos_res_sum += v;
                chaos_res_idxs.push(idx);
                if non_crafted {
                    chaos_res_all_crafted = false;
                }
            }
            // 2. Attributes & Life (`ATTRIBUTES_INFO` + `+# total maximum Life`)
            "# to all attributes" => {
                str_sum += v;
                str_count += 1;
                dex_sum += v;
                dex_count += 1;
                int_sum += v;
                int_count += 1;
                flat_life_sum += v * 0.5;
            }
            "# to strength" => {
                str_sum += v;
                str_count += 1;
                str_idxs.push(idx);
                flat_life_sum += v * 0.5;
            }
            "# to dexterity" => {
                dex_sum += v;
                dex_count += 1;
                dex_idxs.push(idx);
            }
            "# to intelligence" => {
                int_sum += v;
                int_count += 1;
                int_idxs.push(idx);
            }
            "# to strength and dexterity" => {
                str_sum += v;
                str_count += 1;
                dex_sum += v;
                dex_count += 1;
                flat_life_sum += v * 0.5;
            }
            "# to strength and intelligence" => {
                str_sum += v;
                str_count += 1;
                int_sum += v;
                int_count += 1;
                flat_life_sum += v * 0.5;
            }
            "# to dexterity and intelligence" => {
                dex_sum += v;
                dex_count += 1;
                int_sum += v;
                int_count += 1;
            }
            "# to maximum life" => {
                has_direct_life = true;
                flat_life_sum += v;
                life_idxs.push(idx);
            }
            "# to maximum energy shield" if !is_armour_slot => {
                global_es_flat_sum += v;
                global_es_flat_count += 1;
            }
            // 3. Spell Crit & Damage combinations
            "#% increased critical strike chance for spells"
            | "#% increased spell critical strike chance" => {
                has_spell_crit = true;
                spell_crit_sum += v;
                spell_crit_count += 1;
            }
            "#% increased global critical strike chance" => {
                spell_crit_sum += v;
                spell_crit_count += 1;
            }
            "#% increased elemental damage" => {
                ele_dmg_base += v;
            }
            "#% increased cold damage" => {
                has_cold_dmg = true;
                cold_dmg_sum += v;
            }
            "#% increased fire damage" => {
                has_fire_dmg = true;
                fire_dmg_sum += v;
            }
            "#% increased lightning damage" => {
                has_light_dmg = true;
                light_dmg_sum += v;
            }
            "#% increased spell damage" => {
                spell_dmg_sum += v;
                spell_dmg_count += 1;
            }
            _ => {}
        }
    }

    let mut pseudos: Vec<CheckableQueryMod> = Vec::new();
    let mut pseq = 0usize;
    let mut push_pseudo = |trade_hash: &str, text: String, short: String, val: f64, priority: u8| {
        let floor_v = awakened_percent_roll_floor(val);
        let exact_v = val.floor();
        let exact_lower = text.to_ascii_lowercase();
        let tmpl = normalize_trade_template(&text);
        pseudos.push(CheckableQueryMod {
            id: format!("{}:p{pseq}", item.id),
            kind: QueryModKind::Pseudo,
            raw_text: text,
            short_label: short,
            template: tmpl,
            exact_lower,
            trade_hash: Some(trade_hash.to_string()),
            rolled_value: Some(exact_v),
            roll_min: None,
            roll_max: None,
            is_max_roll: false,
            is_constant_unique_mod: false,
            is_variant_mod: false,
            is_timeless_seed: false,
            range_min: Some(floor_v),
            range_max: None,
            exact_min: Some(exact_v),
            exact_max: None,
            exact_roll: false,
            option_text: None,
            priority,
            selected: false,
            auto_selected: false,
        });
        pseq += 1;
    };

    // Emit `+#% total Elemental Resistance` (always beats split Fire/Cold/Lightning on Rares!)
    if ele_res_sum >= 24.0 && (ele_res_idxs.len() >= 2 || ele_res_sum >= 36.0) {
        let prio = if !ele_res_non_crafted {
            42
        } else if ele_res_sum >= 70.0 {
            86
        } else if ele_res_sum >= 45.0 {
            78
        } else {
            64
        };
        let v_i = ele_res_sum.round() as i64;
        push_pseudo(
            "pseudo.pseudo_total_elemental_resistance",
            format!("+{v_i}% total Elemental Resistance"),
            format!("+{v_i}% Ele Res"),
            ele_res_sum,
            prio,
        );
        // Demote raw constituent single/dual elemental res lines so auto-selection prefers the pseudo total
        for idx in ele_res_idxs {
            if !mods[idx].raw_text.to_ascii_lowercase().contains("chaos") {
                mods[idx].priority = mods[idx].priority.min(34);
            }
        }
    }

    // Emit `+#% total to Chaos Resistance` (APT: hidden/unchecked if ONLY a single Crafted source!)
    if chaos_res_sum >= 12.0 {
        let single_crafted = chaos_res_idxs.len() == 1 && chaos_res_all_crafted;
        let prio = if single_crafted {
            32
        } else if chaos_res_sum >= 24.0 {
            83
        } else {
            74
        };
        let v_i = chaos_res_sum.round() as i64;
        push_pseudo(
            "pseudo.pseudo_total_chaos_resistance",
            format!("+{v_i}% total to Chaos Resistance"),
            format!("+{v_i}% Chaos Res"),
            chaos_res_sum,
            prio,
        );
        for idx in chaos_res_idxs {
            mods[idx].priority = mods[idx].priority.min(34);
        }
    }

    // Emit `+# total maximum Life` (flat Life + 0.5 * Strength, matching APT `pseudo/index.ts:120`)
    if has_direct_life && flat_life_sum >= 40.0 {
        let prio = if flat_life_sum >= 80.0 {
            84
        } else if flat_life_sum >= 55.0 {
            76
        } else {
            58
        };
        let v_i = flat_life_sum.floor() as i64;
        push_pseudo(
            "pseudo.pseudo_total_life",
            format!("+{v_i} total maximum Life"),
            format!("+{v_i} Life"),
            flat_life_sum.floor(),
            prio,
        );
        for idx in life_idxs {
            mods[idx].priority = mods[idx].priority.min(34);
        }
    }

    // Total Attributes (when combined from 2+ sources or large single roll >= 48)
    for (sum, cnt, idxs, hash, label, short) in [
        (
            str_sum,
            str_count,
            str_idxs,
            "pseudo.pseudo_total_strength",
            "total to Strength",
            "Str",
        ),
        (
            dex_sum,
            dex_count,
            dex_idxs,
            "pseudo.pseudo_total_dexterity",
            "total to Dexterity",
            "Dex",
        ),
        (
            int_sum,
            int_count,
            int_idxs,
            "pseudo.pseudo_total_intelligence",
            "total to Intelligence",
            "Int",
        ),
    ] {
        if sum >= 45.0 && cnt >= 2 {
            let v_i = sum.round() as i64;
            let prio = if sum >= 55.0 { 76 } else { 64 };
            push_pseudo(
                hash,
                format!("+{v_i} {label}"),
                format!("+{v_i} {short}"),
                sum,
                prio,
            );
            for idx in idxs {
                mods[idx].priority = mods[idx].priority.min(34);
            }
        }
    }

    // Multi-source Spell Crit, Elemental Damage, Spell Damage, and Global Flat ES
    if has_spell_crit && spell_crit_count >= 2 {
        let v_i = spell_crit_sum.round() as i64;
        push_pseudo(
            "pseudo.pseudo_critical_strike_chance_for_spells",
            format!("+{v_i}% total Critical Strike Chance for Spells"),
            format!("+{v_i}% Spell Crit"),
            spell_crit_sum,
            80,
        );
    }
    if has_cold_dmg && ele_dmg_base > 0.0 {
        let tot = cold_dmg_sum + ele_dmg_base;
        let v_i = tot.round() as i64;
        push_pseudo(
            "pseudo.pseudo_increased_cold_damage",
            format!("{v_i}% increased Cold Damage (total)"),
            format!("{v_i}% Cold Dmg"),
            tot,
            85,
        );
    }
    if has_fire_dmg && ele_dmg_base > 0.0 {
        let tot = fire_dmg_sum + ele_dmg_base;
        let v_i = tot.round() as i64;
        push_pseudo(
            "pseudo.pseudo_increased_fire_damage",
            format!("{v_i}% increased Fire Damage (total)"),
            format!("{v_i}% Fire Dmg"),
            tot,
            85,
        );
    }
    if has_light_dmg && ele_dmg_base > 0.0 {
        let tot = light_dmg_sum + ele_dmg_base;
        let v_i = tot.round() as i64;
        push_pseudo(
            "pseudo.pseudo_increased_lightning_damage",
            format!("{v_i}% increased Lightning Damage (total)"),
            format!("{v_i}% Light Dmg"),
            tot,
            85,
        );
    }
    if spell_dmg_count >= 2 {
        let v_i = spell_dmg_sum.round() as i64;
        push_pseudo(
            "pseudo.pseudo_increased_spell_damage",
            format!("{v_i}% increased Spell Damage (total)"),
            format!("{v_i}% Spell Dmg"),
            spell_dmg_sum,
            86,
        );
    }
    if !is_armour_slot && global_es_flat_count >= 2 && global_es_flat_sum >= 35.0 {
        let v_i = global_es_flat_sum.round() as i64;
        push_pseudo(
            "pseudo.pseudo_total_energy_shield",
            format!("+{v_i} total maximum Energy Shield"),
            format!("+{v_i} ES"),
            global_es_flat_sum,
            78,
        );
    }

    if !pseudos.is_empty() {
        // Insert synthesized `[PSEUDO]` rows right after property rows and before Enchant/Implicit/Explicit!
        let insert_pos = mods
            .iter()
            .position(|m| !m.kind.is_property_kind())
            .unwrap_or(mods.len());
        mods.splice(insert_pos..insert_pos, pseudos);
    }
}

/// Awakened PoE Trade's `percentRoll` (`-10%` of value for Rares / unbounded stats).
fn awakened_percent_roll_floor(val: f64) -> f64 {
    if val <= 0.0 {
        return val;
    }
    if val <= 6.0 && (val - val.round()).abs() < 0.01 {
        return val;
    }
    if val < 10.0 && (val - val.round()).abs() >= 0.01 {
        ((val * 0.90) * 10.0).floor() / 10.0
    } else {
        (val * 0.90).floor().max(1.0)
    }
}

/// Awakened PoE Trade's `percentRollDelta` (`-10%` of `roll_max - roll_min` span on Uniques).
fn awakened_percent_roll_delta_floor(val: f64, roll_min: f64, roll_max: f64) -> f64 {
    let span = (roll_max - roll_min).max(0.0);
    if span <= 1e-6 {
        return val;
    }
    let res = (val - span * 0.10).max(roll_min);
    if val < 10.0 && (val - val.round()).abs() >= 0.01 {
        (res * 10.0).floor() / 10.0
    } else {
        res.floor().max(roll_min.floor())
    }
}

fn awakened_percent_roll_delta_ceil(val: f64, roll_min: f64, roll_max: f64) -> f64 {
    let span = (roll_max - roll_min).max(0.0);
    if span <= 1e-6 {
        return val;
    }
    let res = (val + span * 0.10).min(roll_max);
    if val < 10.0 && (val - val.round()).abs() >= 0.01 {
        (res * 10.0).ceil() / 10.0
    } else {
        res.ceil().min(roll_max.ceil())
    }
}

struct ModScoreResult {
    priority: u8,
    rolled_value: Option<f64>,
    range_min: Option<f64>,
    range_max: Option<f64>,
    exact_min: Option<f64>,
    exact_max: Option<f64>,
    exact_roll: bool,
    option_text: Option<String>,
    template: String,
}

/// Scores any Path of Exile modifier (`1..=100`) and computes Awakened-grade range + exact bounds.
#[allow(clippy::too_many_arguments)]
fn score_mod_line(
    clean: &str,
    kind: QueryModKind,
    is_unique: bool,
    is_cluster: bool,
    is_flask: bool,
    used_enkindling: bool,
    has_total_defence_checked: bool,
    has_weapon_dps_checked: bool,
    is_corrupted_or_mirrored: bool,
    is_talisman: bool,
) -> ModScoreResult {
    let lower = clean.to_ascii_lowercase();

    // Timeless / Historic Jewel seed modifier (`StatBetter.NotComparable` in Awakened PoE Trade):
    // MUST match exact seed number (`min = seed, max = seed`), NEVER loosened with `-10%`!
    if is_unique && kind == QueryModKind::Explicit && is_timeless_seed_mod(&lower) {
        let seed = extract_mod_numbers(clean).first().copied();
        return ModScoreResult {
            priority: 100,
            rolled_value: seed,
            range_min: seed,
            range_max: seed,
            exact_min: seed,
            exact_max: seed,
            exact_roll: true,
            option_text: None,
            template: normalize_trade_template(clean),
        };
    }

    // Forbidden Flame / Forbidden Flesh — resolved directly via exact literal pipe-ID (`explicit.stat_...|id`)
    if lower.starts_with("allocates ") && lower.contains("if you have the matching modifier") {
        return ModScoreResult {
            priority: 99,
            rolled_value: None,
            range_min: None,
            range_max: None,
            exact_min: None,
            exact_max: None,
            exact_roll: false,
            option_text: None,
            template: normalize_trade_template(clean),
        };
    }

    // Impossible Escape, Thread of Hope ring size, The Dark Monarch, Conflux — non-numeric exact-literal Variant stats
    if is_unique
        && kind == QueryModKind::Explicit
        && ((lower.contains("in radius of ") && lower.contains("can be allocated"))
            || lower.starts_with("only affects passives in ")
            || (lower.starts_with("maximum number of ") && lower.ends_with(" is doubled"))
            || (lower.starts_with("you have ") && lower.contains(" conflux for ")))
    {
        return ModScoreResult {
            priority: 98,
            rolled_value: None,
            range_min: None,
            range_max: None,
            exact_min: None,
            exact_max: None,
            exact_roll: false,
            option_text: None,
            template: normalize_trade_template(clean),
        };
    }

    // Amulet / Ring Anointment (`Allocates <Notable>` enchant — Awakened `pseudo/anointments.ts`):
    // - Talismans & Golden/Silver Oil anointments -> auto-checked (`priority = 88..90`)
    // - Corrupted/Mirrored items (require Tainted Oil to re-anoint) -> checkable (`priority = 52`)
    // - Uncorrupted cheap Clear..Opalescent Oil anointments -> unchecked (`priority = 25`)
    if let Some(rest) = clean.strip_prefix("Allocates ") {
        let opt = rest.trim();
        if !opt.is_empty() {
            let prio = if kind != QueryModKind::Enchant {
                92
            } else if is_talisman {
                90
            } else if is_expensive_anointment(opt) {
                88
            } else if is_corrupted_or_mirrored {
                52
            } else {
                25
            };
            return ModScoreResult {
                priority: prio,
                rolled_value: None,
                range_min: None,
                range_max: None,
                exact_min: None,
                exact_max: None,
                exact_roll: false,
                option_text: Some(opt.to_string()),
                template: "allocates #".to_string(),
            };
        }
    }

    // Non-Unique Cluster Jewel Notables & Enchants (Awakened `applyClusterJewelRules`: `rarity !== Unique`)
    if !is_unique && is_cluster {
        if lower.starts_with("adds ") && lower.ends_with(" passive skills") {
            let n = extract_mod_numbers(clean).first().copied();
            let (r_min, r_max, e_min, e_max) = match n.map(|v| v.round() as i32) {
                // Awakened PoE Trade: 4 -> <= 5; 5 -> <= 5 (or = 5 exact); 2/8/9 -> <= n;
                // 3/6/10/11/12 -> >= n (e.g. 12-passive ilvl 84 minion/attribute cluster!)
                Some(4) => (None, Some(5.0), None, Some(4.0)),
                Some(5) => (None, Some(5.0), Some(5.0), Some(5.0)),
                Some(3 | 6 | 10 | 11 | 12) => (n, None, n, None),
                _ => (None, n, None, n),
            };
            return ModScoreResult {
                priority: 99,
                rolled_value: n,
                range_min: r_min,
                range_max: r_max,
                exact_min: e_min,
                exact_max: e_max,
                exact_roll: !matches!(n.map(|v| v.round() as i32), Some(4 | 5)),
                option_text: None,
                template: normalize_trade_template(clean),
            };
        }
        if lower.starts_with("added small passive skills grant:") {
            return ModScoreResult {
                priority: 98,
                rolled_value: None,
                range_min: None,
                range_max: None,
                exact_min: None,
                exact_max: None,
                exact_roll: false,
                option_text: None,
                template: normalize_trade_template(clean),
            };
        }
        if lower.starts_with("1 added passive skill is ") {
            return ModScoreResult {
                priority: 96,
                rolled_value: None,
                range_min: None,
                range_max: None,
                exact_min: None,
                exact_max: None,
                exact_roll: false,
                option_text: None,
                template: normalize_trade_template(clean),
            };
        }
    }

    let template = normalize_trade_template(clean);
    let nums = extract_mod_numbers(clean);
    let val = if nums.len() >= 2 && template.contains("# to #") && lower.contains(" damage") {
        Some((nums[0] + nums[1]) * 0.5)
    } else {
        nums.first().copied()
    };

    // Awakened Flask Rules (Enkindling vs Instilling enchants + Magic Flask prefixes/suffixes)
    if is_flask {
        if kind == QueryModKind::Enchant {
            if lower == "gains no charges during flask effect" {
                return ModScoreResult {
                    priority: 92,
                    rolled_value: None,
                    range_min: None,
                    range_max: None,
                    exact_min: None,
                    exact_max: None,
                    exact_roll: false,
                    option_text: None,
                    template,
                };
            }
            if used_enkindling && (lower.contains("increased effect") || lower.contains("increased duration")) {
                let is_max = val.is_some_and(|v| lower.contains("increased effect") && v >= 70.0);
                let r_min = val.map(awakened_percent_roll_floor);
                return ModScoreResult {
                    priority: if is_max { 97 } else { 94 },
                    rolled_value: val,
                    range_min: r_min,
                    range_max: None,
                    exact_min: val,
                    exact_max: None,
                    exact_roll: is_max || val.is_some_and(|v| v >= 68.0),
                    option_text: None,
                    template,
                };
            }
            // Instilling Orb enchants (`Used when...`, `Reused at the end...`): unchecked by default
            // matching Awakened `applyFlaskRules`!
            return ModScoreResult {
                priority: 30,
                rolled_value: val,
                range_min: val.map(awakened_percent_roll_floor),
                range_max: None,
                exact_min: val,
                exact_max: None,
                exact_roll: false,
                option_text: None,
                template,
            };
        }

        if !is_unique && matches!(kind, QueryModKind::Explicit | QueryModKind::Crafted) {
            // Downside companion lines on Magic flasks (`33% reduced Duration`, `increased Charges used`):
            // unchecked by default, properly bounded if the user checks them!
            if is_lower_better_mod(&lower) {
                let r_max = val.map(|v| (v * 1.10).ceil());
                return ModScoreResult {
                    priority: 32,
                    rolled_value: val,
                    range_min: None,
                    range_max: r_max,
                    exact_min: None,
                    exact_max: val,
                    exact_roll: false,
                    option_text: None,
                    template,
                };
            }
            // Valuable Magic Flask explicit prefix (`25% increased effect`, `Gain # Charges when Hit`,
            // `increased Charge Recovery`) and `during Effect` suffixes!
            let is_top_flask_mod = lower.contains("increased effect")
                || lower.contains("during effect")
                || lower.contains("gain ") && lower.contains("charge")
                || lower.contains("charge recovery")
                || lower.contains("reduced charges used")
                || lower.contains("instant recovery")
                || lower.contains("immunity to ");
            let is_t1_effect = lower == "25% increased effect" || lower.contains("25% increased effect");
            let r_min = val.map(awakened_percent_roll_floor);
            return ModScoreResult {
                priority: if is_t1_effect {
                    95
                } else if is_top_flask_mod {
                    88
                } else {
                    62
                },
                rolled_value: val,
                range_min: r_min,
                range_max: None,
                exact_min: val,
                exact_max: None,
                exact_roll: is_t1_effect || val.is_some_and(|v| v <= 6.0 && (v - v.round()).abs() < 0.01),
                option_text: None,
                template,
            };
        }
    }

    let is_local_armour_def = !is_unique
        && has_total_defence_checked
        && matches!(
            kind,
            QueryModKind::Explicit | QueryModKind::Crafted | QueryModKind::Fractured
        )
        && (lower.contains("to maximum energy shield")
            || lower.contains("increased energy shield")
            || lower.contains("to armour")
            || lower.contains("increased armour")
            || lower.contains("to evasion rating")
            || lower.contains("increased evasion rating")
            || lower.contains("to ward")
            || lower.contains("increased ward")
            || lower.contains("increased armour and energy shield")
            || lower.contains("increased evasion and energy shield")
            || lower.contains("increased armour and evasion")
            || lower.contains("increased armour, evasion and energy shield"));

    let is_local_weapon_dps = !is_unique
        && has_weapon_dps_checked
        && matches!(
            kind,
            QueryModKind::Explicit | QueryModKind::Crafted | QueryModKind::Fractured
        )
        && is_local_weapon_dps_mod(&lower);

    let mut priority: u8 = if is_voices_empty_passives_mod(&lower)
        || lower.contains("magic utility flasks constantly apply")
    {
        99
    } else if lower.starts_with("1 added passive skill is ")
        || lower.contains("in radius also grant")
        || lower.contains("per grand spectrum")
        || lower.contains("per 10 devotion")
        || lower.contains("if you've cast ")
        || lower.starts_with("count as having maximum ")
        || lower.contains("to level of all ")
        || lower.contains("to level of socketed ")
    {
        96
    } else if lower.contains("to quality of all ") || lower.contains("to quality of socketed ") {
        94
    } else if lower.contains("while affected by ")
        || lower.contains("to drop as divine")
        || lower.contains("receive divine orbs instead")
        || lower.contains("receive exalted orbs instead")
        || (lower.contains("in heist") && lower.contains("duplicate"))
    {
        92
    } else if (lower.starts_with("grants level ") && lower.contains(" aspect of "))
        || (lower.contains("to maximum ") && lower.contains("resistance"))
        || lower.contains("all maximum elemental resistances")
        || lower.contains("reservation efficiency")
        || lower.contains("additional curse")
        || lower.contains("additional projectile")
        || lower.contains("additional arrow")
        || lower.contains("effect of your flasks")
        || lower.contains("increased effect of flasks")
        || lower.contains("increased effect of non-curse auras")
        || lower.contains("trigger a socketed spell")
        || lower.contains("action speed")
        || (lower.contains("inflict ") && lower.contains("exposure"))
        || lower.contains("chance to unnerve")
        || lower.contains("chance to intimidate")
    {
        88
    } else if lower.contains("suppress spell damage") {
        87
    } else if lower.contains("take ") && lower.contains("increased damage") {
        74
    } else if !is_local_weapon_dps
        && (lower.contains("increased cold damage")
            || lower.contains("increased fire damage")
            || lower.contains("increased lightning damage")
            || lower.contains("increased chaos damage")
            || lower.contains("increased physical damage")
            || lower.contains("increased elemental damage")
            || lower.contains("increased spell damage")
            || lower.contains("increased attack damage")
            || lower.contains("increased minion damage")
            || lower.contains("increased damage")
            || lower.contains("more damage"))
    {
        84
    } else if lower.contains("critical strike multiplier")
        || lower.contains("damage over time multiplier")
        || lower.contains("penetrates ")
    {
        82
    } else if (!is_local_weapon_dps && lower.contains("increased attack speed"))
        || lower.contains("increased cast speed")
        || lower.contains("increased movement speed")
        || (lower.contains("chaos resistance") && val.unwrap_or(0.0) >= 20.0)
    {
        80
    } else if !is_local_armour_def
        && (lower.contains("increased maximum energy shield")
            || lower.contains("increased maximum life"))
    {
        76
    } else if !is_local_armour_def && lower.contains("to maximum life") && val.unwrap_or(0.0) >= 65.0
    {
        78
    } else if lower.contains("all elemental resistances") && val.unwrap_or(0.0) >= 12.0 {
        76
    } else if lower.contains("resistance") && val.unwrap_or(0.0) >= 35.0 {
        72
    } else if !is_local_armour_def
        && (lower.contains("to maximum energy shield")
            || lower.contains("to maximum life")
            || lower.contains("increased energy shield")
            || lower.contains("increased armour")
            || lower.contains("increased evasion"))
    {
        64
    } else if (lower.contains("to strength")
        || lower.contains("to dexterity")
        || lower.contains("to intelligence")
        || lower.contains("to all attributes"))
        && val.unwrap_or(0.0) >= 40.0
    {
        70
    } else if !is_local_weapon_dps && (lower.contains("critical strike chance") || lower.contains("resistance")) {
        56
    } else if is_local_armour_def || is_local_weapon_dps {
        30
    } else if nums.is_empty() {
        28
    } else {
        38
    };

    // Fractured mods on Rares are huge value anchors; Crafted mods stay unchecked by default
    if kind == QueryModKind::Fractured && !is_local_armour_def && !is_local_weapon_dps {
        priority = priority.saturating_add(12).min(97);
    } else if kind == QueryModKind::Crafted {
        priority = priority.min(45);
    } else if kind == QueryModKind::Implicit && !is_unique && priority >= 74 {
        priority = priority.saturating_add(4).min(93);
    }

    let lower_better = is_lower_better_mod(&lower);
    let (range_min, range_max, exact_min, exact_max, exact_roll) = match val {
        None => (None, None, None, None, false),
        Some(v) => {
            if is_voices_empty_passives_mod(&lower) {
                (None, Some(v), None, Some(v), true)
            } else if lower_better {
                let r_max = if v <= 6.0 && (v - v.round()).abs() < 0.01 {
                    v
                } else {
                    (v * 1.10).ceil()
                };
                (None, Some(r_max), None, Some(v), (r_max - v).abs() < 1e-4)
            } else if v < 0.0 {
                (Some(v), None, Some(v), None, true)
            } else if lower.contains("to quality of all ") {
                let r_min = (v - 1.0).max(1.0);
                (Some(r_min), None, Some(v), None, false)
            } else if v <= 6.0 && (v - v.round()).abs() < 0.01 {
                (Some(v), None, Some(v), None, true)
            } else {
                let r_min = awakened_percent_roll_floor(v);
                (Some(r_min), None, Some(v), None, false)
            }
        }
    };

    ModScoreResult {
        priority,
        rolled_value: val,
        range_min,
        range_max,
        exact_min,
        exact_max,
        exact_roll,
        option_text: None,
        template,
    }
}

fn find_item_mod_meta<'a>(
    item: &'a CharacterItem,
    kind: QueryModKind,
    clean: &str,
) -> Option<&'a ItemModMeta> {
    let want_dom = kind.domain_str()?;
    item.tooltip
        .mod_meta
        .iter()
        .find(|m| m.domain == want_dom && m.text.eq_ignore_ascii_case(clean))
        .or_else(|| {
            item.tooltip
                .mod_meta
                .iter()
                .find(|m| m.text.eq_ignore_ascii_case(clean))
        })
}

/// Applies known `(roll_min, roll_max)` bounds (from GGG 3.29 `ItemModMeta` OR `UniqueRollIndex`)
/// to a Unique's modifiers using Awakened PoE Trade's exact Max-Roll and `percentRollDelta` rules:
/// - Variable Unique mods rolled at max (`val >= max`, or `val <= min` for lower-is-better) are
///   flagged `is_max_roll = true`, snap to `exact_roll = true` (`percent = 0`), and get a priority boost!
/// - Non-max variable Unique mods use `percentRollDelta(val, max - min, -10%)` instead of naive `-10%`!
/// - Constant Unique mods (`min == max` or unrolled boilerplate like `Enemies Frozen by you take 20%`)
///   are flagged `is_constant_unique_mod = true` so they never waste an auto-checked slot!
pub fn apply_unique_roll_bounds(
    item: &CharacterItem,
    mods: &mut [CheckableQueryMod],
    roll_index: &UniqueRollIndex,
    reselect_auto: bool,
) {
    let is_unique = matches!(item.frame_type, 3 | 9 | 10);
    if !is_unique {
        return;
    }

    let fixed_stats = unique_fixed_stats(&item.name);

    for m in mods.iter_mut() {
        if m.kind != QueryModKind::Explicit {
            continue;
        }
        let lower = m.raw_text.to_ascii_lowercase();
        let lower_better = is_lower_better_mod(&lower);

        if is_unique_boilerplate_line(&lower) {
            m.is_constant_unique_mod = true;
            m.is_variant_mod = false;
            continue;
        }

        // Re-evaluate `is_variant_mod` from Awakened's `fixedStats` table + universal Variant rules
        let is_fixed_bg = fixed_stats
            .is_some_and(|fs| template_matches_fixed_stats(&m.template, fs));
        if is_timeless_seed_mod(&lower) {
            m.is_timeless_seed = true;
            m.is_variant_mod = true;
            m.is_constant_unique_mod = false;
            // Never loosen Timeless Jewel seed with `percentRollDelta` — exact `min == max == seed`!
            if let Some(seed) = m.rolled_value {
                m.range_min = Some(seed);
                m.range_max = Some(seed);
                m.exact_min = Some(seed);
                m.exact_max = Some(seed);
                m.exact_roll = true;
            }
            continue;
        }
        if (fixed_stats.is_some() && !is_fixed_bg) || is_universal_variant_mod(&lower) {
            m.is_variant_mod = true;
            m.is_constant_unique_mod = false;
        }

        // Prefer GGG 3.29 exact bounds if present; otherwise fall back to `poe.ninja` `UniqueRollIndex`
        if m.roll_min.is_none() || m.roll_max.is_none() {
            if let Some(ur) = roll_index.lookup(&item.name, &m.template) {
                if ur.is_constant {
                    if !m.is_variant_mod {
                        m.is_constant_unique_mod = true;
                    }
                } else {
                    m.roll_min = Some(ur.min);
                    m.roll_max = Some(ur.max);
                }
            }
        } else if let (Some(mn), Some(mx)) = (m.roll_min, m.roll_max) {
            if (mx - mn).abs() < 1e-6 && !m.is_variant_mod {
                m.is_constant_unique_mod = true;
            }
        }

        if let (Some(val), Some(mn), Some(mx)) = (m.rolled_value, m.roll_min, m.roll_max) {
            if mx > mn + 1e-6 {
                let perfect = if lower_better {
                    val <= mn + 1e-6
                } else {
                    val >= mx - 1e-6
                };
                if lower_better {
                    let r_max = awakened_percent_roll_delta_ceil(val, mn, mx);
                    m.range_min = None;
                    m.range_max = Some(r_max);
                    m.exact_min = None;
                    m.exact_max = Some(val);
                } else {
                    let r_min = awakened_percent_roll_delta_floor(val, mn, mx);
                    m.range_min = Some(r_min);
                    m.range_max = None;
                    m.exact_min = Some(val);
                    m.exact_max = None;
                }
                if perfect && !m.is_max_roll {
                    m.is_max_roll = true;
                    m.exact_roll = true;
                    // Max rolls on variable Unique mods command major price premiums — prioritize them
                    // (except fixed background rolls on `fixedStats` Uniques like Watcher's Eye %ES/Life/Mana!).
                    if !is_fixed_bg {
                        m.priority = m.priority.saturating_add(14).min(98);
                    }
                }
            }
        }
    }

    if reselect_auto {
        run_auto_mod_selection(item, mods);
    }
}

fn run_auto_mod_selection(item: &CharacterItem, mods: &mut [CheckableQueryMod]) {
    let is_unique = matches!(item.frame_type, 3 | 9 | 10);
    let is_cluster = item.base_type.to_ascii_lowercase().contains("cluster jewel");
    let is_flask =
        item.inventory_id.eq_ignore_ascii_case("Flask") || item.base_type.to_ascii_lowercase().contains("flask");

    // Reset non-property mod checkboxes before re-running smart selection
    for m in mods.iter_mut() {
        if !m.kind.is_property_kind() {
            m.selected = false;
            m.auto_selected = false;
        }
    }

    // Awakened `applyClusterJewelRules`: ONLY for non-Unique Cluster Jewels (`rarity !== Unique`)!
    // Unique Cluster Jewels (`Voices`, `Megalomaniac`, `Calamitous Visions`) use Unique rules below.
    if !is_unique && is_cluster {
        for m in mods.iter_mut() {
            if !m.kind.is_property_kind() && m.priority >= 94 {
                m.selected = true;
                m.auto_selected = true;
            }
        }
        return;
    }

    if !is_unique && is_flask {
        // Awakened Flask rule: select Enkindling enchants + valuable prefix/suffix explicits/crafted!
        for m in mods.iter_mut() {
            if matches!(
                m.kind,
                QueryModKind::Enchant | QueryModKind::Explicit | QueryModKind::Crafted
            ) && m.priority >= 85
            {
                m.selected = true;
                m.auto_selected = true;
            }
        }
        return;
    }

    if is_unique {
        let fixed_stats = unique_fixed_stats(&item.name);

        // 1. Foulborn Uniques (Awakened `create-stat-filters.ts:394-397`): knowing which original
        //    mods were preserved alongside mutated Foulborn mod(s) defines the item's value.
        if item.tooltip.is_foulborn {
            for m in mods.iter_mut() {
                if m.kind == QueryModKind::Explicit && !m.is_constant_unique_mod {
                    m.selected = true;
                    m.auto_selected = true;
                }
            }
            return;
        }

        // 2. Awakened `fixedStats` Variant Uniques (non-Foulborn):
        //    e.g. `Watcher's Eye` (checks ALL aura mods, leaves %ES/%Life/%Mana unchecked even if max!),
        //    all Timeless / Historic Jewels (checks exact seed `= N` + Militant Faith Devotion mods!),
        //    `The Light of Meaning`, `The Perandus Pact`, `Sublime Vision`, `The Balance of Terror`,
        //    `Split Personality`, `Megalomaniac`, `Voices`, `Grand Spectrum`, `That Which Was Taken`,
        //    `Bound By Destiny`, `Aul's Uprising`, `Precursor's Emblem`, `Replica Dragonfang's Flight`,
        //    `Ralakesh's Impatience`, `Skin of the Lords`, `Forbidden Shako`, `Circle of *`, etc.
        if fixed_stats.is_some() {
            for m in mods.iter_mut() {
                if m.kind == QueryModKind::Explicit && m.is_variant_mod && !m.is_constant_unique_mod
                {
                    m.selected = true;
                    m.auto_selected = true;
                }
            }
            return;
        }

        // 3. Standard Uniques (NOT in `fixedStats`):
        //    Collect all visible non-constant explicit mods (matching Awakened `hideNotVariableStat`).
        let visible_explicits: Vec<usize> = mods
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                m.kind == QueryModKind::Explicit
                    && !m.is_constant_unique_mod
                    && (m.rolled_value.is_some() || m.option_text.is_some() || m.is_variant_mod)
            })
            .map(|(idx, _)| idx)
            .collect();

        // Awakened `create-stat-filters.ts:513-518`: if `countVisible <= 3`, enable ALL visible mods!
        // Covers `The Adorned`, `Bloodnotch`, `Immutable Force`, `Melding of the Flesh`,
        // `Dissolution of the Flesh`, `Thread of Hope`, `Impossible Escape`, `Forbidden Flame/Flesh`,
        // `Progenesis`, `Ashes of the Stars`, `Warrior's Tale`, `Healthy Mind`, `Might of the Meek`, etc.
        if visible_explicits.len() <= 3 {
            for idx in visible_explicits {
                mods[idx].selected = true;
                mods[idx].auto_selected = true;
            }
            return;
        }

        // 4+ visible explicit mods (e.g. `Taryn's Shiver`, `Ventor's Gamble`, `Emperor's Mastery`):
        // Always auto-check all Variant mods first, then top variable mods up to 3 total
        // (prioritizing max rolls and high-value stats!).
        let mut selected_count = 0usize;
        for &idx in &visible_explicits {
            if mods[idx].is_variant_mod {
                mods[idx].selected = true;
                mods[idx].auto_selected = true;
                selected_count += 1;
            }
        }
        let mut remaining: Vec<usize> = visible_explicits
            .into_iter()
            .filter(|&idx| {
                !mods[idx].selected && (mods[idx].priority >= 50 || mods[idx].is_max_roll)
            })
            .collect();
        remaining.sort_by(|&a, &b| {
            mods[b]
                .is_max_roll
                .cmp(&mods[a].is_max_roll)
                .then_with(|| mods[b].priority.cmp(&mods[a].priority))
                .then_with(|| {
                    mods[b]
                        .rolled_value
                        .unwrap_or(0.0)
                        .abs()
                        .total_cmp(&mods[a].rolled_value.unwrap_or(0.0).abs())
                })
        });
        let slots_left = 3usize.saturating_sub(selected_count);
        for idx in remaining.into_iter().take(slots_left) {
            mods[idx].selected = true;
            mods[idx].auto_selected = true;
        }
        return;
    }

    // Rare / Magic non-Flask non-Cluster gear: select top 3 high-priority non-crafted mods
    // (including Awakened synthesized `[PSEUDO]` totals & Golden/Silver Oil anointments!)
    let mut candidate_indices: Vec<usize> = mods
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            !m.kind.is_property_kind() && m.kind != QueryModKind::Crafted && m.priority >= 70
        })
        .map(|(idx, _)| idx)
        .collect();

    candidate_indices.sort_by(|&a, &b| {
        mods[b]
            .is_max_roll
            .cmp(&mods[a].is_max_roll)
            .then_with(|| mods[b].priority.cmp(&mods[a].priority))
            .then_with(|| {
                mods[b]
                    .rolled_value
                    .unwrap_or(0.0)
                    .abs()
                    .total_cmp(&mods[a].rolled_value.unwrap_or(0.0).abs())
            })
    });

    for idx in candidate_indices.into_iter().take(3) {
        mods[idx].selected = true;
        mods[idx].auto_selected = true;
    }
}

/// Builds the complete list of checkable Trade query modifiers for ANY item (Unique, Rare, Magic,
/// Flask, Cluster Jewel, or Jewel) with smart Awakened-grade auto-checked defaults.
pub fn build_checkable_mods_for_item(
    item: &CharacterItem,
    roll_index: &UniqueRollIndex,
) -> Vec<CheckableQueryMod> {
    let is_unique = matches!(item.frame_type, 3 | 9 | 10);
    let base_l = item.base_type.to_ascii_lowercase();
    let is_cluster = base_l.contains("cluster jewel");
    let is_tincture = base_l.contains("tincture");
    let is_flask =
        item.inventory_id.eq_ignore_ascii_case("Flask") || base_l.contains("flask");
    let is_talisman = base_l.contains("talisman");
    let is_jewel = base_l.contains("jewel") || item.is_abyss_jewel;
    let is_magic_jewel = item.frame_type == 1 && is_jewel && !is_cluster;
    let is_weapon_slot = matches!(
        item.inventory_id.as_str(),
        "Weapon" | "Weapon2" | "Offhand" | "Offhand2"
    ) && !base_l.contains("shield")
        && !base_l.contains("buckler")
        && !base_l.contains("quiver");
    let is_armour_slot = matches!(
        item.inventory_id.as_str(),
        "Helm" | "BodyArmour" | "Gloves" | "Boots" | "Offhand" | "Offhand2"
    ) && !is_weapon_slot;
    let used_enkindling = is_flask
        && item
            .tooltip
            .enchant_mods
            .iter()
            .any(|e| e.to_ascii_lowercase().contains("gains no charges during flask effect"));

    let mut mods: Vec<CheckableQueryMod> = Vec::new();
    let mut has_total_defence_checked = false;
    let mut has_weapon_dps_checked = false;

    // 1. Links row for 5L / 6L gear
    if item.links >= 5 {
        let auto = item.links >= 6;
        mods.push(CheckableQueryMod {
            id: format!("{}:links", item.id),
            kind: QueryModKind::Links,
            raw_text: format!("{}-Link Sockets", item.links),
            short_label: format!("{}L", item.links),
            template: String::new(),
            exact_lower: String::new(),
            trade_hash: None,
            rolled_value: Some(item.links as f64),
            roll_min: None,
            roll_max: None,
            is_max_roll: item.links == 6,
            is_constant_unique_mod: false,
            is_variant_mod: false,
            is_timeless_seed: false,
            range_min: Some(item.links as f64),
            range_max: None,
            exact_min: Some(item.links as f64),
            exact_max: None,
            exact_roll: true,
            option_text: None,
            priority: if item.links >= 6 { 95 } else { 55 },
            selected: auto,
            auto_selected: auto,
        });
    }

    // 2. Quality > 20% (Awakened `create-item-filters.ts:269-279`: valuable on 21-30% Flasks / Bases)
    if let Some(qual) = parse_property_numeric(item, "quality:") {
        let q = qual.round();
        if q >= 21.0
            && !matches!(
                item.inventory_id.as_str(),
                "Amulet" | "Ring" | "Ring2" | "Ring3" | "Belt"
            )
        {
            let auto = is_flask || q >= 25.0;
            mods.push(CheckableQueryMod {
                id: format!("{}:quality", item.id),
                kind: QueryModKind::Quality,
                raw_text: format!("Quality: +{}%", q as i64),
                short_label: format!("Q{}%", q as i64),
                template: String::new(),
                exact_lower: String::new(),
                trade_hash: None,
                rolled_value: Some(q),
                roll_min: None,
                roll_max: None,
                is_max_roll: q >= 30.0,
                is_constant_unique_mod: false,
                is_variant_mod: false,
                is_timeless_seed: false,
                range_min: Some(q),
                range_max: None,
                exact_min: Some(q),
                exact_max: None,
                exact_roll: true,
                option_text: None,
                priority: if auto { 86 } else { 42 },
                selected: auto,
                auto_selected: auto,
            });
        }
    }

    // 3. Q20 Armour Defences (`AR` / `EV` / `ES` / `Ward` / `Block` — Awakened `pseudo/item-property.ts` + `calc-q20.ts`)
    if !is_unique && is_armour_slot {
        let q20 = q20_scale_factor(item, false);
        let raw_es = parse_property_numeric(item, "energy shield:");
        let raw_ar = parse_property_numeric(item, "armour:");
        let raw_ev = parse_property_numeric(item, "evasion rating:");
        let raw_ward = parse_property_numeric(item, "ward:");
        let raw_block = parse_property_numeric(item, "chance to block:");
        let def_type_count = [raw_es, raw_ar, raw_ev, raw_ward]
            .iter()
            .filter(|v| v.is_some())
            .count();
        let is_single_attr_armour = def_type_count == 1;
        let is_chest_or_shield =
            item.inventory_id == "BodyArmour" || item.inventory_id.starts_with("Offhand");

        if let Some(es_raw) = raw_es {
            let es = (es_raw * q20).round();
            let es_thresh = if is_chest_or_shield {
                if is_single_attr_armour { 320.0 } else { 400.0 }
            } else if is_single_attr_armour {
                160.0
            } else {
                180.0
            };
            let auto = es >= es_thresh;
            if auto {
                has_total_defence_checked = true;
            }
            mods.push(CheckableQueryMod {
                id: format!("{}:def_es", item.id),
                kind: QueryModKind::DefenceEs,
                raw_text: format!("Energy Shield (Q20): {}", es as i64),
                short_label: format!("ES {}", es as i64),
                template: String::new(),
                exact_lower: String::new(),
                trade_hash: None,
                rolled_value: Some(es),
                roll_min: None,
                roll_max: None,
                is_max_roll: false,
                is_constant_unique_mod: false,
                is_variant_mod: false,
                is_timeless_seed: false,
                range_min: Some(awakened_percent_roll_floor(es)),
                range_max: None,
                exact_min: Some(es),
                exact_max: None,
                exact_roll: false,
                option_text: None,
                priority: if auto { 92 } else { 40 },
                selected: auto,
                auto_selected: auto,
            });
        }
        if let Some(ar_raw) = raw_ar {
            let ar = (ar_raw * q20).round();
            let ar_thresh = if is_single_attr_armour && !is_chest_or_shield {
                650.0
            } else {
                850.0
            };
            let auto = ar >= ar_thresh;
            if auto {
                has_total_defence_checked = true;
            }
            mods.push(CheckableQueryMod {
                id: format!("{}:def_ar", item.id),
                kind: QueryModKind::DefenceArmour,
                raw_text: format!("Armour (Q20): {}", ar as i64),
                short_label: format!("AR {}", ar as i64),
                template: String::new(),
                exact_lower: String::new(),
                trade_hash: None,
                rolled_value: Some(ar),
                roll_min: None,
                roll_max: None,
                is_max_roll: false,
                is_constant_unique_mod: false,
                is_variant_mod: false,
                is_timeless_seed: false,
                range_min: Some(awakened_percent_roll_floor(ar)),
                range_max: None,
                exact_min: Some(ar),
                exact_max: None,
                exact_roll: false,
                option_text: None,
                priority: if auto { 88 } else { 38 },
                selected: auto,
                auto_selected: auto,
            });
        }
        if let Some(ev_raw) = raw_ev {
            let ev = (ev_raw * q20).round();
            let ev_thresh = if is_single_attr_armour && !is_chest_or_shield {
                650.0
            } else {
                850.0
            };
            let auto = ev >= ev_thresh;
            if auto {
                has_total_defence_checked = true;
            }
            mods.push(CheckableQueryMod {
                id: format!("{}:def_ev", item.id),
                kind: QueryModKind::DefenceEvasion,
                raw_text: format!("Evasion Rating (Q20): {}", ev as i64),
                short_label: format!("EV {}", ev as i64),
                template: String::new(),
                exact_lower: String::new(),
                trade_hash: None,
                rolled_value: Some(ev),
                roll_min: None,
                roll_max: None,
                is_max_roll: false,
                is_constant_unique_mod: false,
                is_variant_mod: false,
                is_timeless_seed: false,
                range_min: Some(awakened_percent_roll_floor(ev)),
                range_max: None,
                exact_min: Some(ev),
                exact_max: None,
                exact_roll: false,
                option_text: None,
                priority: if auto { 88 } else { 38 },
                selected: auto,
                auto_selected: auto,
            });
        }
        if let Some(ward_raw) = raw_ward {
            let ward = (ward_raw * q20).round();
            let auto = ward >= if is_single_attr_armour { 200.0 } else { 260.0 };
            if auto {
                has_total_defence_checked = true;
            }
            mods.push(CheckableQueryMod {
                id: format!("{}:def_ward", item.id),
                kind: QueryModKind::DefenceWard,
                raw_text: format!("Ward (Q20): {}", ward as i64),
                short_label: format!("Ward {}", ward as i64),
                template: String::new(),
                exact_lower: String::new(),
                trade_hash: None,
                rolled_value: Some(ward),
                roll_min: None,
                roll_max: None,
                is_max_roll: false,
                is_constant_unique_mod: false,
                is_variant_mod: false,
                is_timeless_seed: false,
                range_min: Some(awakened_percent_roll_floor(ward)),
                range_max: None,
                exact_min: Some(ward),
                exact_max: None,
                exact_roll: false,
                option_text: None,
                priority: if auto { 88 } else { 38 },
                selected: auto,
                auto_selected: auto,
            });
        }
        if let Some(blk) = raw_block {
            let b = blk.round();
            if b >= 20.0 {
                mods.push(CheckableQueryMod {
                    id: format!("{}:def_block", item.id),
                    kind: QueryModKind::DefenceBlock,
                    raw_text: format!("Chance to Block: {}%", b as i64),
                    short_label: format!("Block {}%", b as i64),
                    template: String::new(),
                    exact_lower: String::new(),
                    trade_hash: None,
                    rolled_value: Some(b),
                    roll_min: None,
                    roll_max: None,
                    is_max_roll: false,
                    is_constant_unique_mod: false,
                    is_variant_mod: false,
                    is_timeless_seed: false,
                    range_min: Some(awakened_percent_roll_floor(b)),
                    range_max: None,
                    exact_min: Some(b),
                    exact_max: None,
                    exact_roll: false,
                    option_text: None,
                    priority: 40,
                    selected: false,
                    auto_selected: false,
                });
            }
        }
    }

    // 3b. Q20 Weapon DPS / pDPS / eDPS / APS / Crit (Awakened `item-property.ts` + `calc-q20.ts`):
    //     Applies APT's 67% dominance rule (`eDPS/DPS >= 0.67`, `pDPS/DPS >= 0.67 && isPdpsImportant`)
    //     while never misfiring on low-DPS caster Wands/Staves/Sceptres!
    if !is_unique && is_weapon_slot {
        if let Some(aps) = parse_property_numeric(item, "attacks per second:") {
            let q20_w = q20_scale_factor(item, true);
            let phys_avg_q20 = parse_weapon_damage_avg(item, "physical damage:") * q20_w;
            let ele_avg = parse_weapon_damage_avg(item, "elemental damage:");
            let chaos_avg = parse_weapon_damage_avg(item, "chaos damage:");
            let pdps = (phys_avg_q20 * aps).round();
            let edps = (ele_avg * aps).round();
            let total_dps = ((phys_avg_q20 + ele_avg + chaos_avg) * aps).round();
            let is_attack_dps_weapon = total_dps >= 220.0;

            if is_attack_dps_weapon {
                let edps_dom = total_dps > 0.0 && (edps / total_dps) >= 0.67;
                let pdps_dom = total_dps > 0.0 && (pdps / total_dps) >= 0.67;
                let pdps_auto = pdps_dom && is_pdps_important_weapon(item);
                let edps_auto = edps_dom;
                let total_auto = !pdps_auto && !edps_auto && edps > 0.0 && pdps > 0.0;

                if edps > 0.0 && pdps > 0.0 {
                    if total_auto {
                        has_weapon_dps_checked = true;
                    }
                    mods.push(CheckableQueryMod {
                        id: format!("{}:wpn_dps", item.id),
                        kind: QueryModKind::WeaponTotalDps,
                        raw_text: format!("Total DPS (Q20): {}", total_dps as i64),
                        short_label: format!("DPS {}", total_dps as i64),
                        template: String::new(),
                        exact_lower: String::new(),
                        trade_hash: None,
                        rolled_value: Some(total_dps),
                        roll_min: None,
                        roll_max: None,
                        is_max_roll: false,
                        is_constant_unique_mod: false,
                        is_variant_mod: false,
                        is_timeless_seed: false,
                        range_min: Some(awakened_percent_roll_floor(total_dps)),
                        range_max: None,
                        exact_min: Some(total_dps),
                        exact_max: None,
                        exact_roll: false,
                        option_text: None,
                        priority: if total_auto { 93 } else { 42 },
                        selected: total_auto,
                        auto_selected: total_auto,
                    });
                }
                if edps > 0.0 && edps_dom {
                    has_weapon_dps_checked = true;
                    mods.push(CheckableQueryMod {
                        id: format!("{}:wpn_edps", item.id),
                        kind: QueryModKind::WeaponEleDps,
                        raw_text: format!("Elemental DPS: {}", edps as i64),
                        short_label: format!("eDPS {}", edps as i64),
                        template: String::new(),
                        exact_lower: String::new(),
                        trade_hash: None,
                        rolled_value: Some(edps),
                        roll_min: None,
                        roll_max: None,
                        is_max_roll: false,
                        is_constant_unique_mod: false,
                        is_variant_mod: false,
                        is_timeless_seed: false,
                        range_min: Some(awakened_percent_roll_floor(edps)),
                        range_max: None,
                        exact_min: Some(edps),
                        exact_max: None,
                        exact_roll: false,
                        option_text: None,
                        priority: 94,
                        selected: edps_auto,
                        auto_selected: edps_auto,
                    });
                }
                if pdps > 0.0 && pdps_dom {
                    if pdps_auto {
                        has_weapon_dps_checked = true;
                    }
                    mods.push(CheckableQueryMod {
                        id: format!("{}:wpn_pdps", item.id),
                        kind: QueryModKind::WeaponPhysDps,
                        raw_text: format!("Physical DPS (Q20): {}", pdps as i64),
                        short_label: format!("pDPS {}", pdps as i64),
                        template: String::new(),
                        exact_lower: String::new(),
                        trade_hash: None,
                        rolled_value: Some(pdps),
                        roll_min: None,
                        roll_max: None,
                        is_max_roll: false,
                        is_constant_unique_mod: false,
                        is_variant_mod: false,
                        is_timeless_seed: false,
                        range_min: Some(awakened_percent_roll_floor(pdps)),
                        range_max: None,
                        exact_min: Some(pdps),
                        exact_max: None,
                        exact_roll: false,
                        option_text: None,
                        priority: if pdps_auto { 94 } else { 44 },
                        selected: pdps_auto,
                        auto_selected: pdps_auto,
                    });
                }
                // APS & Crit checkable rows (unchecked by default per APT `item-property.ts:228,240`)
                let aps_r = (aps * 100.0).round() / 100.0;
                mods.push(CheckableQueryMod {
                    id: format!("{}:wpn_aps", item.id),
                    kind: QueryModKind::WeaponAps,
                    raw_text: format!("Attacks per Second: {aps_r:.2}"),
                    short_label: format!("APS {aps_r:.2}"),
                    template: String::new(),
                    exact_lower: String::new(),
                    trade_hash: None,
                    rolled_value: Some(aps_r),
                    roll_min: None,
                    roll_max: None,
                    is_max_roll: false,
                    is_constant_unique_mod: false,
                    is_variant_mod: false,
                    is_timeless_seed: false,
                    range_min: Some(((aps_r * 0.90) * 100.0).floor() / 100.0),
                    range_max: None,
                    exact_min: Some(aps_r),
                    exact_max: None,
                    exact_roll: false,
                    option_text: None,
                    priority: 40,
                    selected: false,
                    auto_selected: false,
                });
                if let Some(crit) = parse_property_numeric(item, "critical strike chance:") {
                    let crit_r = (crit * 100.0).round() / 100.0;
                    mods.push(CheckableQueryMod {
                        id: format!("{}:wpn_crit", item.id),
                        kind: QueryModKind::WeaponCrit,
                        raw_text: format!("Critical Strike Chance: {crit_r:.2}%"),
                        short_label: format!("Crit {crit_r:.1}%"),
                        template: String::new(),
                        exact_lower: String::new(),
                        trade_hash: None,
                        rolled_value: Some(crit_r),
                        roll_min: None,
                        roll_max: None,
                        is_max_roll: false,
                        is_constant_unique_mod: false,
                        is_variant_mod: false,
                        is_timeless_seed: false,
                        range_min: Some(((crit_r * 0.90) * 10.0).floor() / 10.0),
                        range_max: None,
                        exact_min: Some(crit_r),
                        exact_max: None,
                        exact_roll: false,
                        option_text: None,
                        priority: 40,
                        selected: false,
                        auto_selected: false,
                    });
                }
            }
        }
    }

    // 3c. Cluster Jewel Item Level Brackets (Awakened `create-item-filters.ts:376-381`: `[1, 50, 68, 75, 84]`)
    if !is_unique && is_cluster && item.ilvl >= 50 {
        let bracket = floor_cluster_ilvl_bracket(item.ilvl);
        let notable_cnt = item
            .tooltip
            .explicit_mods
            .iter()
            .filter(|m| strip_poe_markup(m).to_ascii_lowercase().starts_with("1 added passive skill is "))
            .count();
        // Finished 2–3 notable Cluster Jewels don't depend on ilvl (APT `disabled: !opts.exact`);
        // ilvl 84+ low-notable (e.g. 12-passive 35% effect / stat-stacking) clusters DO!
        let auto = bracket >= 84 && notable_cnt < 2;
        mods.push(CheckableQueryMod {
            id: format!("{}:ilvl", item.id),
            kind: QueryModKind::ItemLevel,
            raw_text: format!("Item Level: {bracket}+"),
            short_label: format!("ilvl {bracket}+"),
            template: String::new(),
            exact_lower: String::new(),
            trade_hash: None,
            rolled_value: Some(bracket as f64),
            roll_min: None,
            roll_max: None,
            is_max_roll: bracket >= 84,
            is_constant_unique_mod: false,
            is_variant_mod: false,
            is_timeless_seed: false,
            range_min: Some(bracket as f64),
            range_max: None,
            exact_min: Some(bracket as f64),
            exact_max: None,
            exact_roll: true,
            option_text: None,
            priority: if auto { 95 } else { 42 },
            selected: auto,
            auto_selected: auto,
        });
    }

    // 3d. Conqueror / Shaper / Elder Influences on non-Unique gear (Awakened `create-item-filters.ts:355-360`)
    if !is_unique && !item.influences.is_empty() && item.influences.len() <= 2 {
        let auto = item.influences.len() == 2;
        for (i_idx, inf) in item.influences.iter().enumerate() {
            if let Some((label, hash)) = influence_pseudo_id(inf) {
                mods.push(CheckableQueryMod {
                    id: format!("{}:infl{i_idx}", item.id),
                    kind: QueryModKind::Influence,
                    raw_text: label.to_string(),
                    short_label: label.replace("Has ", "").replace(" Influence", ""),
                    template: label.to_ascii_lowercase(),
                    exact_lower: label.to_ascii_lowercase(),
                    trade_hash: Some(hash.to_string()),
                    rolled_value: None,
                    roll_min: None,
                    roll_max: None,
                    is_max_roll: false,
                    is_constant_unique_mod: false,
                    is_variant_mod: false,
                    is_timeless_seed: false,
                    range_min: None,
                    range_max: None,
                    exact_min: None,
                    exact_max: None,
                    exact_roll: false,
                    option_text: None,
                    priority: if auto { 88 } else { 42 },
                    selected: auto,
                    auto_selected: auto,
                });
            }
        }
    }

    // 4. Collect all item modifiers in authentic tooltip section order (skipping Flask base `utility_mods`!)
    let mut seq = 0usize;
    let mut push_group = |kind: QueryModKind, lines: &[String]| {
        for raw in lines {
            let clean = strip_poe_markup(raw);
            if clean.is_empty() {
                continue;
            }
            // Never mistake inherent base Flask `utilityMods` (`40% increased Movement Speed`,
            // `Onslaught`, `+1500 to Armour`) for Trade implicit modifiers!
            if is_flask
                && kind == QueryModKind::Implicit
                && item
                    .tooltip
                    .utility_mods
                    .iter()
                    .any(|u| u.eq_ignore_ascii_case(&clean))
            {
                continue;
            }
            // Skip redundant Cluster Jewel socket-count boilerplate ("2 Added Passive Skills are Jewel Sockets")
            let clean_l = clean.to_ascii_lowercase();
            if !is_unique
                && is_cluster
                && clean_l.contains("added passive skills are jewel sockets")
            {
                continue;
            }
            // Skip stray continuation fragments from multi-line Unique mods (`Impossible Escape`,
            // `Split Personality`, `The Dark Monarch`) — their primary line carries the Trade stat!
            if is_unique && kind == QueryModKind::Explicit && is_unique_continuation_fragment(&clean_l) {
                continue;
            }
            let scored = score_mod_line(
                &clean,
                kind,
                is_unique,
                is_cluster,
                is_flask,
                used_enkindling,
                has_total_defence_checked,
                has_weapon_dps_checked,
                item.corrupted || item.mirrored,
                is_talisman,
            );
            let meta = find_item_mod_meta(item, kind, &clean);
            let trade_hash = meta.and_then(|m| m.trade_hash.clone());
            let roll_min = meta.and_then(|m| m.roll_min);
            let roll_max = meta.and_then(|m| m.roll_max);
            let mod_tier = meta.and_then(|m| m.tier);
            let is_t1_fractured = kind == QueryModKind::Fractured && mod_tier == Some(1);
            let mut exact_roll = scored.exact_roll;
            let mut is_max_roll = false;
            let mut priority = scored.priority;

            // Awakened `create-stat-filters.ts:104-105`: boost T1/T2 explicit rolls on Rare/Magic items
            if !is_unique && kind == QueryModKind::Explicit && priority >= 50 {
                match mod_tier {
                    Some(1) => priority = priority.saturating_add(10).min(96),
                    Some(2) => priority = priority.saturating_add(6).min(94),
                    _ => {}
                }
            }

            // Awakened `create-stat-filters.ts:274`: Corrupted/Mirrored Magic items (Adorned Jewels!)
            // use `percent = 0` exact rolls since they cannot be divined/blessed.
            if is_magic_jewel && (item.corrupted || item.mirrored) && scored.rolled_value.is_some() {
                exact_roll = true;
            }

            // T1 Fractured / Magic Jewel max-roll rule (matching Awakened `create-stat-filters.ts:280-290`)
            if !is_unique && (is_t1_fractured || is_magic_jewel) {
                if let (Some(v), Some(mn), Some(mx)) = (scored.rolled_value, roll_min, roll_max) {
                    if mx > mn + 1e-6 {
                        let lower_better = is_lower_better_mod(&clean.to_ascii_lowercase());
                        let perf = if lower_better {
                            v <= mn + 1e-6
                        } else {
                            v >= mx - 1e-6
                        };
                        if perf {
                            is_max_roll = true;
                            exact_roll = true;
                            priority = priority.saturating_add(8).min(97);
                        }
                    }
                }
            }

            let is_timeless_seed =
                is_unique && kind == QueryModKind::Explicit && is_timeless_seed_mod(&clean_l);
            let is_variant_mod = is_unique
                && kind == QueryModKind::Explicit
                && !is_unique_boilerplate_line(&clean_l)
                && (is_timeless_seed
                    || is_universal_variant_mod(&clean_l)
                    || unique_fixed_stats(&item.name).is_some_and(|fs| {
                        !template_matches_fixed_stats(&scored.template, fs)
                    }));
            let exact_lower = clean
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            let short_label = shorten_mod_label(&clean);
            mods.push(CheckableQueryMod {
                id: format!("{}:m{seq}", item.id),
                kind,
                raw_text: clean,
                short_label,
                template: scored.template,
                exact_lower,
                trade_hash,
                rolled_value: scored.rolled_value,
                roll_min,
                roll_max,
                is_max_roll,
                is_constant_unique_mod: is_unique
                    && kind == QueryModKind::Explicit
                    && is_unique_boilerplate_line(&clean_l),
                is_variant_mod,
                is_timeless_seed,
                range_min: scored.range_min,
                range_max: scored.range_max,
                exact_min: scored.exact_min,
                exact_max: scored.exact_max,
                exact_roll,
                option_text: scored.option_text,
                priority,
                selected: false,
                auto_selected: false,
            });
            seq += 1;
        }
    };

    push_group(QueryModKind::Enchant, &item.tooltip.enchant_mods);
    push_group(QueryModKind::Implicit, &item.tooltip.implicit_mods);
    push_group(QueryModKind::Fractured, &item.tooltip.fractured_mods);
    push_group(QueryModKind::Explicit, &item.tooltip.explicit_mods);
    push_group(QueryModKind::Crafted, &item.tooltip.crafted_mods);

    // 5. Awakened `pseudo/index.ts` aggregation for non-Unique gear (skips Flasks, Tinctures,
    //    Cluster Jewels, and Split Personality), then enrich Uniques & run smart auto-selection!
    if is_unique {
        apply_unique_roll_bounds(item, &mut mods, roll_index, true);
    } else {
        if !is_flask && !is_tincture && !is_cluster {
            synthesize_apt_pseudo_mods(item, &mut mods, is_armour_slot);
        }
        run_auto_mod_selection(item, &mut mods);
    }

    mods
}

/// Returns true when a character item is a league-mechanic Viscera piece (`frame_type == 15`
/// or equipped in `VisceraHead`/`VisceraBody`/`VisceraArm`/`VisceraLeg`).
pub fn is_viscera_item(item: &CharacterItem) -> bool {
    item.frame_type == 15 || crate::poe_api::is_viscera_inventory_slot(&item.inventory_id)
}

/// Splits a Viscera display/base name (e.g. `"Greater Shaper's Head"` or `"Lesser Champion's Banner"`)
/// into the canonical GGG Trade API `query.type` (`"Shaper's Head"`, `"Champion's Banner"`) and
/// optional tier prefix for `query.term` (`Some("Greater")`, `Some("Lesser")`, or `None`).
pub fn split_viscera_trade_type(raw_name: &str) -> (&str, Option<&'static str>) {
    let trimmed = raw_name.trim();
    if let Some(rest) = trimmed.strip_prefix("Greater ") {
        (rest.trim(), Some("Greater"))
    } else if let Some(rest) = trimmed.strip_prefix("Lesser ") {
        (rest.trim(), Some("Lesser"))
    } else {
        (trimmed, None)
    }
}

/// Maps an equipped item slot / base type to GGG Trade API `type_filters.category.option`
/// so Rare items can search across the entire slot category (`armour.helmet`, `accessory.ring`, etc.)
/// rather than locking to one overly specific base type unless the user checks `Exact Base`.
pub fn trade_category_for_item(item: &CharacterItem) -> Option<&'static str> {
    if is_viscera_item(item) {
        if item.inventory_id.eq_ignore_ascii_case("VisceraHead") {
            return Some("viscera.head");
        }
        if item.inventory_id.eq_ignore_ascii_case("VisceraBody") {
            return Some("viscera.body");
        }
        if item.inventory_id.eq_ignore_ascii_case("VisceraArm") {
            return Some("viscera.arm");
        }
        if item.inventory_id.eq_ignore_ascii_case("VisceraLeg") {
            return Some("viscera.leg");
        }
        for prop_line in &item.tooltip.properties {
            let pl = prop_line.trim().to_ascii_lowercase();
            if pl == "head" {
                return Some("viscera.head");
            }
            if pl == "torso" || pl == "body" {
                return Some("viscera.body");
            }
            if pl == "upper limb" || pl == "arm" {
                return Some("viscera.arm");
            }
            if pl == "lower limb" || pl == "leg" {
                return Some("viscera.leg");
            }
        }
        return Some("viscera");
    }
    let base_l = item.base_type.to_ascii_lowercase();
    if base_l.contains("cluster jewel") {
        return Some("jewel.cluster");
    }
    if base_l.contains("eye jewel") || item.is_abyss_jewel {
        return Some("jewel.abyss");
    }
    if base_l.contains("jewel") {
        return Some("jewel");
    }
    if base_l.contains("tincture") {
        return Some("tincture");
    }
    if base_l.contains("flask") || item.inventory_id.eq_ignore_ascii_case("Flask") {
        return Some("flask");
    }
    match item.inventory_id.as_str() {
        "Helm" => Some("armour.helmet"),
        "BodyArmour" => Some("armour.chest"),
        "Gloves" => Some("armour.gloves"),
        "Boots" => Some("armour.boots"),
        "Belt" => Some("accessory.belt"),
        "Amulet" => Some("accessory.amulet"),
        "Ring" | "Ring2" | "Ring3" => Some("accessory.ring"),
        "Trinket" => Some("accessory.trinket"),
        "Offhand" | "Offhand2" => {
            if base_l.contains("quiver") {
                Some("armour.quiver")
            } else if base_l.contains("shield") || base_l.contains("buckler") {
                Some("armour.shield")
            } else {
                Some("weapon")
            }
        }
        "Weapon" | "Weapon2" => {
            if base_l.contains("wand") {
                Some("weapon.wand")
            } else if base_l.contains("warstaff") || base_l.contains("quarterstaff") {
                Some("weapon.warstaff")
            } else if base_l.contains("staff") {
                Some("weapon.staff")
            } else if base_l.contains("bow") {
                Some("weapon.bow")
            } else if base_l.contains("claw") {
                Some("weapon.claw")
            } else if base_l.contains("rune dagger") {
                Some("weapon.runedagger")
            } else if base_l.contains("dagger") {
                Some("weapon.dagger")
            } else if base_l.contains("sceptre") {
                Some("weapon.sceptre")
            } else if base_l.contains("axe") {
                if item.w >= 2 && item.h >= 4 {
                    Some("weapon.twoaxe")
                } else {
                    Some("weapon.oneaxe")
                }
            } else if base_l.contains("sword") || base_l.contains("rapier") || base_l.contains("foil") {
                if item.w >= 2 && item.h >= 4 {
                    Some("weapon.twosword")
                } else {
                    Some("weapon.onesword")
                }
            } else if base_l.contains("mace") || base_l.contains("maul") || base_l.contains("hammer") {
                if item.w >= 2 && item.h >= 4 {
                    Some("weapon.twomace")
                } else {
                    Some("weapon.onemace")
                }
            } else {
                Some("weapon")
            }
        }
        _ => None,
    }
}

fn is_ninja_nobrainer_unique(item: &CharacterItem, ninja_variant: Option<&str>) -> bool {
    if item.tooltip.is_foulborn {
        return false;
    }
    let name_l = item.name.to_ascii_lowercase();
    if name_l == "mageblood" && ninja_variant.is_some() {
        return true;
    }
    if name_l == "voices" && ninja_variant.is_some() {
        return true;
    }
    matches!(
        name_l.as_str(),
        "headhunter"
            | "kalandra's touch"
            | "original sin"
            | "nimis"
            | "the squire"
            | "stormshroud"
            | "ancestral vision"
            | "unnatural instinct"
    )
}

pub fn lookup_character_unique_in_ninja(
    item: &CharacterItem,
    prices: &PriceTable,
) -> (Option<f64>, Option<String>) {
    if !matches!(item.frame_type, 3 | 9 | 10) {
        return (None, None);
    }
    let key = item.name.to_ascii_lowercase();
    // Forbidden Flame / Forbidden Flesh prices depend 100% on the allocated Ascendancy Notable —
    // generic poe.ninja floor (~20-30c) is misleading before a live Trade lookup runs.
    if key == "forbidden flame" || key == "forbidden flesh" {
        return (None, None);
    }
    let Some(candidates) = prices.by_name.get(&key) else {
        return (None, None);
    };
    let uniq_rows: Vec<&PriceEntry> = candidates
        .iter()
        .filter(|e| {
            e.category.starts_with("Unique")
                || e.category == "ForbiddenJewel"
                || e.category == "UniqueJewel"
        })
        .collect();
    crate::pricing::match_unique_entry_in_rows(
        &uniq_rows,
        key == "voices",
        &item.tooltip.explicit_mods,
        extract_mageblood_flask_count(&item.tooltip.explicit_mods),
        item.links,
        &item.base_type,
    )
    .map(|(e, explicit_hint)| {
        let var = explicit_hint.or_else(|| {
            if e.variant.trim().is_empty() {
                None
            } else {
                Some(e.variant.clone())
            }
        });
        (Some(e.chaos), var)
    })
    .unwrap_or((None, None))
}

pub fn friendly_slot_label(inventory_id: &str) -> &'static str {
    match inventory_id {
        "Weapon" | "Weapon2" => "Weapon",
        "Offhand" | "Offhand2" => "Offhand",
        "Helm" => "Helm",
        "BodyArmour" => "Body",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Belt" => "Belt",
        "Amulet" => "Amulet",
        "Ring" => "Ring 1",
        "Ring2" => "Ring 2",
        "Ring3" => "Ring 3",
        "Trinket" => "Trinket",
        "Flask" => "Flask",
        "VisceraHead" => "Head",
        "VisceraBody" => "Body",
        "VisceraArm" => "Arm",
        "VisceraLeg" => "Leg",
        "Viscera" => "Viscera",
        _ => "Jewel",
    }
}

/// Builds the full list of active equipped items (Uniques, Rares, Flasks, and Passive/Cluster Jewels)
/// with instant `poe.ninja` baselines for Uniques and Awakened-grade auto-checked mod lists.
pub fn build_initial_character_estimates(
    snap: &CharacterGearSnapshot,
    prices: &PriceTable,
    weapon_set_two: bool,
    roll_index: &UniqueRollIndex,
) -> Vec<CharacterItemEstimate> {
    let slot_order = |inv: &str| -> u8 {
        match inv {
            "Weapon" | "Weapon2" => 0,
            "Offhand" | "Offhand2" => 1,
            "Helm" => 2,
            "BodyArmour" => 3,
            "Gloves" => 4,
            "Boots" => 5,
            "Belt" => 6,
            "Amulet" => 7,
            "Ring" => 8,
            "Ring2" => 9,
            "Ring3" => 10,
            "Trinket" => 11,
            "Flask" => 12,
            _ => 13,
        }
    };

    let mut items: Vec<&CharacterItem> = snap
        .equipped
        .iter()
        .filter(|i| {
            matches!(i.frame_type, 2 | 3 | 9 | 10)
                || (i.frame_type == 1 && i.inventory_id.eq_ignore_ascii_case("Flask"))
        })
        .filter(|i| {
            if weapon_set_two {
                !i.inventory_id.eq_ignore_ascii_case("Weapon")
                    && !i.inventory_id.eq_ignore_ascii_case("Offhand")
            } else {
                !i.inventory_id.eq_ignore_ascii_case("Weapon2")
                    && !i.inventory_id.eq_ignore_ascii_case("Offhand2")
            }
        })
        .collect();
    items.extend(
        snap.passive_jewels
            .iter()
            .filter(|j| matches!(j.frame_type, 1 | 2 | 3 | 9 | 10)),
    );
    items.sort_by_key(|i| (slot_order(&i.inventory_id), i.x, i.name.clone()));

    items
        .into_iter()
        .map(|item| {
            let is_unique = matches!(item.frame_type, 3 | 9 | 10);
            let is_cluster = item.base_type.to_ascii_lowercase().contains("cluster jewel");
            let is_flask = item.inventory_id.eq_ignore_ascii_case("Flask")
                || item.base_type.to_ascii_lowercase().contains("flask");
            let (ninja_chaos, ninja_variant) = lookup_character_unique_in_ninja(item, prices);
            let nobrainer = is_unique && is_ninja_nobrainer_unique(item, ninja_variant.as_deref());
            let mods = build_checkable_mods_for_item(item, roll_index);

            // Awakened corruption rule:
            // - Always-corrupted uniques (Forbidden Flame/Flesh, The Adorned, Skin of the Lords, etc.):
            //   NEVER filter `corrupted: false` (would match 0 listings!).
            // - Clean (uncorrupted) items: filter `corrupted: false` so bricked listings don't skew price.
            // - Corrupted normal Uniques: default to non-corrupted market equivalents (`true`), with
            //   graceful fallback during batch relaxation if 0 non-corrupted equivalents exist.
            // - Corrupted Rares / Flasks / Magic Jewels: leave unfiltered (`false`, matching Awakened).
            let include_non_corrupted = if is_always_corrupted_unique(&item.name) {
                false
            } else if !item.corrupted {
                true
            } else {
                is_unique
            };

            // Awakened base-type rule: exact base for Uniques, Cluster Jewels, Flasks, Tinctures, and Trinkets!
            let is_tincture = item.base_type.to_ascii_lowercase().contains("tincture");
            let is_trinket = item.inventory_id.eq_ignore_ascii_case("Trinket")
                || item.base_type.to_ascii_lowercase().contains("trinket");
            let match_base_type = is_unique || is_cluster || is_flask || is_tincture || is_trinket;

            let (source, note) = if nobrainer {
                (
                    UniqueEstimateSource::PoeNinja,
                    match ninja_variant.as_deref() {
                        Some(v) => format!("poe.ninja ({v})"),
                        None => "poe.ninja baseline".to_string(),
                    },
                )
            } else if is_unique && ninja_chaos.is_some() {
                (
                    UniqueEstimateSource::PoeNinja,
                    match ninja_variant.as_deref() {
                        Some(v) => format!("poe.ninja base ({v})"),
                        None => "poe.ninja base".to_string(),
                    },
                )
            } else if is_unique {
                (
                    UniqueEstimateSource::Manual,
                    "Click Estimate Gear or Check Trade".to_string(),
                )
            } else {
                (
                    UniqueEstimateSource::Manual,
                    "Click to edit mods & check Trade".to_string(),
                )
            };

            CharacterItemEstimate {
                item_id: item.id.clone(),
                slot_id: item.inventory_id.clone(),
                slot_label: friendly_slot_label(&item.inventory_id).to_string(),
                name: item.name.clone(),
                base_type: item.base_type.clone(),
                frame_type: item.frame_type,
                ilvl: item.ilvl,
                icon: item.icon.clone(),
                links: item.links,
                corrupted: item.corrupted,
                is_relic: item.is_relic,
                mods,
                include_non_corrupted,
                match_base_type,
                ninja_chaos,
                ninja_variant,
                trade_chaos: None,
                trade_listing_count: 0,
                trade_query_url: None,
                last_queried_mods: Vec::new(),
                is_ninja_nobrainer: nobrainer,
                source,
                note,
                checking: false,
                error: None,
                paid_amount: None,
                paid_currency: None,
                paid_chaos: None,
                user_customized: false,
                is_gem: false,
                is_support_gem: false,
                gem_level: None,
                gem_quality: None,
                gem_imbued: false,
                is_viscera: false,
            }
        })
        .collect()
}

/// Canonical display & lookup name for a Skill Gem (accurately distinguishing normal Vaal gems
/// like `Vaal Impurity of Ice` from Vaal Transfigured gems like `Vaal Cold Snap (Cold Snap of Power)`,
/// matching both `poe.ninja` and GGG `/api/trade/data/items`).
pub fn gem_canonical_name(gem: &CharacterItem) -> String {
    crate::poe_api::resolve_gem_display_title(
        &gem.tooltip.display_title_override,
        &gem.tooltip.hybrid_title,
        &[
            gem.name.as_str(),
            gem.type_line.as_str(),
            gem.base_type.as_str(),
        ],
    )
}

fn gem_is_imbued(gem: &CharacterItem) -> bool {
    !crate::poe_api::collect_imbued_gem_lines(&gem.tooltip).is_empty()
}

/// Awakened PoE Trade `createGemFilters` (`create-item-filters.ts:465-520`) max natural gem level.
fn gem_natural_max_level(name: &str) -> u8 {
    let l = name.trim().to_ascii_lowercase();
    if matches!(
        l.as_str(),
        "empower support" | "enlighten support" | "enhance support"
    ) {
        3
    } else if l.starts_with("awakened ") {
        5
    } else if matches!(
        l.as_str(),
        "portal" | "detonate mines" | "brand recall" | "blood and sand" | "vaal breach"
    ) {
        1
    } else {
        20
    }
}

/// Instant `poe.ninja` `SkillGem` / `ImbuedGem` pricing lookup for an equipped socketed gem.
/// Returns `(chaos_price, variant_label, is_exact_variant_match)`.
pub fn lookup_character_gem_in_ninja(
    gem: &CharacterItem,
    prices: &PriceTable,
) -> (Option<f64>, Option<String>, bool) {
    if gem.frame_type != 4 || gem.is_abyss_jewel {
        return (None, None, false);
    }
    let canon = gem_canonical_name(gem);
    let is_vaal_transfigured = canon.contains(" (");
    let mut name_probes: Vec<(String, bool)> = Vec::with_capacity(4);
    let mut push_name_probe = |cand: &str, is_fallback_transfigured: bool| {
        let k = cand.trim().to_ascii_lowercase();
        if !k.is_empty() && !name_probes.iter().any(|(x, _)| x == &k) {
            name_probes.push((k, is_fallback_transfigured));
        }
    };
    push_name_probe(&canon, false);
    if is_vaal_transfigured {
        // If `poe.ninja` lacks a dedicated `"Vaal X (Transfigured Y)"` row, fall back ONLY to
        // `"Transfigured Y"` (`display_title_override`) as a non-exact baseline — NEVER to `"Vaal X"`!
        push_name_probe(&gem.tooltip.display_title_override, true);
    } else {
        for cand in [
            gem.type_line.as_str(),
            gem.base_type.as_str(),
            gem.name.as_str(),
        ] {
            push_name_probe(cand, false);
        }
    }

    let Some((candidates, used_transfigured_fallback)) = name_probes
        .iter()
        .find_map(|(k, fb)| prices.by_name.get(k).map(|rows| (rows, *fb)))
    else {
        return (None, None, false);
    };

    // 1. Imbued Gem lookup first (shared with `pricing.rs:price_skill_gem`)
    let imbued_lines = crate::poe_api::collect_imbued_gem_lines(&gem.tooltip);
    if let Some(best) = crate::pricing::match_imbued_gem_entry(candidates, &imbued_lines) {
        return (
            Some(best.chaos),
            Some(format!("Imbued: {}", best.variant)),
            false, // Imbued gems can still benefit from live Trade check
        );
    }

    let lvl = gem.gem_level.unwrap_or(1);
    let qual = gem.gem_quality.unwrap_or(0);
    let corr = gem.corrupted;
    let corr_s = if corr { "c" } else { "" };

    if let Some((p, exact_probe)) =
        crate::pricing::match_skill_gem_entry(candidates, lvl, qual, corr)
    {
        let is_exact = !used_transfigured_fallback
            && (p.variant == exact_probe
                || ((20..23).contains(&qual) && p.variant == format!("{lvl}/20{corr_s}"))
                || (qual == 0 && p.variant == format!("{lvl}{corr_s}")));
        let lbl = if p.variant.is_empty() {
            None
        } else {
            Some(p.variant.clone())
        };
        (Some(p.chaos), lbl, is_exact)
    } else {
        (None, None, false)
    }
}

/// Builds checkable Trade query rows for an equipped Skill Gem using Awakened PoE Trade's
/// `createGemFilters` (`create-item-filters.ts:465-520`).
pub fn build_checkable_mods_for_gem(gem: &CharacterItem) -> Vec<CheckableQueryMod> {
    let name = gem_canonical_name(gem);
    let max_lvl = gem_natural_max_level(&name);
    let is_transfigured = name.contains(" of ");
    let lvl = gem.gem_level.unwrap_or(1);
    let qual = gem.gem_quality.unwrap_or(0);
    let mut mods = Vec::new();

    let lvl_auto = lvl >= max_lvl;
    mods.push(CheckableQueryMod {
        id: format!("{}:gem_level", gem.id),
        kind: QueryModKind::GemLevel,
        raw_text: format!("Gem Level: {lvl}"),
        short_label: format!("Lv {lvl}"),
        template: String::new(),
        exact_lower: String::new(),
        trade_hash: None,
        rolled_value: Some(lvl as f64),
        roll_min: Some(1.0),
        roll_max: Some((max_lvl + 1) as f64),
        is_max_roll: lvl > max_lvl,
        is_constant_unique_mod: false,
        is_variant_mod: false,
        is_timeless_seed: false,
        range_min: Some(lvl as f64),
        range_max: None,
        exact_min: Some(lvl as f64),
        exact_max: None,
        exact_roll: true,
        option_text: None,
        priority: if lvl_auto { 96 } else { 45 },
        selected: lvl_auto,
        auto_selected: lvl_auto,
    });

    if qual > 0 {
        let qual_auto = max_lvl == 1
            || qual >= 20
            || (max_lvl == 20 && !is_transfigured && qual >= 16);
        mods.push(CheckableQueryMod {
            id: format!("{}:quality", gem.id),
            kind: QueryModKind::Quality,
            raw_text: format!("Quality: +{qual}%"),
            short_label: format!("Q{qual}%"),
            template: String::new(),
            exact_lower: String::new(),
            trade_hash: None,
            rolled_value: Some(qual as f64),
            roll_min: Some(0.0),
            roll_max: Some(23.0),
            is_max_roll: qual >= 23,
            is_constant_unique_mod: false,
            is_variant_mod: false,
            is_timeless_seed: false,
            range_min: Some(qual as f64),
            range_max: None,
            exact_min: Some(qual as f64),
            exact_max: None,
            exact_roll: true,
            option_text: None,
            priority: if qual_auto { 92 } else { 40 },
            selected: qual_auto,
            auto_selected: qual_auto,
        });
    }

    mods
}

/// Sorts equipped Gem estimates cleanly: **Active gems first**, then **Support gems**,
/// ordered **most expensive -> cheapest** within each group!
pub fn sort_gem_estimates(gems: &mut [CharacterItemEstimate]) {
    gems.sort_by(|a, b| {
        a.is_support_gem
            .cmp(&b.is_support_gem)
            .then_with(|| {
                let va = a.effective_chaos().unwrap_or(-1.0);
                let vb = b.effective_chaos().unwrap_or(-1.0);
                vb.total_cmp(&va)
            })
            .then_with(|| b.gem_level.unwrap_or(0).cmp(&a.gem_level.unwrap_or(0)))
            .then_with(|| b.gem_quality.unwrap_or(0).cmp(&a.gem_quality.unwrap_or(0)))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Builds the complete list of active equipped Skill Gems (`frame_type == 4`, excluding Abyssal
/// Jewels and inactive weapon-swap sockets), priced instantly via `poe.ninja` and sorted Active
/// first (expensive -> cheapest), then Support (expensive -> cheapest).
pub fn build_initial_character_gem_estimates(
    snap: &CharacterGearSnapshot,
    prices: &PriceTable,
    weapon_set_two: bool,
) -> Vec<CharacterItemEstimate> {
    let mut out: Vec<CharacterItemEstimate> = Vec::new();
    for host in &snap.equipped {
        let inactive_swap = if weapon_set_two {
            host.inventory_id == "Weapon" || host.inventory_id == "Offhand"
        } else {
            host.inventory_id == "Weapon2" || host.inventory_id == "Offhand2"
        };
        if inactive_swap {
            continue;
        }
        for sock in &host.socketed_items {
            if sock.frame_type != 4 || sock.is_abyss_jewel || sock.id.trim().is_empty() {
                continue;
            }
            let name = gem_canonical_name(sock);
            let is_support = sock.is_support || name.to_ascii_lowercase().ends_with(" support");
            let imbued = gem_is_imbued(sock);
            let (ninja_chaos, ninja_variant, is_exact) = lookup_character_gem_in_ninja(sock, prices);
            let mods = build_checkable_mods_for_gem(sock);
            let include_non_corrupted = !sock.corrupted;
            let nobrainer = ninja_chaos.is_some() && is_exact && !imbued;
            let (source, note) = if ninja_chaos.is_some() {
                (
                    UniqueEstimateSource::PoeNinja,
                    match ninja_variant.as_deref() {
                        Some(v) => format!("poe.ninja ({v})"),
                        None => "poe.ninja baseline".to_string(),
                    },
                )
            } else {
                (
                    UniqueEstimateSource::Manual,
                    "Click Estimate Gems or Check Trade".to_string(),
                )
            };

            out.push(CharacterItemEstimate {
                item_id: sock.id.clone(),
                slot_id: host.inventory_id.clone(),
                slot_label: friendly_slot_label(&host.inventory_id).to_string(),
                name,
                base_type: sock.base_type.clone(),
                frame_type: 4,
                ilvl: sock.ilvl,
                icon: sock.icon.clone(),
                links: 0,
                corrupted: sock.corrupted,
                is_relic: false,
                mods,
                include_non_corrupted,
                match_base_type: true,
                ninja_chaos,
                ninja_variant,
                trade_chaos: None,
                trade_listing_count: 0,
                trade_query_url: None,
                last_queried_mods: Vec::new(),
                is_ninja_nobrainer: nobrainer,
                source,
                note,
                checking: false,
                error: None,
                paid_amount: None,
                paid_currency: None,
                paid_chaos: None,
                user_customized: false,
                is_gem: true,
                is_support_gem: is_support,
                gem_level: sock.gem_level,
                gem_quality: sock.gem_quality,
                gem_imbued: imbued,
                is_viscera: false,
            });
        }
    }
    sort_gem_estimates(&mut out);
    out
}

/// Instant `poe.ninja` `Viscera` pricing lookup for an equipped Viscera piece.
/// Returns `(chaos_price, variant_hint)`.
pub fn lookup_character_viscera_in_ninja(
    item: &CharacterItem,
    prices: &PriceTable,
) -> (Option<f64>, Option<String>) {
    if !is_viscera_item(item) {
        return (None, None);
    }
    let mut probes: Vec<String> = Vec::with_capacity(3);
    for cand in [
        item.name.as_str(),
        item.type_line.as_str(),
        item.base_type.as_str(),
    ] {
        let k = cand.trim().to_ascii_lowercase();
        if !k.is_empty() && !probes.iter().any(|p| p == &k) {
            probes.push(k);
        }
    }
    let Some(candidates) = probes.iter().find_map(|k| prices.by_name.get(k)) else {
        return (None, None);
    };
    crate::pricing::match_viscera_entry(
        candidates,
        &item.tooltip.implicit_mods,
        &item.tooltip.explicit_mods,
    )
    .map(|(entry, include_hint)| {
        let hint = include_hint
            .then(|| entry.variant.trim().to_string())
            .filter(|s| !s.is_empty());
        (Some(entry.chaos), hint)
    })
    .unwrap_or((None, None))
}

/// Builds checkable Trade query rows for an equipped Viscera piece.
/// Pre-selects its rolled implicit modifier(s) with conservative roll floors (or exact caps for
/// downside/lower-is-better modifiers) and appends an optional unchecked Item Level filter.
pub fn build_checkable_mods_for_viscera(item: &CharacterItem) -> Vec<CheckableQueryMod> {
    let mut mods: Vec<CheckableQueryMod> = Vec::new();
    let mut seq = 0usize;

    let mut push_viscera_mod = |kind: QueryModKind, raw_line: &str| {
        let clean = crate::poe_api::strip_poe_markup(raw_line);
        let clean = clean.trim();
        if clean.is_empty() {
            return;
        }
        let lower = clean.to_ascii_lowercase();
        let template = normalize_trade_template(clean);
        let nums = extract_mod_numbers(clean);
        let val = if nums.len() >= 2 && template.contains("# to #") && lower.contains(" damage") {
            Some((nums[0] + nums[1]) * 0.5)
        } else {
            nums.first().copied()
        };
        let meta = find_item_mod_meta(item, kind, clean);
        let roll_min = meta.and_then(|m| m.roll_min);
        let roll_max = meta.and_then(|m| m.roll_max);
        let trade_hash = meta.and_then(|m| m.trade_hash.clone());
        let lower_better = is_lower_better_mod(&lower);

        let (range_min, range_max, exact_min, exact_max, is_max_roll) = match val {
            Some(v) => {
                if let (Some(mn), Some(mx)) = (roll_min, roll_max) {
                    if mx > mn + 1e-6 {
                        if lower_better {
                            let perfect = v <= mn + 1e-6;
                            let r_max = awakened_percent_roll_delta_ceil(v, mn, mx);
                            (None, Some(r_max), None, Some(v), perfect)
                        } else {
                            let perfect = v >= mx - 1e-6;
                            let r_min = awakened_percent_roll_delta_floor(v, mn, mx);
                            (Some(r_min), None, Some(v), None, perfect)
                        }
                    } else if lower_better {
                        (None, Some(v), None, Some(v), false)
                    } else {
                        (Some(v), None, Some(v), None, false)
                    }
                } else if lower_better {
                    let r_max = (v * 1.10).ceil();
                    (None, Some(r_max), None, Some(v), false)
                } else {
                    let r_min = awakened_percent_roll_floor(v);
                    (Some(r_min), None, Some(v), None, false)
                }
            }
            None => (None, None, None, None, false),
        };

        let exact_roll = is_max_roll || val.is_some_and(|v| v <= 3.0 && (v - v.round()).abs() < 0.01);
        let is_implicit = kind == QueryModKind::Implicit;
        mods.push(CheckableQueryMod {
            id: format!("{}:vm{seq}", item.id),
            kind,
            raw_text: clean.to_string(),
            short_label: shorten_mod_label(clean),
            template,
            exact_lower: lower,
            trade_hash,
            rolled_value: val,
            roll_min,
            roll_max,
            is_max_roll,
            is_constant_unique_mod: false,
            is_variant_mod: is_implicit,
            is_timeless_seed: false,
            range_min,
            range_max,
            exact_min,
            exact_max,
            exact_roll,
            option_text: None,
            priority: if is_implicit { 95 } else { 80 },
            selected: is_implicit,
            auto_selected: is_implicit,
        });
        seq += 1;
    };

    for line in &item.tooltip.implicit_mods {
        push_viscera_mod(QueryModKind::Implicit, line);
    }
    for line in &item.tooltip.explicit_mods {
        push_viscera_mod(QueryModKind::Explicit, line);
    }

    if item.ilvl > 0 {
        let ilvl = item.ilvl as f64;
        mods.push(CheckableQueryMod {
            id: format!("{}:ilvl", item.id),
            kind: QueryModKind::ItemLevel,
            raw_text: format!("Item Level: {}", item.ilvl),
            short_label: format!("iLvl {}", item.ilvl),
            template: String::new(),
            exact_lower: String::new(),
            trade_hash: None,
            rolled_value: Some(ilvl),
            roll_min: Some(1.0),
            roll_max: Some(100.0),
            is_max_roll: false,
            is_constant_unique_mod: false,
            is_variant_mod: false,
            is_timeless_seed: false,
            range_min: Some(ilvl),
            range_max: None,
            exact_min: Some(ilvl),
            exact_max: None,
            exact_roll: true,
            option_text: None,
            priority: 30,
            selected: false,
            auto_selected: false,
        });
    }

    mods
}

/// Builds the complete list of equipped Viscera (`VisceraHead`, `VisceraBody`, `VisceraArm`,
/// `VisceraLeg`) priced instantly via `poe.ninja` with checkable rolled implicit filters.
pub fn build_initial_character_viscera_estimates(
    snap: &CharacterGearSnapshot,
    prices: &PriceTable,
) -> Vec<CharacterItemEstimate> {
    let mut items: Vec<&CharacterItem> = snap
        .viscera
        .iter()
        .filter(|i| !i.id.trim().is_empty())
        .collect();
    items.sort_by(|a, b| {
        crate::poe_api::viscera_slot_order(&a.inventory_id)
            .cmp(&crate::poe_api::viscera_slot_order(&b.inventory_id))
            .then_with(|| a.name.cmp(&b.name))
    });

    items
        .into_iter()
        .map(|item| {
            let (ninja_chaos, ninja_variant) = lookup_character_viscera_in_ninja(item, prices);
            let mods = build_checkable_mods_for_viscera(item);
            let (source, note) = if ninja_chaos.is_some() {
                (
                    UniqueEstimateSource::PoeNinja,
                    "poe.ninja baseline".to_string(),
                )
            } else {
                (
                    UniqueEstimateSource::Manual,
                    "Click Estimate Viscera or Check Trade".to_string(),
                )
            };
            CharacterItemEstimate {
                item_id: item.id.clone(),
                slot_id: item.inventory_id.clone(),
                slot_label: friendly_slot_label(&item.inventory_id).to_string(),
                name: item.name.clone(),
                base_type: item.base_type.clone(),
                frame_type: if item.frame_type == 0 {
                    15
                } else {
                    item.frame_type
                },
                ilvl: item.ilvl,
                icon: item.icon.clone(),
                links: 0,
                corrupted: item.corrupted,
                is_relic: false,
                mods,
                include_non_corrupted: false,
                match_base_type: true,
                ninja_chaos,
                ninja_variant,
                trade_chaos: None,
                trade_listing_count: 0,
                trade_query_url: None,
                last_queried_mods: Vec::new(),
                is_ninja_nobrainer: false,
                source,
                note,
                checking: false,
                error: None,
                paid_amount: None,
                paid_currency: None,
                paid_chaos: None,
                user_customized: false,
                is_gem: false,
                is_support_gem: false,
                gem_level: None,
                gem_quality: None,
                gem_imbued: false,
                is_viscera: true,
            }
        })
        .collect()
}

/// Applies persisted SQLite cost-basis records, saved user checkbox/option preferences, AND
/// saved Trade API price checks onto the active `CharacterItemEstimate` list across restarts.
pub fn apply_gear_costs(
    estimates: &mut [CharacterItemEstimate],
    costs: &HashMap<String, crate::db::GearCostRecord>,
) {
    for row in estimates {
        if let Some(rec) = costs.get(&row.item_id) {
            row.paid_amount = rec.paid_amount;
            row.paid_currency = rec.paid_currency.clone();
            row.paid_chaos = rec.paid_chaos;
            if let Some(ref prefs) = rec.query_prefs {
                row.include_non_corrupted = prefs.include_non_corrupted;
                row.match_base_type = prefs.match_base_type;
                for m in &mut row.mods {
                    if let Some(pm) = prefs.mods.iter().find(|p| p.id == m.id) {
                        m.selected = pm.selected;
                        if m.has_exact_toggle() {
                            m.exact_roll = pm.exact_roll;
                        }
                    }
                }
                row.user_customized = true;
            }
            if row.trade_chaos.is_none() {
                if let Some(tc) = rec.trade_chaos.filter(|v| v.is_finite() && *v > 0.0) {
                    row.trade_chaos = Some(tc);
                    row.trade_listing_count = rec.trade_listing_count;
                    row.trade_query_url = rec.trade_query_url.clone();
                    row.source = UniqueEstimateSource::TradeMatched;
                    if let Some(ref note) = rec.trade_note {
                        if !note.trim().is_empty() {
                            row.note = note.clone();
                        }
                    }
                } else if row.trade_query_url.is_none() && rec.trade_query_url.is_some() {
                    row.trade_query_url = rec.trade_query_url.clone();
                }
            }
        }
    }
}

pub fn trade_currency_to_chaos(amount: f64, currency: &str, prices: &PriceTable) -> Option<f64> {
    if amount <= 0.0 || !amount.is_finite() {
        return None;
    }
    let cur = currency.trim().to_ascii_lowercase();
    let unit = match cur.as_str() {
        "chaos" => 1.0,
        "divine" => prices.divine_chaos.max(1.0),
        "mirror" => prices.currency_chaos("Mirror of Kalandra")?,
        "mirror-shard" => prices.currency_chaos("Mirror Shard")?,
        "exalted" => prices.currency_chaos("Exalted Orb").unwrap_or(15.0),
        "alch" => prices.currency_chaos("Orb of Alchemy").unwrap_or(0.1),
        "alt" => prices.currency_chaos("Orb of Alteration").unwrap_or(0.1),
        "fuse" => prices.currency_chaos("Orb of Fusing").unwrap_or(0.2),
        "vaal" => prices.currency_chaos("Vaal Orb").unwrap_or(0.5),
        "regal" => prices.currency_chaos("Regal Orb").unwrap_or(0.5),
        "gcp" => prices.currency_chaos("Gemcutter's Prism").unwrap_or(1.0),
        "blessed" => prices.currency_chaos("Blessed Orb").unwrap_or(0.2),
        "chisel" => prices.currency_chaos("Cartographer's Chisel").unwrap_or(0.3),
        "scour" => prices.currency_chaos("Orb of Scouring").unwrap_or(0.3),
        "regret" => prices.currency_chaos("Orb of Regret").unwrap_or(0.4),
        "annul" => prices.currency_chaos("Orb of Annulment").unwrap_or(4.0),
        "ancient" => prices.currency_chaos("Ancient Orb").unwrap_or(5.0),
        "sacred" => prices.currency_chaos("Sacred Orb").unwrap_or(20.0),
        "orb-of-conflict" => prices.currency_chaos("Orb of Conflict").unwrap_or(40.0),
        "fracturing" | "fracturing-orb" => prices.currency_chaos("Fracturing Orb")?,
        "hinekoras-lock" => prices.currency_chaos("Hinekora's Lock")?,
        _ => return None,
    };
    Some(amount * unit)
}

pub fn compute_robust_trade_median(mut chaos_prices: Vec<f64>) -> Option<f64> {
    chaos_prices.retain(|v| v.is_finite() && *v > 0.0);
    if chaos_prices.is_empty() {
        return None;
    }
    chaos_prices.sort_by(|a, b| a.total_cmp(b));
    let slice = if chaos_prices.len() >= 5 {
        let end = chaos_prices.len().min(7);
        &chaos_prices[1..end]
    } else {
        &chaos_prices[..]
    };
    let mid = slice.len() / 2;
    if slice.len() % 2 == 1 {
        Some(slice[mid])
    } else {
        Some((slice[mid - 1] + slice[mid]) * 0.5)
    }
}

#[derive(Debug, Clone)]
pub struct TradeEstimateOutcome {
    pub trade_chaos: Option<f64>,
    pub listing_count: u32,
    pub query_url: Option<String>,
    pub matched_mods: Vec<String>,
    pub source: UniqueEstimateSource,
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TradeGemItemsCache {
    fetched_at: DateTime<Utc>,
    /// Lowercase gem text -> `(type_option, optional_discriminator)` (handles Transfigured gems!).
    gems: HashMap<String, (String, Option<String>)>,
}

type GemItemsLookupMap = HashMap<String, (String, Option<String>)>;

/// Parses GGG `/api/trade/data/items` (`id == "gem"`) into a lowercase display-name lookup map
/// yielding `(trade_type_option, optional_discriminator)` for every standard, Vaal, Transfigured,
/// and Vaal Transfigured Skill Gem.
fn parse_gem_items_from_trade_json(root: &serde_json::Value) -> GemItemsLookupMap {
    let mut map: GemItemsLookupMap = HashMap::new();
    let Some(groups) = root.get("result").and_then(|v| v.as_array()) else {
        return map;
    };
    for grp in groups {
        let Some(gid) = grp.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if gid != "gem" && gid != "gems" {
            continue;
        }
        let Some(entries) = grp.get("entries").and_then(|v| v.as_array()) else {
            continue;
        };
        for e in entries {
            let typ = e
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            // Standard gems in GGG's API omit `"text"` and provide only `{"type": "Absolution"}`;
            // Transfigured & Vaal Transfigured gems provide `"text"`, `"type"`, and `"disc"`.
            let text = e
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(typ);
            let disc = e
                .get("disc")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if !text.is_empty() && !typ.is_empty() {
                map.insert(text.to_ascii_lowercase(), (typ.to_string(), disc.clone()));
                if disc.is_none() && !text.eq_ignore_ascii_case(typ) {
                    map.entry(typ.to_ascii_lowercase())
                        .or_insert_with(|| (typ.to_string(), None));
                }
            }
        }
    }
    map
}

/// Resolves the exact GGG Trade API `query.type` JSON value for any Skill Gem (including
/// `{ "option": "Frostblink", "discriminator": "alt_x" }` for Transfigured Gems and
/// `{ "option": "Vaal Cold Snap", "discriminator": "alt_x" }` for Vaal Transfigured Gems).
fn resolve_gem_trade_type(
    item: &CharacterItem,
    gem_items_map: &GemItemsLookupMap,
) -> serde_json::Value {
    let canon = gem_canonical_name(item);
    let mut probes: Vec<String> = Vec::with_capacity(4);
    probes.push(canon.to_ascii_lowercase());
    let ov = item.tooltip.display_title_override.trim();
    let hyb = item.tooltip.hybrid_title.trim();
    if !hyb.is_empty() && !ov.is_empty() {
        probes.push(format!("{hyb} ({ov})").to_ascii_lowercase());
    }
    if !ov.is_empty() {
        probes.push(ov.to_ascii_lowercase());
    }
    if !item.type_line.trim().is_empty() {
        probes.push(item.type_line.trim().to_ascii_lowercase());
    }
    for key in probes {
        if let Some((opt, disc)) = gem_items_map.get(&key) {
            return match disc {
                Some(d) => serde_json::json!({ "option": opt, "discriminator": d }),
                None => serde_json::json!(opt),
            };
        }
    }
    serde_json::json!(canon)
}

#[derive(Clone)]
pub struct TradePriceClient {
    client: reqwest::Client,
    ninja_client: reqwest::Client,
    search_limiter: GggRateLimiter,
    fetch_limiter: GggRateLimiter,
    stats_index: Arc<RwLock<Option<Arc<TradeStatsIndex>>>>,
    stats_fetch_lock: Arc<tokio::sync::Mutex<()>>,
    gem_items_index: Arc<RwLock<Option<Arc<GemItemsLookupMap>>>>,
    gem_fetch_lock: Arc<tokio::sync::Mutex<()>>,
    unique_rolls: Arc<RwLock<Option<Arc<UniqueRollIndex>>>>,
    rolls_fetch_lock: Arc<tokio::sync::Mutex<()>>,
}

impl TradePriceClient {
    pub fn with_limiters(
        search_limiter: GggRateLimiter,
        fetch_limiter: GggRateLimiter,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(GGG_USER_AGENT)
            .build()
            .context("Failed to create GGG Trade HTTP client")?;
        let ninja_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(USER_AGENT)
            .build()
            .context("Failed to create poe.ninja HTTP client")?;
        Ok(Self {
            client,
            ninja_client,
            search_limiter,
            fetch_limiter,
            stats_index: Arc::new(RwLock::new(None)),
            stats_fetch_lock: Arc::new(tokio::sync::Mutex::new(())),
            gem_items_index: Arc::new(RwLock::new(None)),
            gem_fetch_lock: Arc::new(tokio::sync::Mutex::new(())),
            unique_rolls: Arc::new(RwLock::new(None)),
            rolls_fetch_lock: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    /// Loads (or fetches once per 24h from `/api/trade/data/items` - 1 unauthenticated call)
    /// the exact `(option, discriminator)` map for all Skill Gems including Transfigured Gems.
    async fn load_or_fetch_gem_items(&self) -> Arc<GemItemsLookupMap> {
        if let Some(m) = self.gem_items_index.read().await.as_ref() {
            return Arc::clone(m);
        }
        let _single = self.gem_fetch_lock.lock().await;
        if let Some(m) = self.gem_items_index.read().await.as_ref() {
            return Arc::clone(m);
        }
        let cache_p = trade_items_cache_path();
        if let Ok(raw) = tokio::fs::read_to_string(&cache_p).await {
            if let Ok(cached) = serde_json::from_str::<TradeGemItemsCache>(&raw) {
                if cached.gems.len() >= 100
                    && (Utc::now() - cached.fetched_at).num_hours() < STATS_CACHE_TTL_HOURS
                {
                    let arc_map = Arc::new(cached.gems);
                    *self.gem_items_index.write().await = Some(Arc::clone(&arc_map));
                    return arc_map;
                }
            }
        }
        let url = format!("{TRADE_BASE_URL}/api/trade/data/items");
        let mut map: GemItemsLookupMap = HashMap::new();
        if let Ok(resp) = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(root) = resp.json::<serde_json::Value>().await {
                    map = parse_gem_items_from_trade_json(&root);
                }
            }
        }
        let arc_map = Arc::new(map);
        if !arc_map.is_empty() {
            #[derive(Serialize)]
            struct TradeGemItemsCacheRef<'a> {
                fetched_at: DateTime<Utc>,
                gems: &'a GemItemsLookupMap,
            }
            let payload = TradeGemItemsCacheRef {
                fetched_at: Utc::now(),
                gems: arc_map.as_ref(),
            };
            if let Ok(bytes) = serde_json::to_vec(&payload) {
                let p = cache_p.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = crate::config::atomic_write_cache_bytes(&p, &bytes);
                })
                .await;
            }
            *self.gem_items_index.write().await = Some(Arc::clone(&arc_map));
        }
        arc_map
    }

    /// Loads (or fetches once per 24h from `poe.ninja`'s 5 Unique overviews - zero GGG quota)
    /// the official `(min, max)` modifier roll ranges for every Unique item in Path of Exile.
    pub async fn load_or_fetch_unique_rolls(&self, trade_league: &str) -> Arc<UniqueRollIndex> {
        if let Some(idx) = self.unique_rolls.read().await.as_ref() {
            return Arc::clone(idx);
        }
        let _single = self.rolls_fetch_lock.lock().await;
        if let Some(idx) = self.unique_rolls.read().await.as_ref() {
            return Arc::clone(idx);
        }
        let cache_path = unique_rolls_cache_path();
        if let Ok(raw) = tokio::fs::read_to_string(&cache_path).await {
            if let Ok(cached) = serde_json::from_str::<CachedUniqueRollsFile>(&raw) {
                let age_h = Utc::now()
                    .signed_duration_since(cached.fetched_at)
                    .num_hours();
                if age_h <= UNIQUE_ROLLS_CACHE_TTL_HOURS && !cached.by_name.is_empty() {
                    let idx = Arc::new(UniqueRollIndex {
                        by_name: cached.by_name,
                    });
                    *self.unique_rolls.write().await = Some(Arc::clone(&idx));
                    return idx;
                }
            }
        }

        let league = if trade_league.trim().is_empty() {
            "Standard"
        } else {
            trade_league.trim()
        };
        let fetch_cat = |cat: &'static str| {
            let url = format!(
                "https://poe.ninja/poe1/api/economy/stash/current/item/overview?league={}&type={}",
                urlencoding::encode(league),
                cat
            );
            let nc = self.ninja_client.clone();
            async move {
                let resp = nc.get(&url).header("Accept", "application/json").send().await.ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<serde_json::Value>().await.ok()
            }
        };
        let (r1, r2, r3, r4, r5) = tokio::join!(
            fetch_cat("UniqueWeapon"),
            fetch_cat("UniqueArmour"),
            fetch_cat("UniqueAccessory"),
            fetch_cat("UniqueFlask"),
            fetch_cat("UniqueJewel"),
        );
        let mut by_name: HashMap<String, Vec<UniqueModRange>> = HashMap::new();
        for root in [r1, r2, r3, r4, r5].into_iter().flatten() {
            let Some(lines) = root.get("lines").and_then(|v| v.as_array()) else {
                continue;
            };
            for line in lines {
                let Some(name) = line.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let key = name.trim().to_ascii_lowercase();
                if key.is_empty() {
                    continue;
                }
                let entry_vec = by_name.entry(key).or_default();
                for field in ["explicitModifiers", "implicitModifiers"] {
                    let Some(arr) = line.get(field).and_then(|v| v.as_array()) else {
                        continue;
                    };
                    for m in arr {
                        let Some(txt) = m.get("text").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if let Some(parsed) = parse_unique_mod_range(txt) {
                            if let Some(existing) = entry_vec
                                .iter_mut()
                                .find(|e| e.template == parsed.template)
                            {
                                // Keep the widest variable range across entries (avoid overwriting with constant)
                                if existing.is_constant && !parsed.is_constant {
                                    *existing = parsed;
                                } else if !existing.is_constant && !parsed.is_constant {
                                    existing.min = existing.min.min(parsed.min);
                                    existing.max = existing.max.max(parsed.max);
                                }
                            } else {
                                entry_vec.push(parsed);
                            }
                        }
                    }
                }
            }
        }

        if !by_name.is_empty() {
            #[derive(Serialize)]
            struct CachedUniqueRollsRef<'a> {
                fetched_at: DateTime<Utc>,
                by_name: &'a HashMap<String, Vec<UniqueModRange>>,
            }
            let cached = CachedUniqueRollsRef {
                fetched_at: Utc::now(),
                by_name: &by_name,
            };
            if let Ok(bytes) = serde_json::to_vec(&cached) {
                let p = cache_path.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = crate::config::atomic_write_cache_bytes(&p, &bytes);
                })
                .await;
            }
        }

        let idx = Arc::new(UniqueRollIndex { by_name });
        *self.unique_rolls.write().await = Some(Arc::clone(&idx));
        idx
    }

    async fn load_or_fetch_stats(&self) -> Result<Arc<TradeStatsIndex>> {
        if let Some(idx) = self.stats_index.read().await.as_ref() {
            return Ok(Arc::clone(idx));
        }
        let _single = self.stats_fetch_lock.lock().await;
        if let Some(idx) = self.stats_index.read().await.as_ref() {
            return Ok(Arc::clone(idx));
        }

        let cache_path = trade_stats_cache_path();
        if let Ok(raw) = tokio::fs::read_to_string(&cache_path).await {
            if let Ok(cached) = serde_json::from_str::<CachedStatsFile>(&raw) {
                let age_h = Utc::now().signed_duration_since(cached.fetched_at).num_hours();
                if age_h <= STATS_CACHE_TTL_HOURS && !cached.groups.is_empty() {
                    let idx = Arc::new(TradeStatsIndex::from_groups(cached.groups));
                    *self.stats_index.write().await = Some(Arc::clone(&idx));
                    return Ok(idx);
                }
            }
        }

        let url = format!("{TRADE_BASE_URL}/api/trade/data/stats");
        let resp = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Failed fetching GGG trade stats dictionary")?;
        if !resp.status().is_success() {
            bail!("GGG trade stats dictionary HTTP {}", resp.status());
        }
        let body = resp.text().await?;
        #[derive(Deserialize)]
        struct StatsRoot {
            result: Vec<TradeStatGroup>,
        }
        let parsed: StatsRoot =
            serde_json::from_str(&body).context("Failed parsing GGG trade stats JSON")?;

        #[derive(Serialize)]
        struct CachedStatsRef<'a> {
            fetched_at: DateTime<Utc>,
            groups: &'a [TradeStatGroup],
        }
        let cached = CachedStatsRef {
            fetched_at: Utc::now(),
            groups: &parsed.result,
        };
        if let Ok(bytes) = serde_json::to_vec(&cached) {
            let p = cache_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = crate::config::atomic_write_cache_bytes(&p, &bytes);
            })
            .await;
        }

        let idx = Arc::new(TradeStatsIndex::from_groups(parsed.result));
        *self.stats_index.write().await = Some(Arc::clone(&idx));
        Ok(idx)
    }

    async fn run_trade_search(
        &self,
        trade_league: &str,
        payload: &serde_json::Value,
        cancel: Option<&AtomicBool>,
    ) -> Result<(String, Vec<String>, u32)> {
        if !self.search_limiter.acquire_cancellable(cancel).await {
            bail!("Cancelled");
        }
        let url = format!(
            "{TRADE_BASE_URL}/api/trade/search/{}",
            urlencoding::encode(trade_league.trim())
        );
        let resp = self
            .client
            .post(&url)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .json(payload)
            .send()
            .await
            .context("Trade search request failed")?;
        let status = resp.status();
        self.search_limiter
            .record_response_headers(resp.headers(), status.as_u16());
        if status.as_u16() == 429 {
            let wait_s = self.search_limiter.snapshot().waiting_secs.ceil() as u64;
            if wait_s > 0 {
                bail!("Trade API rate limited (429 — wait {wait_s}s)");
            }
            bail!("Trade API rate limited (429)");
        }
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            bail!("Trade search HTTP {status}: {}", txt.chars().take(160).collect::<String>());
        }
        #[derive(Deserialize)]
        struct SearchResp {
            id: String,
            #[serde(default)]
            result: Vec<String>,
            #[serde(default)]
            total: u32,
        }
        let parsed: SearchResp = resp.json().await.context("Invalid trade search JSON")?;
        Ok((parsed.id, parsed.result, parsed.total))
    }

    async fn fetch_trade_listings_chaos(
        &self,
        query_id: &str,
        listing_ids: &[String],
        prices: &PriceTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<f64>> {
        if listing_ids.is_empty() {
            return Ok(Vec::new());
        }
        if !self.fetch_limiter.acquire_cancellable(cancel).await {
            bail!("Cancelled");
        }
        let batch: Vec<&str> = listing_ids.iter().take(10).map(String::as_str).collect();
        let url = format!(
            "{TRADE_BASE_URL}/api/trade/fetch/{}?query={}",
            batch.join(","),
            urlencoding::encode(query_id)
        );
        let resp = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .context("Trade fetch request failed")?;
        let status = resp.status();
        self.fetch_limiter
            .record_response_headers(resp.headers(), status.as_u16());
        if status.as_u16() == 429 {
            let wait_s = self.fetch_limiter.snapshot().waiting_secs.ceil() as u64;
            if wait_s > 0 {
                bail!("Trade fetch rate limited (429 — wait {wait_s}s)");
            }
            bail!("Trade fetch rate limited (429)");
        }
        if !status.is_success() {
            bail!("Trade fetch HTTP {status}");
        }

        #[derive(Deserialize)]
        struct FetchPrice {
            #[serde(default)]
            amount: f64,
            #[serde(default)]
            currency: String,
        }
        #[derive(Deserialize)]
        struct FetchListing {
            #[serde(default)]
            price: Option<FetchPrice>,
        }
        #[derive(Deserialize)]
        struct FetchEntry {
            #[serde(default)]
            listing: Option<FetchListing>,
        }
        #[derive(Deserialize)]
        struct FetchRoot {
            #[serde(default)]
            result: Vec<Option<FetchEntry>>,
        }

        let root: FetchRoot = resp.json().await.context("Invalid trade fetch JSON")?;
        let mut out = Vec::with_capacity(root.result.len());
        for entry in root.result.into_iter().flatten() {
            if let Some(price) = entry.listing.and_then(|l| l.price) {
                if let Some(c) = trade_currency_to_chaos(price.amount, &price.currency, prices) {
                    out.push(c);
                }
            }
        }
        Ok(out)
    }

    /// Queries GGG's official Trade API using the exact selected `CheckableQueryMod` rows on an
    /// item (`Unique`, `Rare`, `Cluster Jewel`, or `Flask`), applying Awakened PoE Trade query
    /// hygiene (`collapse: true`, `mirrored: false`, `foulborn_item: false`, `negated` sign swap,
    /// Flask hybrid `NOT` filter, and non-destructive batch relaxation that stops immediately at `total >= 1`).
    #[allow(clippy::too_many_arguments)]
    pub async fn estimate_item_from_selection(
        &self,
        trade_league: &str,
        item: &CharacterItem,
        selected_mods: &[CheckableQueryMod],
        include_non_corrupted: bool,
        match_base_type: bool,
        allow_relaxation: bool,
        prices: &PriceTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<TradeEstimateOutcome> {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            bail!("Cancelled");
        }
        let needs_stats = selected_mods.iter().any(|m| {
            m.selected
                && matches!(
                    m.kind,
                    QueryModKind::Influence
                        | QueryModKind::Pseudo
                        | QueryModKind::Enchant
                        | QueryModKind::Implicit
                        | QueryModKind::Fractured
                        | QueryModKind::Explicit
                        | QueryModKind::Crafted
                )
        });
        let stats_idx = if needs_stats {
            Some(self.load_or_fetch_stats().await?)
        } else {
            None
        };
        let is_gem = item.frame_type == 4 && !item.is_abyss_jewel;
        let is_viscera = is_viscera_item(item);
        let is_unique = !is_viscera && matches!(item.frame_type, 3 | 9 | 10);
        let gem_items_map = if is_gem {
            Some(self.load_or_fetch_gem_items().await)
        } else {
            None
        };
        let is_flask = item.inventory_id.eq_ignore_ascii_case("Flask")
            || item.base_type.to_ascii_lowercase().contains("flask");
        let prefer_local = matches!(
            item.inventory_id.as_str(),
            "Weapon" | "Weapon2" | "Helm" | "BodyArmour" | "Gloves" | "Boots" | "Offhand" | "Offhand2"
        );

        let mut links_min: Option<u8> = None;
        let mut quality_min: Option<f64> = None;
        let mut ilvl_min: Option<u16> = None;
        let mut gem_level_min: Option<u8> = None;
        let mut es_min: Option<f64> = None;
        let mut ar_min: Option<f64> = None;
        let mut ev_min: Option<f64> = None;
        let mut ward_min: Option<f64> = None;
        let mut block_min: Option<f64> = None;
        let mut dps_min: Option<f64> = None;
        let mut pdps_min: Option<f64> = None;
        let mut edps_min: Option<f64> = None;
        let mut aps_min: Option<f64> = None;
        let mut crit_min: Option<f64> = None;
        let mut active_labels: Vec<String> = Vec::new();
        let base_l = item.base_type.to_ascii_lowercase();
        let is_adorned_magic_jewel = item.frame_type == 1
            && (base_l.contains("jewel") || item.is_abyss_jewel)
            && !base_l.contains("cluster jewel");

        struct ResolvedStat {
            short_label: String,
            stat_id: String,
            min_filter: Option<f64>,
            max_filter: Option<f64>,
            option_id: Option<serde_json::Value>,
            is_timeless_seed: bool,
            is_variant_mod: bool,
            is_max_roll: bool,
            priority: u8,
        }
        let mut resolved_stats: Vec<ResolvedStat> = Vec::new();
        let mut unmapped_count = 0usize;

        for m in selected_mods.iter().filter(|m| m.selected) {
            match m.kind {
                QueryModKind::Links => {
                    if let Some(v) = m.active_min_filter() {
                        links_min = Some(v.round().clamp(1.0, 6.0) as u8);
                        active_labels.push(m.short_label.clone());
                    }
                }
                QueryModKind::Quality => {
                    if let Some(v) = m.active_min_filter() {
                        quality_min = Some(v.round().max(1.0));
                        active_labels.push(m.short_label.clone());
                    }
                }
                QueryModKind::DefenceEs => {
                    es_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::DefenceArmour => {
                    ar_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::DefenceEvasion => {
                    ev_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::DefenceWard => {
                    ward_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::DefenceBlock => {
                    block_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::WeaponTotalDps => {
                    dps_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::WeaponPhysDps => {
                    pdps_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::WeaponEleDps => {
                    edps_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::WeaponAps => {
                    aps_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::WeaponCrit => {
                    crit_min = m.active_min_filter();
                    active_labels.push(m.short_label.clone());
                }
                QueryModKind::ItemLevel => {
                    if let Some(v) = m.active_min_filter() {
                        ilvl_min = Some(v.round().clamp(1.0, 100.0) as u16);
                        active_labels.push(m.short_label.clone());
                    }
                }
                QueryModKind::GemLevel => {
                    if let Some(v) = m.active_min_filter() {
                        gem_level_min = Some(v.round().clamp(1.0, 30.0) as u8);
                        active_labels.push(m.short_label.clone());
                    }
                }
                QueryModKind::Influence
                | QueryModKind::Pseudo
                | QueryModKind::Enchant
                | QueryModKind::Implicit
                | QueryModKind::Fractured
                | QueryModKind::Explicit
                | QueryModKind::Crafted => {
                    if let Some(res) = stats_idx
                        .as_deref()
                        .and_then(|idx| idx.resolve(m, prefer_local))
                    {
                        let a_min = m.active_min_filter();
                        let a_max = m.active_max_filter();
                        // Awakened `getMinMax`: invert sign and swap min/max when matched via negated polarity
                        let (send_min, send_max) = if res.negated {
                            (a_max.map(|v| -v), a_min.map(|v| -v))
                        } else {
                            (a_min, a_max)
                        };
                        resolved_stats.push(ResolvedStat {
                            short_label: m.short_label.clone(),
                            stat_id: res.stat_id,
                            min_filter: send_min,
                            max_filter: send_max,
                            option_id: res.option_id,
                            is_timeless_seed: m.is_timeless_seed,
                            is_variant_mod: m.is_variant_mod,
                            is_max_roll: m.is_max_roll,
                            priority: m.priority,
                        });
                    } else {
                        unmapped_count += 1;
                    }
                }
            }
        }
        // Keep Timeless seeds, Variant mods, max rolls & highest-priority stats FIRST so optional
        // batch relaxation NEVER drops an item's defining Variant / Timeless seed modifier!
        resolved_stats.sort_by_key(|a| {
            std::cmp::Reverse((
                a.is_timeless_seed,
                a.is_variant_mod,
                a.is_max_roll,
                a.priority,
            ))
        });
        let min_required_stats = resolved_stats
            .iter()
            .filter(|r| r.is_timeless_seed || r.is_variant_mod)
            .count();

        // Awakened `applyFlaskHybridMod` (`flasks.ts`): Magic flask with `#% increased Charge Recovery`
        // and WITHOUT `#% increased effect` adds a `NOT explicit.stat_2448920197` exclusion group!
        let add_flask_not_effect = is_flask
            && item.frame_type == 1
            && selected_mods.iter().any(|m| {
                m.selected
                    && m.kind == QueryModKind::Explicit
                    && m.template == "#% increased charge recovery"
            })
            && !selected_mods.iter().any(|m| {
                m.kind == QueryModKind::Explicit && m.template == "#% increased effect"
            });

        let build_payload = |stat_count: usize, lk_req: Option<u8>, non_corr: bool| -> serde_json::Value {
            let filters: Vec<serde_json::Value> = resolved_stats
                .iter()
                .take(stat_count)
                .map(|rm| {
                    let mut val_obj = serde_json::Map::new();
                    if let Some(mn) = rm.min_filter {
                        val_obj.insert("min".to_string(), serde_json::json!(mn));
                    }
                    if let Some(mx) = rm.max_filter {
                        val_obj.insert("max".to_string(), serde_json::json!(mx));
                    }
                    if let Some(ref opt) = rm.option_id {
                        val_obj.insert("option".to_string(), opt.clone());
                    }
                    serde_json::json!({
                        "id": rm.stat_id,
                        "value": serde_json::Value::Object(val_obj),
                        "disabled": false,
                    })
                })
                .collect();

            let mut stat_groups = vec![serde_json::json!({
                "type": "and",
                "filters": filters,
                "disabled": false
            })];
            if add_flask_not_effect {
                stat_groups.push(serde_json::json!({
                    "type": "not",
                    "filters": [{ "id": FLASK_INCR_EFFECT_STAT_ID }],
                    "disabled": false
                }));
            }

            let mut root_filters = serde_json::Map::new();
            let mut misc_inner = serde_json::Map::new();
            if non_corr {
                misc_inner.insert(
                    "corrupted".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            } else if is_adorned_magic_jewel || is_gem {
                // Awakened `create-item-filters.ts:288-299, 493-496`: exact corruption filter on
                // Magic Adorned Jewels & Skill Gems (`corrupted: true/false`).
                misc_inner.insert(
                    "corrupted".to_string(),
                    serde_json::json!({ "option": if item.corrupted { "true" } else { "false" } }),
                );
            }
            if is_gem {
                if let Some(gl) = gem_level_min {
                    misc_inner.insert("gem_level".to_string(), serde_json::json!({ "min": gl }));
                }
                if !gem_is_imbued(item)
                    && item.corrupted
                    && item.gem_level.unwrap_or(0) >= 20
                {
                    // Awakened `create-item-filters.ts:498-502`: exclude Imbued gems on regular corrupted lv20+
                    misc_inner.insert(
                        "gem_imbued".to_string(),
                        serde_json::json!({ "option": "false" }),
                    );
                }
            }
            if !is_gem && !is_viscera && !non_corr && item.corrupted {
                // Awakened `pathofexile-trade.ts:344-346`: separate single vs twice corrupted listings
                misc_inner.insert(
                    "twice_corrupted".to_string(),
                    serde_json::json!({ "option": if item.twice_corrupted { "true" } else { "false" } }),
                );
            }
            if !is_gem && !is_viscera && !item.mirrored {
                misc_inner.insert(
                    "mirrored".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            }
            if !is_gem
                && !is_viscera
                && !is_unique
                && !item.fractured
                && !item.corrupted
                && !item.mirrored
            {
                misc_inner.insert(
                    "fractured_item".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            }
            if !is_gem
                && !is_viscera
                && !is_unique
                && !item.split
                && !item.corrupted
                && !item.mirrored
                && !item.synthesised
                && !item.fractured
                && item.influences.is_empty()
            {
                misc_inner.insert(
                    "split".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            }
            if is_unique && !item.tooltip.is_foulborn {
                misc_inner.insert(
                    "foulborn_item".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            }
            if is_unique {
                misc_inner.insert(
                    "vestigial".to_string(),
                    serde_json::json!({ "option": "false" }),
                );
            }
            if let Some(q) = quality_min {
                misc_inner.insert("quality".to_string(), serde_json::json!({ "min": q }));
            }
            if let Some(lv) = ilvl_min {
                misc_inner.insert("ilvl".to_string(), serde_json::json!({ "min": lv }));
            }
            if !misc_inner.is_empty() {
                root_filters.insert(
                    "misc_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(misc_inner) }),
                );
            }
            if let Some(lk) = lk_req {
                root_filters.insert(
                    "socket_filters".to_string(),
                    serde_json::json!({
                        "filters": {
                            "links": { "min": lk }
                        }
                    }),
                );
            }
            if es_min.is_some()
                || ar_min.is_some()
                || ev_min.is_some()
                || ward_min.is_some()
                || block_min.is_some()
            {
                let mut af = serde_json::Map::new();
                if let Some(es) = es_min {
                    af.insert("es".to_string(), serde_json::json!({ "min": es }));
                }
                if let Some(ar) = ar_min {
                    af.insert("ar".to_string(), serde_json::json!({ "min": ar }));
                }
                if let Some(ev) = ev_min {
                    af.insert("ev".to_string(), serde_json::json!({ "min": ev }));
                }
                if let Some(ward) = ward_min {
                    af.insert("ward".to_string(), serde_json::json!({ "min": ward }));
                }
                if let Some(blk) = block_min {
                    af.insert("block".to_string(), serde_json::json!({ "min": blk }));
                }
                root_filters.insert(
                    "armour_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(af) }),
                );
            }
            if dps_min.is_some()
                || pdps_min.is_some()
                || edps_min.is_some()
                || aps_min.is_some()
                || crit_min.is_some()
            {
                let mut wf = serde_json::Map::new();
                if let Some(v) = dps_min {
                    wf.insert("dps".to_string(), serde_json::json!({ "min": v }));
                }
                if let Some(v) = pdps_min {
                    wf.insert("pdps".to_string(), serde_json::json!({ "min": v }));
                }
                if let Some(v) = edps_min {
                    wf.insert("edps".to_string(), serde_json::json!({ "min": v }));
                }
                if let Some(v) = aps_min {
                    wf.insert("aps".to_string(), serde_json::json!({ "min": v }));
                }
                if let Some(v) = crit_min {
                    wf.insert("crit".to_string(), serde_json::json!({ "min": v }));
                }
                root_filters.insert(
                    "weapon_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(wf) }),
                );
            }

            let mut type_filter_inner = serde_json::Map::new();
            if is_viscera || (!is_gem && !is_unique && !match_base_type) {
                if let Some(cat) = trade_category_for_item(item) {
                    type_filter_inner.insert(
                        "category".to_string(),
                        serde_json::json!({ "option": cat }),
                    );
                }
            }
            if is_adorned_magic_jewel {
                type_filter_inner.insert(
                    "rarity".to_string(),
                    serde_json::json!({ "option": "magic" }),
                );
            } else if !is_unique && !is_gem && !is_viscera {
                type_filter_inner.insert(
                    "rarity".to_string(),
                    serde_json::json!({ "option": "nonunique" }),
                );
            }
            if !type_filter_inner.is_empty() {
                root_filters.insert(
                    "type_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(type_filter_inner) }),
                );
            }

            // Awakened `collapseListings: 'api'` + `sale_type: 'priced'` — collapses multi-listing
            // price-fixer accounts and excludes unpriced showcase items!
            root_filters.insert(
                "trade_filters".to_string(),
                serde_json::json!({
                    "filters": {
                        "collapse": { "option": "true" },
                        "sale_type": { "option": "priced" }
                    }
                }),
            );

            let mut query_obj = serde_json::Map::new();
            query_obj.insert(
                "status".to_string(),
                serde_json::json!({ "option": "available" }),
            );
            if is_gem {
                let empty_gems = HashMap::new();
                query_obj.insert(
                    "type".to_string(),
                    resolve_gem_trade_type(item, gem_items_map.as_deref().unwrap_or(&empty_gems)),
                );
            } else if is_viscera {
                if match_base_type {
                    let raw_base = if !item.base_type.trim().is_empty() {
                        item.base_type.as_str()
                    } else if !item.type_line.trim().is_empty() {
                        item.type_line.as_str()
                    } else {
                        item.name.as_str()
                    };
                    let (trade_base, tier_prefix) = split_viscera_trade_type(raw_base);
                    if !trade_base.is_empty() {
                        query_obj.insert("type".to_string(), serde_json::json!(trade_base));
                    }
                    if let Some(prefix) = tier_prefix {
                        query_obj.insert("term".to_string(), serde_json::json!(prefix));
                    }
                }
            } else if is_unique {
                query_obj.insert("name".to_string(), serde_json::json!(item.name));
                if match_base_type && !item.base_type.is_empty() {
                    query_obj.insert("type".to_string(), serde_json::json!(item.base_type));
                }
            } else if match_base_type && !item.base_type.is_empty() {
                query_obj.insert("type".to_string(), serde_json::json!(item.base_type));
            }
            query_obj.insert("stats".to_string(), serde_json::Value::Array(stat_groups));
            query_obj.insert(
                "filters".to_string(),
                serde_json::Value::Object(root_filters),
            );

            serde_json::json!({
                "query": serde_json::Value::Object(query_obj),
                "sort": { "price": "asc" }
            })
        };

        let mut attempts: Vec<(usize, Option<u8>, bool)> =
            vec![(resolved_stats.len(), links_min, include_non_corrupted)];
        if allow_relaxation && is_unique {
            // Only relax progressively when the stricter query returned literally ZERO listings!
            // NEVER relax away Timeless Jewel seeds or defining Variant mods (`min_required_stats`)
            // — dropping them would misprice a specific Watcher's Eye / Light of Meaning / Timeless
            // Jewel / Forbidden Flame as a generic base floor!
            for n in (min_required_stats.max(1)..resolved_stats.len()).rev() {
                attempts.push((n, links_min, include_non_corrupted));
            }
            if include_non_corrupted && item.corrupted {
                attempts.push((resolved_stats.len(), links_min, false));
            }
            if links_min.is_some() && !resolved_stats.is_empty() {
                attempts.push((
                    resolved_stats.len().min(2).max(min_required_stats),
                    None,
                    include_non_corrupted,
                ));
            }
            if !resolved_stats.is_empty() && min_required_stats == 0 {
                attempts.push((0, links_min, include_non_corrupted));
            }
            attempts.truncate(4);
        }

        struct BestTradeMatch {
            qid: String,
            ids: Vec<String>,
            total: u32,
            stat_count: usize,
            links_req: Option<u8>,
            non_corr_used: bool,
        }
        let mut best: Option<BestTradeMatch> = None;
        for (stat_count, lk_req, non_corr) in attempts {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                bail!("Cancelled");
            }
            let payload = build_payload(stat_count, lk_req, non_corr);
            let (qid, ids, total) = self.run_trade_search(trade_league, &payload, cancel).await?;
            // Keep first query URL if everything returns 0, and NEVER overwrite a stricter `total >= 1` match!
            if best.is_none() || (!ids.is_empty() && best.as_ref().is_none_or(|b| b.ids.is_empty())) {
                best = Some(BestTradeMatch {
                    qid,
                    ids,
                    total,
                    stat_count,
                    links_req: lk_req,
                    non_corr_used: non_corr,
                });
            }
            // Stop relaxing the instant we find ANY live market listing (`total >= 1`)!
            if !allow_relaxation || total >= 1 || stat_count == 0 {
                break;
            }
        }

        let Some(BestTradeMatch {
            qid,
            ids,
            total,
            stat_count,
            links_req,
            non_corr_used,
        }) = best
        else {
            return Ok(TradeEstimateOutcome {
                trade_chaos: None,
                listing_count: 0,
                query_url: None,
                matched_mods: Vec::new(),
                source: if is_unique {
                    UniqueEstimateSource::PoeNinja
                } else {
                    UniqueEstimateSource::Manual
                },
                note: "No live Trade listings found".to_string(),
            });
        };

        let enc_league = urlencoding::encode(trade_league.trim());
        let query_url = Some(format!("{TRADE_BASE_URL}/trade/search/{enc_league}/{qid}"));
        let mut matched_mods = active_labels;
        matched_mods.extend(
            resolved_stats
                .iter()
                .take(stat_count)
                .map(|r| r.short_label.clone()),
        );

        if ids.is_empty() {
            let mut msg = "0 live Trade listings".to_string();
            if unmapped_count > 0 {
                msg.push_str(&format!(" ({unmapped_count} mod unmapped)"));
            }
            return Ok(TradeEstimateOutcome {
                trade_chaos: None,
                listing_count: 0,
                query_url,
                matched_mods,
                source: if is_unique {
                    UniqueEstimateSource::PoeNinja
                } else {
                    UniqueEstimateSource::Manual
                },
                note: msg,
            });
        }

        let chaos_prices = self
            .fetch_trade_listings_chaos(&qid, &ids, prices, cancel)
            .await?;
        let median_chaos = compute_robust_trade_median(chaos_prices);
        let source = if stat_count > 0
            || links_req.is_some()
            || ilvl_min.is_some()
            || gem_level_min.is_some()
            || es_min.is_some()
            || ar_min.is_some()
            || ev_min.is_some()
            || ward_min.is_some()
            || block_min.is_some()
            || dps_min.is_some()
            || pdps_min.is_some()
            || edps_min.is_some()
            || aps_min.is_some()
            || crit_min.is_some()
            || quality_min.is_some()
        {
            UniqueEstimateSource::TradeMatched
        } else {
            UniqueEstimateSource::TradeBase
        };
        let mut tags = Vec::new();
        if non_corr_used && item.corrupted {
            tags.push("Non-corr equiv".to_string());
        }
        if let Some(lk) = links_req {
            tags.push(format!("{lk}L"));
        }
        tags.push(format!("{total} listed"));
        if unmapped_count > 0 {
            tags.push(format!("{unmapped_count} unmapped"));
        }

        Ok(TradeEstimateOutcome {
            trade_chaos: median_chaos,
            listing_count: total,
            query_url,
            matched_mods,
            source,
            note: tags.join(" · "),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poe_api::{CharacterGearSnapshot, ItemTooltipData};

    #[allow(clippy::too_many_arguments)]
    fn sample_item(
        id: &str,
        slot: &str,
        frame_type: u8,
        name: &str,
        base: &str,
        links: u8,
        corrupted: bool,
        props: &[&str],
        enchants: &[&str],
        implicits: &[&str],
        explicits: &[&str],
        crafted: &[&str],
    ) -> CharacterItem {
        CharacterItem {
            id: id.into(),
            name: name.into(),
            type_line: base.into(),
            base_type: base.into(),
            frame_type,
            ilvl: 85,
            w: 2,
            h: 2,
            x: 0,
            y: 0,
            inventory_id: slot.into(),
            corrupted,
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
            links,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData {
                properties: props.iter().map(|s| s.to_string()).collect(),
                enchant_mods: enchants.iter().map(|s| s.to_string()).collect(),
                implicit_mods: implicits.iter().map(|s| s.to_string()).collect(),
                explicit_mods: explicits.iter().map(|s| s.to_string()).collect(),
                crafted_mods: crafted.iter().map(|s| s.to_string()).collect(),
                ..ItemTooltipData::default()
            },
            socketed_items: Vec::new(),
        }
    }

    #[test]
    fn max_roll_rule_snaps_taryns_shiver_and_marks_constants() {
        let mut rolls = UniqueRollIndex::default();
        rolls.by_name.insert(
            "taryn's shiver".to_string(),
            [
                "(40-140)% increased Cold Damage",
                "(10-20)% increased Cast Speed",
                "+(1-4) to Level of all Cold Spell Skill Gems",
                "(8-50)% chance to Freeze",
                "Enemies Frozen by you take 20% increased Damage",
                "Bitter Frost",
            ]
            .iter()
            .filter_map(|s| parse_unique_mod_range(s))
            .collect(),
        );

        let staff = sample_item(
            "taryn",
            "Weapon",
            3,
            "Taryn's Shiver",
            "Maelström Staff",
            6,
            true,
            &[],
            &[],
            &["+25% Chance to Block Attack Damage"],
            &[
                "140% increased Cold Damage",
                "16% increased Cast Speed",
                "+4 to Level of all Cold Spell Skill Gems",
                "33% chance to Freeze",
                "Enemies Frozen by you take 20% increased Damage",
                "Bitter Frost",
            ],
            &[],
        );

        let mods = build_checkable_mods_for_item(&staff, &rolls);
        let cold_dmg = mods
            .iter()
            .find(|m| m.raw_text == "140% increased Cold Damage")
            .expect("Cold dmg mod");
        assert!(cold_dmg.is_max_roll, "140% must be detected as MAX ROLL");
        assert!(cold_dmg.exact_roll, "MAX ROLL must default to exact_roll=true");
        assert_eq!(cold_dmg.active_min_filter(), Some(140.0));
        assert_eq!(cold_dmg.range_min, Some(130.0)); // Awakened percentRollDelta(140, 100, -10%) = 130
        assert!(cold_dmg.selected, "MAX ROLL Cold Damage must be auto-checked");

        let cold_gems = mods
            .iter()
            .find(|m| m.raw_text.contains("Cold Spell Skill Gems"))
            .expect("Cold gems mod");
        assert!(cold_gems.is_max_roll, "+4 Cold Gems must be detected as MAX ROLL");
        assert_eq!(cold_gems.active_min_filter(), Some(4.0));
        assert!(cold_gems.selected);

        let cast_spd = mods
            .iter()
            .find(|m| m.raw_text == "16% increased Cast Speed")
            .expect("Cast speed mod");
        assert!(!cast_spd.is_max_roll);
        assert!(!cast_spd.exact_roll);
        assert_eq!(cast_spd.active_min_filter(), Some(15.0)); // percentRollDelta(16, 10, -10%) = 15
        assert_eq!(cast_spd.exact_min, Some(16.0));
        assert!(cast_spd.has_exact_toggle());

        let frozen_const = mods
            .iter()
            .find(|m| m.raw_text.contains("Enemies Frozen by you"))
            .expect("Constant mod");
        assert!(frozen_const.is_constant_unique_mod);
        assert!(!frozen_const.selected, "Constant unique mod must stay unchecked");
    }

    #[test]
    fn forbidden_jewels_and_flasks_resolve_with_awakened_rules() {
        let stats = TradeStatsIndex::from_groups(vec![
            TradeStatGroup {
                id: "explicit".into(),
                entries: vec![
                    TradeStatEntry {
                        id: "explicit.stat_1190333629|57197".into(),
                        text: "Allocates Heart of Destruction if you have the matching modifier on Forbidden Flesh".into(),
                        kind: "explicit".into(),
                        option: None,
                    },
                    TradeStatEntry {
                        id: "explicit.stat_1256719186".into(),
                        text: "#% increased Duration".into(),
                        kind: "explicit".into(),
                        option: None,
                    },
                    TradeStatEntry {
                        id: "explicit.stat_2448920197".into(),
                        text: "#% increased effect".into(),
                        kind: "explicit".into(),
                        option: None,
                    },
                    TradeStatEntry {
                        id: "explicit.stat_3182498570".into(),
                        text: "#% increased Movement Speed during Effect".into(),
                        kind: "explicit".into(),
                        option: None,
                    },
                ],
            },
            TradeStatGroup {
                id: "enchant".into(),
                entries: vec![
                    TradeStatEntry {
                        id: "enchant.stat_2448920197".into(),
                        text: "#% increased effect".into(),
                        kind: "enchant".into(),
                        option: None,
                    },
                    TradeStatEntry {
                        id: "enchant.stat_3628353988".into(),
                        text: "Gains no Charges during Flask Effect".into(),
                        kind: "enchant".into(),
                        option: None,
                    },
                ],
            },
        ]);

        // 1. Forbidden Flame resolves via exact pipe-ID AND defaults include_non_corrupted = false
        let ff = sample_item(
            "ff1",
            "PassiveJewels",
            3,
            "Forbidden Flame",
            "Crimson Jewel",
            0,
            true,
            &[],
            &[],
            &[],
            &["Allocates [AscendancyElementalist11|Heart of Destruction] if you have the matching modifier on Forbidden Flesh"],
            &[],
        );
        let rolls = UniqueRollIndex::default();
        let ff_mods = build_checkable_mods_for_item(&ff, &rolls);
        assert_eq!(ff_mods.len(), 1);
        assert!(ff_mods[0].selected, "Forbidden notable must be auto-checked");
        let resolved_ff = stats.resolve(&ff_mods[0], false).expect("Must resolve Forbidden Flame pipe-ID");
        assert_eq!(resolved_ff.stat_id, "explicit.stat_1190333629|57197");
        assert!(!resolved_ff.negated);

        // 2. Mageblood Quicksilver Flask: skips base `utility_mods`, auto-checks Enkindling + 25% effect + MS,
        //    leaves `33% reduced Duration` unchecked, and resolves negated Duration when checked!
        let mut flask = sample_item(
            "fl1",
            "Flask",
            1,
            "Abecedarian's Quicksilver Flask of the Cheetah",
            "Quicksilver Flask",
            0,
            false,
            &["Quality: +26%"],
            &["70% increased effect", "Gains no Charges during Flask Effect"],
            &["40% increased Movement Speed"],
            &[
                "25% increased effect",
                "33% reduced Duration",
                "14% increased Movement Speed during Effect",
            ],
            &[],
        );
        flask.tooltip.utility_mods = vec!["40% increased Movement Speed".to_string()];

        let snap = CharacterGearSnapshot {
            character_name: "Test".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 97,
            fetched_at: Utc::now(),
            equipped: vec![flask],
            passive_jewels: vec![ff],
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };
        let list = build_initial_character_estimates(&snap, &PriceTable::default(), false, &rolls);
        let ff_est = list.iter().find(|e| e.item_id == "ff1").unwrap();
        assert!(!ff_est.include_non_corrupted, "Forbidden Flame is always corrupted");
        assert!(ff_est.ninja_chaos.is_none(), "Forbidden Flame must not use generic poe.ninja floor");

        let fl_est = list.iter().find(|e| e.item_id == "fl1").unwrap();
        assert!(fl_est.match_base_type, "Flask must match exact base type");
        assert!(
            !fl_est.mods.iter().any(|m| m.raw_text == "40% increased Movement Speed"),
            "Base utilityMod must not leak into checkable implicit mods"
        );
        assert!(
            fl_est.mods.iter().any(|m| m.kind == QueryModKind::Quality && m.selected),
            "Quality +26% must be auto-checked"
        );
        assert!(
            fl_est.mods.iter().any(|m| m.kind == QueryModKind::Enchant && m.raw_text == "70% increased effect" && m.selected && m.exact_roll),
            "Enkindling 70% increased effect must be auto-checked exact"
        );
        let red_dur = fl_est
            .mods
            .iter()
            .find(|m| m.raw_text == "33% reduced Duration")
            .expect("reduced Duration present");
        assert!(!red_dur.selected, "Downside reduced Duration must stay unchecked by default");
        let resolved_dur = stats.resolve(red_dur, false).expect("Must negate reduced Duration to increased Duration");
        assert_eq!(resolved_dur.stat_id, "explicit.stat_1256719186");
        assert!(resolved_dur.negated);
    }

    #[test]
    fn mod_guesser_auto_checks_valuable_mods_for_uniques_rares_and_clusters() {
        let rolls = UniqueRollIndex::default();
        let helm = sample_item(
            "helm",
            "Helm",
            2,
            "Grim Brow",
            "Lich's Circlet",
            4,
            false,
            &["Quality: +20%", "Energy Shield: 399"],
            &[],
            &["14% increased Cold Damage", "+12% to Cold Resistance"],
            &[
                "+56 to maximum Energy Shield",
                "94% increased Energy Shield",
                "+35% to Chaos Resistance",
            ],
            &["+1 to Level of Socketed AoE Gems"],
        );
        let helm_mods = build_checkable_mods_for_item(&helm, &rolls);
        assert!(helm_mods.iter().any(|m| m.kind == QueryModKind::DefenceEs && m.selected));
        assert!(helm_mods.iter().any(|m| m.raw_text.contains("Chaos Resistance") && m.selected));
        assert!(helm_mods.iter().all(|m| m.kind != QueryModKind::Crafted || !m.selected));
        assert!(
            !helm_mods.iter().any(|m| m.raw_text == "94% increased Energy Shield" && m.selected),
            "Local ES explicit should stay unchecked when total ES is checked"
        );

        let cluster8 = sample_item(
            "cl8",
            "PassiveJewels",
            2,
            "Kraken Scar",
            "Large Cluster Jewel",
            0,
            false,
            &[],
            &[
                "Adds 8 Passive Skills",
                "2 Added Passive Skills are Jewel Sockets",
                "Added Small Passive Skills grant: 12% increased Cold Damage",
            ],
            &[],
            &[
                "1 Added Passive Skill is [affliction_notable_blanketed_snow|Blanketed Snow]",
                "1 Added Passive Skill is [affliction_notable_doryani's_lesson|Doryani's Lesson]",
                "1 Added Passive Skill is [affliction_notable_prismatic_heart|Prismatic Heart]",
            ],
            &[],
        );
        let cl8_mods = build_checkable_mods_for_item(&cluster8, &rolls);
        let pass8 = cl8_mods.iter().find(|m| m.raw_text == "Adds 8 Passive Skills").unwrap();
        assert_eq!(pass8.active_max_filter(), Some(8.0));
        assert_eq!(pass8.active_min_filter(), None);
        assert_eq!(cl8_mods.iter().filter(|m| m.selected).count(), 5);

        let cluster12 = sample_item(
            "cl12",
            "PassiveJewels",
            2,
            "Gloom Vessel",
            "Large Cluster Jewel",
            0,
            false,
            &[],
            &["Adds 12 Passive Skills"],
            &[],
            &[],
            &[],
        );
        let cl12_mods = build_checkable_mods_for_item(&cluster12, &rolls);
        let pass12 = cl12_mods.iter().find(|m| m.raw_text == "Adds 12 Passive Skills").unwrap();
        assert_eq!(pass12.active_min_filter(), Some(12.0));
        assert_eq!(pass12.active_max_filter(), None);

        let mb = sample_item(
            "mb",
            "Belt",
            3,
            "Mageblood",
            "Heavy Belt",
            0,
            false,
            &[],
            &[],
            &[],
            &["Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"],
            &[],
        );
        let mut prices = PriceTable {
            divine_chaos: 200.0,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "mageblood".to_string(),
            vec![PriceEntry {
                name: "Mageblood".into(),
                category: "UniqueAccessory".into(),
                variant: "4 Flasks".into(),
                chaos: 44_000.0,
                change_7d_pct: Some(2.0),
                sparkline: Vec::new(),
            }],
        );
        let snap = CharacterGearSnapshot {
            character_name: "Test".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 97,
            fetched_at: Utc::now(),
            equipped: vec![helm, mb],
            passive_jewels: vec![cluster8],
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };
        let list = build_initial_character_estimates(&snap, &prices, false, &rolls);
        assert_eq!(list.len(), 3);
        let mb_est = list.iter().find(|e| e.name == "Mageblood").unwrap();
        assert!(mb_est.is_ninja_nobrainer);
        assert_eq!(mb_est.effective_chaos(), Some(44_000.0));
    }

    #[test]
    fn awakened_unique_jewels_auto_select_variants_timeless_seeds_and_skip_watchers_eye_fixed_stats() {
        let rolls = UniqueRollIndex::default();

        // 1. Non-Foulborn Watcher's Eye with MAX-rolled %ES, %Life, %Mana + 3 Aura mods:
        //    %ES / %Life / %Mana are in `fixedStats` -> MUST stay UNCHECKED even when max-rolled;
        //    ALL 3 aura mods MUST be auto-checked as Variant mods!
        let mut eye = sample_item(
            "eye1",
            "PassiveJewels",
            3,
            "Watcher's Eye",
            "Prismatic Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "6% increased maximum Energy Shield",
                "6% increased maximum Life",
                "6% increased maximum Mana",
                "+1.8% to Critical Strike Chance while affected by Hatred",
                "Damage Penetrates 15% Cold Resistance while affected by Hatred",
                "Gain 12% of Maximum Mana as Extra Maximum Energy Shield while affected by Clarity",
            ],
            &[],
        );
        eye.tooltip.mod_meta = vec![
            ItemModMeta {
                domain: "explicit".into(),
                text: "6% increased maximum Energy Shield".into(),
                trade_hash: Some("explicit.stat_2482852589".into()),
                roll_min: Some(4.0),
                roll_max: Some(6.0),
                tier: None,
            },
            ItemModMeta {
                domain: "explicit".into(),
                text: "6% increased maximum Life".into(),
                trade_hash: Some("explicit.stat_983749596".into()),
                roll_min: Some(4.0),
                roll_max: Some(6.0),
                tier: None,
            },
            ItemModMeta {
                domain: "explicit".into(),
                text: "6% increased maximum Mana".into(),
                trade_hash: Some("explicit.stat_2748665614".into()),
                roll_min: Some(4.0),
                roll_max: Some(6.0),
                tier: None,
            },
        ];
        let eye_mods = build_checkable_mods_for_item(&eye, &rolls);
        for fixed_txt in [
            "6% increased maximum Energy Shield",
            "6% increased maximum Life",
            "6% increased maximum Mana",
        ] {
            let m = eye_mods.iter().find(|m| m.raw_text == fixed_txt).unwrap();
            assert!(m.is_max_roll, "Fixed Watcher's Eye roll should still track MAX badge");
            assert!(
                !m.selected,
                "Non-Foulborn Watcher's Eye fixed stat '{fixed_txt}' must NOT be auto-checked"
            );
        }
        let eye_selected: Vec<&str> = eye_mods
            .iter()
            .filter(|m| m.selected)
            .map(|m| m.raw_text.as_str())
            .collect();
        assert_eq!(eye_selected.len(), 3, "All 3 Watcher's Eye aura mods must be auto-checked");
        assert!(eye_selected.iter().all(|s| s.contains("while affected by ")));

        // Foulborn Watcher's Eye: explicit mods ARE auto-checked (matching Awakened `isFoulborn`)
        let mut foulborn_eye = eye.clone();
        foulborn_eye.tooltip.is_foulborn = true;
        let fb_mods = build_checkable_mods_for_item(&foulborn_eye, &rolls);
        assert_eq!(
            fb_mods.iter().filter(|m| m.selected).count(),
            6,
            "Foulborn unique should auto-check all non-constant explicit mods"
        );

        // 2. Timeless Jewel (`Militant Faith` under Dominus + 2 Devotion mods) & `Lethal Pride`:
        //    Seed mod MUST be auto-checked with exact `min = max = seed` (`= 5112`),
        //    boilerplate (`Passives in radius are Conquered...`, `Historic`) MUST stay unchecked,
        //    and Militant Faith's 2 Devotion mods MUST be auto-checked!
        let faith = sample_item(
            "faith1",
            "PassiveJewels",
            3,
            "Militant Faith",
            "Timeless Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "Carved to glorify 5112 new faithful converted by High Templar Dominus",
                "Passives in radius are Conquered by the Templars",
                "4% increased Brand Damage per 10 Devotion",
                "1% reduced Mana Cost of Skills per 10 Devotion",
                "Historic",
            ],
            &[],
        );
        let faith_mods = build_checkable_mods_for_item(&faith, &rolls);
        let seed_m = faith_mods
            .iter()
            .find(|m| m.raw_text.contains("High Templar Dominus"))
            .unwrap();
        assert!(seed_m.selected, "Timeless Jewel seed must be auto-checked");
        assert!(seed_m.is_timeless_seed);
        assert!(seed_m.is_variant_mod);
        assert_eq!(seed_m.active_min_filter(), Some(5112.0));
        assert_eq!(seed_m.active_max_filter(), Some(5112.0));
        assert_eq!(seed_m.bound_preview(), "= 5112");
        assert!(
            !faith_mods
                .iter()
                .find(|m| m.raw_text == "Historic")
                .unwrap()
                .selected
        );
        assert!(
            !faith_mods
                .iter()
                .find(|m| m.raw_text.contains("Conquered by"))
                .unwrap()
                .selected
        );
        assert_eq!(
            faith_mods.iter().filter(|m| m.selected).count(),
            3,
            "Militant Faith should auto-check exact seed + both Devotion mods"
        );

        // 3. The Light of Meaning (single variant explicit mod with constant `min == max == 4`):
        //    MUST NOT be marked constant and MUST be auto-checked!
        let mut lom = sample_item(
            "lom1",
            "PassiveJewels",
            3,
            "The Light of Meaning",
            "Prismatic Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &["Passive Skills in Radius also grant +4% to Chaos Resistance"],
            &[],
        );
        lom.tooltip.mod_meta = vec![ItemModMeta {
            domain: "explicit".into(),
            text: "Passive Skills in Radius also grant +4% to Chaos Resistance".into(),
            trade_hash: Some("explicit.stat_1812306107".into()),
            roll_min: Some(4.0),
            roll_max: Some(4.0),
            tier: None,
        }];
        let lom_mods = build_checkable_mods_for_item(&lom, &rolls);
        assert_eq!(lom_mods.len(), 1);
        assert!(lom_mods[0].is_variant_mod);
        assert!(!lom_mods[0].is_constant_unique_mod);
        assert!(lom_mods[0].selected, "The Light of Meaning unique mod must be auto-checked");

        // 4. Impossible Escape, Thread of Hope, The Adorned, Bloodnotch, Megalomaniac, Voices, Split Personality
        let imp = sample_item(
            "imp1",
            "PassiveJewels",
            3,
            "Impossible Escape",
            "Viridian Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "Passives in Radius of Eldritch Battery can be Allocated",
                "without being connected to your tree",
                "Passage",
            ],
            &[],
        );
        let imp_mods = build_checkable_mods_for_item(&imp, &rolls);
        assert_eq!(imp_mods.len(), 1, "Continuation fragments must not create stray rows");
        assert!(imp_mods[0].selected, "Impossible Escape keystone mod must be auto-checked");

        let toh = sample_item(
            "toh1",
            "PassiveJewels",
            3,
            "Thread of Hope",
            "Crimson Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "Only affects Passives in Very Large Ring",
                "-10% to all Elemental Resistances",
            ],
            &[],
        );
        let toh_mods = build_checkable_mods_for_item(&toh, &rolls);
        assert_eq!(
            toh_mods.iter().filter(|m| m.selected).count(),
            2,
            "Thread of Hope should auto-check ring size + all-res roll"
        );

        let adorned = sample_item(
            "ad1",
            "PassiveJewels",
            3,
            "The Adorned",
            "Crimson Jewel",
            0,
            true,
            &[],
            &[],
            &[],
            &["138% increased Effect of Jewel Socket Passive Skills containing Corrupted Magic Jewels"],
            &[],
        );
        let adorned_mods = build_checkable_mods_for_item(&adorned, &rolls);
        assert!(
            adorned_mods[0].selected,
            "The Adorned single variable mod must be auto-checked (`countVisible <= 3`)"
        );

        let mega = sample_item(
            "mega1",
            "PassiveJewels",
            3,
            "Megalomaniac",
            "Medium Cluster Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "Adds 4 Passive Skills",
                "Added Small Passive Skills grant Nothing",
                "1 Added Passive Skill is Enduring Composure",
                "1 Added Passive Skill is Prismatic Heart",
                "1 Added Passive Skill is Overshock",
            ],
            &[],
        );
        let mega_mods = build_checkable_mods_for_item(&mega, &rolls);
        assert!(
            !mega_mods
                .iter()
                .find(|m| m.raw_text == "Adds 4 Passive Skills")
                .unwrap()
                .selected,
            "Megalomaniac fixed 'Adds 4 Passive Skills' must stay unchecked"
        );
        assert_eq!(
            mega_mods.iter().filter(|m| m.selected).count(),
            3,
            "All 3 Megalomaniac notables must be auto-checked"
        );

        let split = sample_item(
            "split1",
            "PassiveJewels",
            3,
            "Split Personality",
            "Crimson Jewel",
            0,
            false,
            &[],
            &[],
            &[],
            &[
                "This Jewel's Socket has 25% increased effect per Allocated Passive Skill between",
                "it and your Class' starting location",
                "+5 to Strength",
                "+5 to Intelligence",
            ],
            &[],
        );
        let split_mods = build_checkable_mods_for_item(&split, &rolls);
        let split_sel: Vec<&str> = split_mods
            .iter()
            .filter(|m| m.selected)
            .map(|m| m.raw_text.as_str())
            .collect();
        assert_eq!(split_sel, vec!["+5 to Strength", "+5 to Intelligence"]);

        // 5. Verify TradeStatsIndex resolves Timeless seed, multi-line Impossible Escape, and Thread of Hope
        let idx = TradeStatsIndex::from_groups(vec![TradeStatGroup {
            id: "explicit".into(),
            entries: vec![
                TradeStatEntry {
                    id: "explicit.pseudo_timeless_jewel_dominus".into(),
                    text: "Carved to glorify # new faithful converted by High Templar Dominus".into(),
                    kind: "explicit".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "explicit.stat_2422708892|56075".into(),
                    text: "Passive Skills in Radius of Eldritch Battery can be Allocated\nwithout being connected to your tree\nPassage".into(),
                    kind: "explicit".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "explicit.stat_3642528642|4".into(),
                    text: "Only affects Passives in Very Large Ring".into(),
                    kind: "explicit".into(),
                    option: None,
                },
            ],
        }]);
        assert_eq!(
            idx.resolve(seed_m, false).map(|r| r.stat_id),
            Some("explicit.pseudo_timeless_jewel_dominus".to_string())
        );
        assert_eq!(
            idx.resolve(&imp_mods[0], false).map(|r| r.stat_id),
            Some("explicit.stat_2422708892|56075".to_string())
        );
        assert_eq!(
            idx.resolve(&toh_mods[0], false).map(|r| r.stat_id),
            Some("explicit.stat_3642528642|4".to_string())
        );
    }

    #[test]
    fn awakened_q20_weapons_armour_pseudo_anointments_cluster_ilvl_and_influences() {
        let rolls = UniqueRollIndex::default();

        // 1. Rare 0%-Quality Physical Spine Bow -> Q20 pDPS (1.20x) auto-checked, local phys/AS demoted
        let bow = sample_item(
            "bow1",
            "Weapon",
            2,
            "Dread Nock",
            "Spine Bow",
            6,
            false,
            &[
                "Bow",
                "Physical Damage: 200-400 (augmented)",
                "Critical Strike Chance: 8.50% (augmented)",
                "Attacks per Second: 1.60 (augmented)",
            ],
            &[],
            &[],
            &[
                "165% increased Physical Damage",
                "Adds 25 to 50 Physical Damage",
                "15% increased Attack Speed",
                "Bow Attacks fire 2 additional Arrows",
            ],
            &[],
        );
        let bow_mods = build_checkable_mods_for_item(&bow, &rolls);
        let pdps = bow_mods
            .iter()
            .find(|m| m.kind == QueryModKind::WeaponPhysDps)
            .expect("Expected Q20 Physical DPS row");
        // avg 300 * 1.20 (Q20) * 1.60 APS = 576 pDPS
        assert_eq!(pdps.rolled_value, Some(576.0));
        assert!(pdps.selected, "Dominant pDPS on Bow must be auto-checked");
        assert!(
            !bow_mods
                .iter()
                .find(|m| m.raw_text == "165% increased Physical Damage")
                .unwrap()
                .selected,
            "Local % Phys must stay unchecked when Q20 pDPS is checked"
        );
        assert!(
            bow_mods
                .iter()
                .find(|m| m.raw_text.contains("additional Arrows"))
                .unwrap()
                .selected,
            "Additional Arrows must be auto-checked alongside pDPS"
        );

        // 2. Rare Elemental Claw -> eDPS dominant (>= 67%) auto-checked
        let claw = sample_item(
            "claw1",
            "Weapon",
            2,
            "Storm Fang",
            "Imperial Claw",
            3,
            false,
            &[
                "Claw",
                "Physical Damage: 40-80",
                "Elemental Damage: 120-240, 100-200",
                "Attacks per Second: 2.00",
            ],
            &[],
            &[],
            &["Adds 120 to 240 Lightning Damage", "25% increased Attack Speed"],
            &[],
        );
        let claw_mods = build_checkable_mods_for_item(&claw, &rolls);
        let edps = claw_mods
            .iter()
            .find(|m| m.kind == QueryModKind::WeaponEleDps)
            .expect("Expected eDPS row on Ele Claw");
        // (180 + 150) * 2.00 = 660 eDPS
        assert_eq!(edps.rolled_value, Some(660.0));
        assert!(edps.selected);

        // 3. Rare Ring -> APT Pseudo-stat aggregation (`+#% total Elemental Resistance`, `+# total maximum Life`
        //    including `0.5 * Str`, single-crafted Chaos Res suppressed!)
        let ring = sample_item(
            "ring1",
            "Ring",
            2,
            "Loath Band",
            "Two-Stone Ring",
            0,
            false,
            &[],
            &[],
            &["+14% to Fire and Cold Resistances"],
            &[
                "+38% to Fire Resistance",
                "+35% to Cold Resistance",
                "+78 to maximum Life",
                "+44 to Strength",
            ],
            &["+15% to Chaos Resistance"],
        );
        let ring_mods = build_checkable_mods_for_item(&ring, &rolls);
        let tot_res = ring_mods
            .iter()
            .find(|m| {
                m.kind == QueryModKind::Pseudo
                    && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")
            })
            .expect("Expected synthesized Total Elemental Resistance pseudo");
        // 14*2 + 38 + 35 = 101% Ele Res
        assert_eq!(tot_res.rolled_value, Some(101.0));
        assert!(tot_res.selected, "Total Elemental Resistance pseudo must be auto-checked");
        let tot_life = ring_mods
            .iter()
            .find(|m| {
                m.kind == QueryModKind::Pseudo
                    && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_life")
            })
            .expect("Expected synthesized Total Life pseudo");
        // 78 + 44 * 0.5 = 100 total life
        assert_eq!(tot_life.rolled_value, Some(100.0));
        assert!(tot_life.selected, "Total maximum Life pseudo must be auto-checked");
        let crafted_chaos_pseudo = ring_mods
            .iter()
            .find(|m| {
                m.kind == QueryModKind::Pseudo
                    && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_chaos_resistance")
            })
            .expect("Expected Chaos Res pseudo row");
        assert!(
            !crafted_chaos_pseudo.selected,
            "Single-source Crafted Chaos Resistance must stay unchecked (APT hide_crafted_chaos)"
        );

        // 4. Anointments: Golden Oil (`Whispers of Doom`) auto-checked; cheap Clear Oil (`Beef`) unchecked on clean Amulet
        let ammy_gold = sample_item(
            "am1",
            "Amulet",
            2,
            "Soul Locket",
            "Turquoise Amulet",
            0,
            false,
            &[],
            &["Allocates Whispers of Doom"],
            &[],
            &["+1 to Level of all Skill Gems"],
            &[],
        );
        let am_gold_mods = build_checkable_mods_for_item(&ammy_gold, &rolls);
        assert!(
            am_gold_mods
                .iter()
                .find(|m| m.raw_text == "Allocates Whispers of Doom")
                .unwrap()
                .selected,
            "Golden Oil anointment must be auto-checked"
        );

        let ammy_cheap = sample_item(
            "am2",
            "Amulet",
            2,
            "Cheap Locket",
            "Turquoise Amulet",
            0,
            false,
            &[],
            &["Allocates Beef"],
            &[],
            &["+1 to Level of all Skill Gems"],
            &[],
        );
        let am_cheap_mods = build_checkable_mods_for_item(&ammy_cheap, &rolls);
        assert!(
            !am_cheap_mods
                .iter()
                .find(|m| m.raw_text == "Allocates Beef")
                .unwrap()
                .selected,
            "Cheap Clear/Sepia Oil anointment must stay unchecked on uncorrupted Amulet"
        );

        // 5. Cluster Jewel ilvl 84+ crafting base + Double-Influenced Rare + Q20 Ward + Adorned Magic Jewel
        let cluster12 = sample_item(
            "cl12_base",
            "PassiveJewels",
            2,
            "Bramble Cut",
            "Large Cluster Jewel",
            0,
            false,
            &[],
            &[
                "Adds 12 Passive Skills",
                "Added Small Passive Skills grant: 10% increased Spell Damage",
            ],
            &[],
            &["Added Small Passive Skills have 35% increased effect"],
            &[],
        );
        let cl12_mods = build_checkable_mods_for_item(&cluster12, &rolls);
        let ilvl_m = cl12_mods
            .iter()
            .find(|m| m.kind == QueryModKind::ItemLevel)
            .expect("Cluster Jewel must have ilvl bracket row");
        assert_eq!(ilvl_m.rolled_value, Some(84.0));
        assert!(ilvl_m.selected, "ilvl 84+ 12-passive cluster must auto-check ilvl 84+");

        let mut chest = sample_item(
            "ch1",
            "BodyArmour",
            2,
            "Viper Shell",
            "Runic Crown",
            6,
            false,
            &["Ward: 220"],
            &[],
            &[],
            &["+12% chance to Suppress Spell Damage"],
            &[],
        );
        chest.influences = vec!["shaper".into(), "elder".into()];
        let chest_mods = build_checkable_mods_for_item(&chest, &rolls);
        // 220 * 1.20 (Q20) = 264 Ward -> auto-checked!
        let ward_m = chest_mods
            .iter()
            .find(|m| m.kind == QueryModKind::DefenceWard)
            .expect("Expected Q20 Ward row");
        assert_eq!(ward_m.rolled_value, Some(264.0));
        assert!(ward_m.selected);
        assert_eq!(
            chest_mods
                .iter()
                .filter(|m| m.kind == QueryModKind::Influence && m.selected)
                .count(),
            2,
            "Double-influenced Rare must auto-check both Conqueror/Shaper/Elder influences"
        );

        let adorned_magic = sample_item(
            "mj1",
            "PassiveJewels",
            1,
            "Vivid Crimson Jewel of Potency",
            "Crimson Jewel",
            0,
            true,
            &[],
            &[],
            &[],
            &["7% increased maximum Life", "+18% to Critical Strike Multiplier for Spell Damage"],
            &[],
        );
        let mj_mods = build_checkable_mods_for_item(&adorned_magic, &rolls);
        assert!(
            mj_mods.iter().all(|m| m.exact_roll),
            "Corrupted Magic Adorned Jewel must snap all numeric mods to exact roll (`percent = 0`)"
        );
    }

    #[test]
    fn equipped_gems_group_active_then_support_sorted_expensive_first_with_apt_filters() {
        let mut prices = PriceTable {
            divine_chaos: 200.0,
            ..PriceTable::default()
        };
        let add_gem = |p: &mut PriceTable, name: &str, variant: &str, chaos: f64| {
            p.by_name
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(PriceEntry {
                    name: name.into(),
                    category: "SkillGem".into(),
                    variant: variant.into(),
                    chaos,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                });
        };
        add_gem(&mut prices, "Cold Snap of Power", "21/20c", 1400.0);
        add_gem(&mut prices, "Vaal Molten Shell", "21/20c", 180.0);
        add_gem(&mut prices, "Frostblink", "20/20", 12.0);
        add_gem(&mut prices, "Awakened Spell Echo Support", "5/20", 7200.0);
        add_gem(&mut prices, "Enlighten Support", "4c", 4800.0);
        add_gem(&mut prices, "Empower Support", "3", 260.0);

        let mk_gem = |id: &str, name: &str, is_sup: bool, lvl: u8, qual: u8, corr: bool| {
            let mut g = sample_item(id, "", 4, name, name, 0, corr, &[], &[], &[], &[], &[]);
            g.is_support = is_sup;
            g.gem_level = Some(lvl);
            g.gem_quality = Some(qual);
            g
        };

        let mut chest = sample_item("c1", "BodyArmour", 2, "Chest", "Regalia", 6, false, &[], &[], &[], &[], &[]);
        chest.socketed_items = vec![
            mk_gem("g_fb", "Frostblink", false, 20, 20, false),
            mk_gem("g_emp", "Empower Support", true, 3, 0, false),
            mk_gem("g_csop", "Cold Snap of Power", false, 21, 20, true),
            mk_gem("g_ase", "Awakened Spell Echo Support", true, 5, 20, false),
            mk_gem("g_vms", "Vaal Molten Shell", false, 21, 20, true),
            mk_gem("g_enl", "Enlighten Support", true, 4, 0, true),
        ];
        // Socketed Abyss Jewel inside a Stygian Vise MUST NOT appear in Gems!
        let mut belt = sample_item("b1", "Belt", 2, "Belt", "Stygian Vise", 0, false, &[], &[], &[], &[], &[]);
        let mut abyss = sample_item("ab1", "", 2, "Hypnotic Eye", "Hypnotic Eye Jewel", 0, false, &[], &[], &[], &[], &[]);
        abyss.is_abyss_jewel = true;
        belt.socketed_items.push(abyss);
        // Inactive weapon swap gem MUST NOT appear when weapon_set_two == false!
        let mut w2 = sample_item("w2", "Weapon2", 2, "Swap", "Wand", 0, false, &[], &[], &[], &[], &[]);
        w2.socketed_items.push(mk_gem("g_swap", "Enlighten Support", true, 4, 0, true));

        let snap = CharacterGearSnapshot {
            character_name: "Exile".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 98,
            fetched_at: Utc::now(),
            equipped: vec![chest, belt, w2],
            passive_jewels: Vec::new(),
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };

        let gems = build_initial_character_gem_estimates(&snap, &prices, false);
        assert_eq!(gems.len(), 6, "Only active weapon-set Skill Gems must be included");
        let order: Vec<&str> = gems.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(
            order,
            vec![
                // Active gems: expensive -> cheapest
                "Cold Snap of Power",
                "Vaal Molten Shell",
                "Frostblink",
                // Support gems: expensive -> cheapest
                "Awakened Spell Echo Support",
                "Enlighten Support",
                "Empower Support",
            ]
        );
        assert!(gems[0].is_gem && !gems[0].is_support_gem);
        assert_eq!(gems[0].effective_chaos(), Some(1400.0));
        assert!(!gems[0].include_non_corrupted, "Corrupted 21/20c gem must keep corrupted filter");
        assert!(gems[0].mods.iter().any(|m| m.kind == QueryModKind::GemLevel && m.selected));
        assert!(gems[0].mods.iter().any(|m| m.kind == QueryModKind::Quality && m.selected));
        assert!(gems[3].is_support_gem && gems[3].effective_chaos() == Some(7200.0));
    }

    #[test]
    fn trade_gem_items_parser_resolves_transfigured_vaal_and_standard_gems() {
        let payload = serde_json::json!({
            "result": [
                {
                    "id": "gem",
                    "label": "Gems",
                    "entries": [
                        { "type": "Absolution" },
                        { "type": "Vaal Impurity of Ice" },
                        {
                            "type": "Frostblink",
                            "text": "Frostblink of Wintry Blast",
                            "disc": "alt_x"
                        },
                        {
                            "type": "Vaal Cold Snap",
                            "text": "Vaal Cold Snap (Cold Snap of Power)",
                            "disc": "alt_x"
                        }
                    ]
                }
            ]
        });
        let map = parse_gem_items_from_trade_json(&payload);
        assert_eq!(map.len(), 4);

        let fb = sample_item(
            "g1",
            "",
            4,
            "Frostblink of Wintry Blast",
            "Frostblink of Wintry Blast",
            0,
            false,
            &[],
            &[],
            &[],
            &[],
            &[],
        );
        assert_eq!(
            resolve_gem_trade_type(&fb, &map),
            serde_json::json!({ "option": "Frostblink", "discriminator": "alt_x" })
        );

        let mut vcsop = sample_item(
            "g2",
            "",
            4,
            "Vaal Cold Snap",
            "Vaal Cold Snap",
            0,
            true,
            &[],
            &[],
            &[],
            &[],
            &[],
        );
        vcsop.tooltip.display_title_override = "Cold Snap of Power".into();
        vcsop.tooltip.hybrid_title = "Vaal Cold Snap".into();
        assert_eq!(
            gem_canonical_name(&vcsop),
            "Vaal Cold Snap (Cold Snap of Power)"
        );
        assert_eq!(
            resolve_gem_trade_type(&vcsop, &map),
            serde_json::json!({ "option": "Vaal Cold Snap", "discriminator": "alt_x" })
        );

        let mut vioi = sample_item(
            "g3",
            "",
            4,
            "Vaal Impurity of Ice",
            "Vaal Impurity of Ice",
            0,
            true,
            &[],
            &[],
            &[],
            &[],
            &[],
        );
        vioi.tooltip.display_title_override = "Impurity of Ice".into();
        vioi.tooltip.hybrid_title = "Vaal Impurity of Ice".into();
        assert_eq!(gem_canonical_name(&vioi), "Vaal Impurity of Ice");
        assert_eq!(
            resolve_gem_trade_type(&vioi, &map),
            serde_json::json!("Vaal Impurity of Ice")
        );

        let abs = sample_item(
            "g4",
            "",
            4,
            "Absolution",
            "Absolution",
            0,
            false,
            &[],
            &[],
            &[],
            &[],
            &[],
        );
        assert_eq!(
            resolve_gem_trade_type(&abs, &map),
            serde_json::json!("Absolution")
        );
    }

    #[test]
    fn robust_trade_median_skips_price_fixer_outlier() {
        assert_eq!(
            compute_robust_trade_median(vec![1.0, 200.0, 220.0, 240.0, 250.0, 260.0]),
            Some(240.0)
        );
        assert_eq!(compute_robust_trade_median(vec![800.0]), Some(800.0));
        assert_eq!(compute_robust_trade_median(vec![]), None);
    }

    #[test]
    fn vaal_transfigured_character_gem_never_misprices_as_base_vaal_gem() {
        let mut vcs = sample_item(
            "g-vt",
            "BodyArmour",
            4,
            "",
            "Vaal Cold Snap",
            0,
            true,
            &[],
            &[],
            &[],
            &[],
            &[],
        );
        vcs.gem_level = Some(20);
        vcs.gem_quality = Some(20);
        vcs.tooltip.display_title_override = "Cold Snap of Power".into();
        vcs.tooltip.hybrid_title = "Vaal Cold Snap".into();

        let mut prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "vaal cold snap".into(),
            vec![PriceEntry {
                name: "Vaal Cold Snap".into(),
                category: "SkillGem".into(),
                variant: "20/20c".into(),
                chaos: 3.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
        prices.by_name.insert(
            "cold snap of power".into(),
            vec![PriceEntry {
                name: "Cold Snap of Power".into(),
                category: "SkillGem".into(),
                variant: "20/20c".into(),
                chaos: 165.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
        prices.by_name.insert(
            "mirror shard".into(),
            vec![PriceEntry {
                name: "Mirror Shard".into(),
                category: "Currency".into(),
                variant: String::new(),
                chaos: 9500.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );

        let (chaos, _var, is_exact) = lookup_character_gem_in_ninja(&vcs, &prices);
        assert_eq!(chaos, Some(165.0));
        assert!(
            !is_exact,
            "Fallback from missing Vaal Transfigured row must remain eligible for live Trade check"
        );
        assert_eq!(
            trade_currency_to_chaos(2.0, "mirror-shard", &prices),
            Some(19000.0)
        );
    }

    #[test]
    fn viscera_estimates_price_via_ninja_split_trade_types_and_build_implicit_mods() {
        assert_eq!(
            split_viscera_trade_type("Greater Shaper's Head"),
            ("Shaper's Head", Some("Greater"))
        );
        assert_eq!(
            split_viscera_trade_type("Lesser Champion's Banner"),
            ("Champion's Banner", Some("Lesser"))
        );
        assert_eq!(
            split_viscera_trade_type("Defaced Bust"),
            ("Defaced Bust", None)
        );

        let mut head = sample_item(
            "v_head",
            "VisceraHead",
            15,
            "Greater Shaper's Head",
            "Greater Shaper's Head",
            0,
            false,
            &[],
            &[],
            &["Utility Flasks gain 2 Charges every 3 seconds"],
            &[],
            &[],
        );
        head.ilvl = 85;
        head.tooltip.properties = vec!["Head".into()];
        head.tooltip.mod_meta = vec![ItemModMeta {
            domain: "implicit".into(),
            text: "Utility Flasks gain 2 Charges every 3 seconds".into(),
            trade_hash: Some("implicit.stat_999111".into()),
            roll_min: Some(1.0),
            roll_max: Some(2.0),
            tier: None,
        }];

        let mut body = sample_item(
            "v_body",
            "VisceraBody",
            15,
            "Lesser Champion's Banner",
            "Lesser Champion's Banner",
            0,
            false,
            &[],
            &[],
            &["Enemies near your Banner take 5% increased Cold Damage"],
            &[],
            &[],
        );
        body.ilvl = 74;
        body.tooltip.properties = vec!["Torso".into()];

        assert_eq!(trade_category_for_item(&head), Some("viscera.head"));
        assert_eq!(trade_category_for_item(&body), Some("viscera.body"));

        let mut prices = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        prices.by_name.insert(
            "greater shaper's head".into(),
            vec![PriceEntry {
                name: "Greater Shaper's Head".into(),
                category: "Viscera".into(),
                variant: "Utility Flasks gain # Charges every # seconds".into(),
                chaos: 950.0,
                change_7d_pct: Some(5.0),
                sparkline: Vec::new(),
            }],
        );
        prices.by_name.insert(
            "lesser champion's banner".into(),
            vec![PriceEntry {
                name: "Lesser Champion's Banner".into(),
                category: "Viscera".into(),
                variant: "Enemies near your Banner take #% increased Cold Damage".into(),
                chaos: 40.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );

        let snap = CharacterGearSnapshot {
            character_name: "Exile".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 98,
            fetched_at: Utc::now(),
            equipped: Vec::new(),
            passive_jewels: Vec::new(),
            viscera: vec![body, head],
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };

        let ests = build_initial_character_viscera_estimates(&snap, &prices);
        assert_eq!(ests.len(), 2);
        // Sorted Head -> Body
        assert_eq!(ests[0].item_id, "v_head");
        assert_eq!(ests[0].slot_label, "Head");
        assert!(ests[0].is_viscera);
        assert!(ests[0].match_base_type);
        assert!(!ests[0].include_non_corrupted);
        assert_eq!(ests[0].ninja_chaos, Some(950.0));
        assert!(ests[0].mods.iter().any(|m| m.kind == QueryModKind::Implicit && m.selected && m.is_max_roll));
        assert!(ests[0].mods.iter().any(|m| m.kind == QueryModKind::ItemLevel && !m.selected));

        assert_eq!(ests[1].item_id, "v_body");
        assert_eq!(ests[1].slot_label, "Body");
        assert_eq!(ests[1].ninja_chaos, Some(40.0));
    }
}
