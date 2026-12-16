use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Persisted user query selections for a single gear item (saved across restarts in SQLite).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearModPref {
    pub id: String,
    pub selected: bool,
    pub exact_roll: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GearQueryPrefs {
    pub include_non_corrupted: bool,
    pub match_base_type: bool,
    pub mods: Vec<GearModPref>,
}

/// Canonical 5 in-game sub-tabs inside the Path of Exile 2 `Augment` stash tab.
pub const POE2_AUGMENT_SUB_TABS: &[&str] = &[
    "Runes",
    "Kalguuran Runes",
    "Soul Cores",
    "Idols",
    "Ancient Augments",
];

/// Returns `true` for the PoE 2 `Augment` stash tab kind (including legacy `"Socketables"` rows).
pub fn is_poe2_augment_tab_kind(tab_kind: &str) -> bool {
    let k = tab_kind.trim();
    k.eq_ignore_ascii_case("Augment") || k.eq_ignore_ascii_case("Socketables")
}

/// Canonicalizes legacy `"Socketables"` tab kind names to `"Augment"`.
pub fn canonicalize_poe2_tab_kind(tab_kind: &str) -> &str {
    let k = tab_kind.trim();
    if k.eq_ignore_ascii_case("Socketables") || k.eq_ignore_ascii_case("Augment") {
        "Augment"
    } else {
        k
    }
}

/// Returns the canonical PoE 2 `Augment` sub-tab name if `sub_tab` matches one of the 5 sub-tabs,
/// or `""` otherwise.
pub fn canonicalize_poe2_augment_sub_tab(sub_tab: &str) -> &'static str {
    let clean = sub_tab.trim();
    POE2_AUGMENT_SUB_TABS
        .iter()
        .copied()
        .find(|s| s.eq_ignore_ascii_case(clean))
        .unwrap_or("")
}

/// Infers which of the 5 PoE 2 `Augment` sub-tabs an item belongs to from its name and category.
pub fn infer_poe2_augment_sub_tab(item_name: &str, category: &str) -> &'static str {
    let lc = item_name.trim().to_ascii_lowercase();
    let cat = category.trim();
    // Ancient Augments ("Limited to: 1 Ancient Augment" across Gazes, Theses, Emergents, Carved, Raven-Touched)
    if lc.ends_with("'s gaze")
        || lc.ends_with("'s thesis")
        || lc.starts_with("emergent ")
        || lc.starts_with("carved ")
        || lc == "raven-touched shard"
    {
        return "Ancient Augments";
    }
    if cat.eq_ignore_ascii_case("Soul Core") || lc.contains("soul core") {
        return "Soul Cores";
    }
    if cat.eq_ignore_ascii_case("Idol")
        || lc.starts_with("idol of ")
        || lc.ends_with(" idol")
    {
        return "Idols";
    }
    if lc.starts_with("ancient rune")
        || lc.starts_with("warding rune")
        || lc.starts_with("rune of ")
        || lc == "masterwork rune"
        || lc.contains("of aldur")
        || lc.starts_with("aldur's ")
        || lc.starts_with("astrid's ")
        || lc.starts_with("cadigan's ")
        || lc.starts_with("katla's ")
        || lc.starts_with("kolr's ")
        || lc.starts_with("medved's ")
        || lc.starts_with("serle's ")
        || lc.starts_with("thrud's ")
        || lc.starts_with("uhtred's ")
        || lc.starts_with("vorana's ")
    {
        return "Kalguuran Runes";
    }
    "Runes"
}

/// User-created virtual PoE 2 stash tab populated via opt-in screenshot import or manual entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2VirtualTab {
    pub id: String,
    pub league: String,
    pub name: String,
    pub tab_kind: String,
    pub sort_order: i64,
    pub included: bool,
    pub last_scanned_at: Option<DateTime<Utc>>,
}

/// Item row persisted inside a user-created PoE 2 virtual stash tab.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2VirtualItem {
    pub id: i64,
    pub tab_id: String,
    pub league: String,
    /// Optional sub-tab identifier (used for the 5 `Augment` sub-tabs; empty for single-page tabs).
    #[serde(default)]
    pub sub_tab: String,
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub icon: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2SnapshotItemEntry {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub unit_exalted: f64,
    pub icon: String,
}

#[derive(Debug, Clone)]
pub struct Poe2SnapshotItemFlow {
    pub name: String,
    pub category: String,
    pub icon: String,
    pub qty_delta: i64,
    pub unit_exalted: f64,
    pub value_delta_exalted: f64,
}

