use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalHistoryPoint {
    pub timestamp: DateTime<Utc>,
    pub chaos_value: f64,
    pub listing_count: u32,
}

pub const GOAL_TOOLTIP_REV: u32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedGoal {
    pub id: i64,
    pub league: String,
    pub name: String,
    pub variant: String,
    pub raw_category: String,
    pub target_qty: u32,
    pub is_active_goal: bool,
    pub notify_on_reach: bool,
    pub notified_reached: bool,
    pub added_at: DateTime<Utc>,

    // Enriched item tooltip + historic price data from poe.ninja + PoEDB
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub properties: Vec<String>,
    #[serde(default)]
    pub enchant_mods: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    #[serde(default)]
    pub mutated_mods: Vec<String>,
    #[serde(default)]
    pub sec_descr: String,
    #[serde(default)]
    pub corrupted: bool,
    pub flavour_text: String,
    pub description: String,
    #[serde(default)]
    pub tooltip_rev: u32,
    pub listing_count: u32,
    pub last_unit_chaos: f64,
    pub history: Vec<GoalHistoryPoint>,
}

impl TrackedGoal {
    /// Returns the canonical Path of Exile item frame class (`0`=Normal, `1`=Magic, `2`=Rare,
    /// `3`=Unique, `4`=Gem, `5`=Currency, `6`=Divination Card) reconciled against `raw_category`
    /// so Foil/Relic/Foulborn uniques reported by `poe.ninja` as `itemClass: 9/10` (e.g. Death's Door)
    /// always render with authentic Unique frame art and bronze-orange text.
    pub fn effective_item_class(&self) -> u8 {
        canonical_item_class(&self.raw_category, Some(self.item_class))
    }
}

/// Returns `true` when a persisted goal should be re-hydrated from `poe.ninja` + `poedb.tw`
/// (older schema revision, missing icon/history/mods, or Foulborn unique lacking mutated mods).
pub fn goal_needs_refresh(g: &TrackedGoal) -> bool {
    let is_foulborn = g.name.to_ascii_lowercase().starts_with("foulborn ");
    let is_currency_or_card = matches!(g.effective_item_class(), 5 | 6);
    g.tooltip_rev < GOAL_TOOLTIP_REV
        || g.history.is_empty()
        || g.icon.is_empty()
        || (!is_currency_or_card && g.properties.is_empty())
        || g.last_unit_chaos <= 0.0
        || (is_foulborn && g.mutated_mods.is_empty())
        || (g.enchant_mods.is_empty()
            && g.implicit_mods.is_empty()
            && g.explicit_mods.is_empty()
            && g.mutated_mods.is_empty()
            && g.sec_descr.is_empty()
            && g.description.is_empty())
}

#[derive(Debug, Clone, Default)]
pub struct GoalDetailsPayload {
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub properties: Vec<String>,
    pub enchant_mods: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub mutated_mods: Vec<String>,
    pub sec_descr: String,
    pub corrupted: bool,
    pub flavour_text: String,
    pub description: String,
    pub tooltip_rev: u32,
    pub listing_count: u32,
    pub last_unit_chaos: f64,
    pub history: Vec<GoalHistoryPoint>,
}

pub fn is_exchange_category(raw_cat: &str) -> bool {
    matches!(
        raw_cat,
        "Currency"
            | "Fragment"
            | "DivinationCard"
            | "Essence"
            | "Fossil"
            | "Resonator"
            | "Scarab"
            | "Oil"
            | "DeliriumOrb"
            | "Tattoo"
            | "Omen"
            | "Artifact"
            | "KalguuranRune"
            | "Runegraft"
            | "AllflameEmber"
            | "EnshroudingCrystal"
            | "DjinnCoin"
            | "Ducat"
            | "Astrolabe"
            | "Thread"
    )
}

/// Namespaces PoE 2 tracked goals inside `tracked_goals` so PoE 2 `"Standard"` never collides
/// with PoE 1 `"Standard"` while reusing all atomic SQLite goal queries and cleanup logic.
pub fn poe2_goal_db_league_key(league: &str) -> String {
    format!("poe2:{}", league.trim())
}

pub fn canonical_item_class(raw_cat: &str, reported_class: Option<u8>) -> u8 {
    let cat = raw_cat.trim();
    if cat.starts_with("Unique") || matches!(cat, "ForbiddenJewel" | "ShrineBelt") {
        return 3;
    }
    if matches!(
        cat,
        "SkillGem"
            | "ImbuedGem"
            | "Uncut Gem"
            | "UncutGems"
            | "Lineage Support"
            | "LineageSupportGems"
    ) {
        return 4;
    }
    if cat == "DivinationCard" {
        return 6;
    }
    if cat == "Viscera" {
        return 15;
    }
    if matches!(
        cat,
        "ValdoMap" | "ClusterJewel" | "IncursionTemple" | "Beast"
    ) {
        return 2;
    }
    if matches!(
        cat,
        "Map" | "BlightedMap" | "BlightRavagedMap" | "Invitation" | "BaseType" | "Flask" | "Corpse"
    ) {
        return reported_class.filter(|c| (1..=3).contains(c)).unwrap_or(0);
    }
    if is_exchange_category(cat)
        || matches!(
            cat,
            "Thread"
                | "Astrolabe"
                | "ScryingOrb"
                | "Wombgift"
                | "Rune"
                | "Runes"
                | "Soul Core"
                | "SoulCores"
                | "Essence"
                | "Essences"
                | "Delirium"
                | "Breach"
                | "Expedition"
                | "Ritual"
                | "Abyss"
                | "Idol"
                | "Idols"
                | "Verisium"
                | "Forgemark"
                | "Forgemarks"
                | "Vaal"
        )
    {
        return 5;
    }
    match reported_class {
        Some(15) => 15,
        Some(c @ 0..=6) => c,
        Some(9 | 10) => 3,
        _ => 5,
    }
}
