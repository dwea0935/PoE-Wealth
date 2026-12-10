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

mod character_estimator;
mod client;
mod mod_builder;
mod models;
mod stats_index;
mod unique_rules;

#[cfg(test)]
mod tests;

pub(crate) const TRADE_BASE_URL: &str = "https://www.pathofexile.com";
pub(crate) const STATS_CACHE_TTL_HOURS: i64 = 24;
pub(crate) const UNIQUE_ROLLS_CACHE_TTL_HOURS: i64 = 24;
pub(crate) const FLASK_INCR_EFFECT_STAT_ID: &str = "explicit.stat_2448920197";

pub use poe_core::item_helpers::{
    extract_mod_numbers, extract_voices_passive_count, friendly_slot_label,
    is_voices_empty_passives_mod, split_viscera_trade_type,
};

pub use character_estimator::{
    apply_gear_costs, build_initial_character_estimates, build_initial_character_gem_estimates,
    build_initial_character_viscera_estimates, compute_robust_trade_median, gem_canonical_name,
    lookup_character_gem_in_ninja, lookup_character_unique_in_ninja,
    lookup_character_viscera_in_ninja, sort_gem_estimates, trade_currency_to_chaos,
};
pub use client::TradePriceClient;
pub use mod_builder::{
    apply_unique_roll_bounds, build_checkable_mods_for_gem, build_checkable_mods_for_item,
    build_checkable_mods_for_viscera,
};
pub use models::{
    CharacterItemEstimate, CheckableQueryMod, QueryModKind, TradeEstimateOutcome,
    UniqueEstimateSource,
};
pub use stats_index::{
    normalize_trade_template, parse_unique_mod_range, TradeStatsIndex, UniqueModRange,
    UniqueRollIndex,
};
pub use unique_rules::{is_viscera_item, trade_category_for_item};