#[derive(Debug, Clone)]
pub struct Poe2Snapshot {
    pub id: i64,
    pub league: String,
    pub timestamp: DateTime<Utc>,
    pub total_exalted: f64,
    pub divine_exalted: f64,
    pub delta_exalted: f64,
    pub item_count: usize,
    pub trigger_kind: String,
    pub items: Vec<Poe2SnapshotItemEntry>,
    pub flows: Vec<Poe2SnapshotItemFlow>,
}

/// Persistent SQLite record tracking historic safe baseline prices and user confirmation/rejection
/// decisions for the Suspicious Price Spike Quarantine Gate.
#[derive(Debug, Clone)]
pub struct PriceSpikeGuardRow {
    pub item_key: String,
    pub item_name: String,
    pub category: String,
    pub safe_unit_chaos: f64,
    /// `"none"`, `"pending"`, `"confirmed"`, or `"rejected"`
    pub decision: String,
    pub decided_chaos: f64,
    pub updated_at: DateTime<Utc>,
}

/// Persistent cost-basis, query-preference, and Trade-estimate record for an equipped character item or gem.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearCostRecord {
    pub item_id: String,
    /// `"gear"` or `"gem"`
    #[serde(default = "default_item_kind")]
    pub item_kind: String,
    pub slot_id: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub icon: String,
    pub paid_amount: Option<f64>,
    /// `None` = pending user prompt, `"baseline"` = seeded on initial sync, `"divine"` / `"chaos"` = recorded purchase,
    /// `"self_found"` = self-found/crafted, `"dismissed"` = skipped.
    pub paid_currency: Option<String>,
    pub paid_chaos: Option<f64>,
    pub replaced_name: Option<String>,
    pub trade_chaos: Option<f64>,
    pub trade_listing_count: u32,
    pub trade_query_url: Option<String>,
    pub trade_note: Option<String>,
    pub ninja_chaos: Option<f64>,
    pub query_prefs: Option<GearQueryPrefs>,
}

fn default_item_kind() -> String {
    "gear".to_string()
}

/// Newly equipped item or gem ID detected on `Sync Char` awaiting a cost-basis answer from the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingGearUpgrade {
    pub item_id: String,
    /// `"gear"` or `"gem"`
    #[serde(default = "default_item_kind")]
    pub item_kind: String,
    pub slot_id: String,
    pub slot_label: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub icon: String,
    pub replaced_name: Option<String>,
}

/// Append-only build upgrade event (equipment or socketed skill gem) detected on `Sync Char`,
/// queued (`snapshot_id = None`) until bound to the next global `economy_snapshots` record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterGearEvent {
    pub id: i64,
    pub league: String,
    pub character_name: String,
    pub timestamp: DateTime<Utc>,
    /// `"upgraded"` | `"equipped"` | `"unequipped"`
    pub event_kind: String,
    /// `"gear"` | `"gem"` | `"viscera"`
    pub item_kind: String,
    pub slot_id: String,
    pub slot_label: String,
    pub new_item_id: String,
    pub new_name: String,
    pub new_base_type: String,
    pub new_frame_type: u8,
    pub new_icon: String,
    pub old_item_id: String,
    pub old_name: String,
    pub old_est_chaos: f64,
    pub new_est_chaos: f64,
    pub paid_chaos: Option<f64>,
    pub paid_currency: Option<String>,
    pub divine_chaos: f64,
    pub snapshot_id: Option<i64>,
}

/// Breakdown of equipped character build value across primary gear, active socketed gems, and Viscera.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct BuildApproxBreakdown {
    pub gear_chaos: f64,
    pub gear_priced: usize,
    pub gear_total: usize,
    pub gems_chaos: f64,
    pub gems_priced: usize,
    pub gems_total: usize,
    #[serde(default)]
    pub viscera_chaos: f64,
    #[serde(default)]
    pub viscera_priced: usize,
    #[serde(default)]
    pub viscera_total: usize,
}

impl BuildApproxBreakdown {
    pub fn total_chaos(self) -> f64 {
        self.gear_chaos + self.gems_chaos + self.viscera_chaos
    }

    pub fn total_priced(self) -> usize {
        self.gear_priced + self.gems_priced + self.viscera_priced
    }

    pub fn total_items(self) -> usize {
        self.gear_total + self.gems_total + self.viscera_total
    }
}

/// Persisted per-snapshot audit entry recording an anomalous or speculative API price that was
/// capped, quarantined, rejected, or reverted so `Snapshots -> Price Changes` stays transparent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotFilteredSpike {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub raw_unit_chaos: f64,
    pub safe_unit_chaos: f64,
    pub avoided_chaos: f64,
    /// `"vendor_cap"` | `"card_cap"` | `"quarantined"` | `"rejected"` | `"reverted"`
    pub action_kind: String,
    pub reason: String,
    #[serde(default)]
    pub icon: String,
}
