use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterSummary {
    pub name: String,
    #[serde(default)]
    pub league: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabColour {
    #[serde(default)]
    pub r: u8,
    #[serde(default)]
    pub g: u8,
    #[serde(default)]
    pub b: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashTabMeta {
    pub id: String,
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "i")]
    pub index: usize,
    #[serde(rename = "type", default)]
    pub tab_type: String,
    #[serde(default)]
    pub colour: Option<TabColour>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ItemSocket {
    pub group: u8,
    /// Socket colour code from GGG (`"R"`, `"G"`, `"B"`, `"W"`, `"A"`, `"DV"`).
    #[serde(default)]
    pub colour: String,
    /// Socket attribute code from GGG (`"S"`, `"D"`, `"I"`, `"G"`, `"A"`, `"DV"`).
    #[serde(default)]
    pub attr: String,
}

/// Canonical Path of Exile inline value style matching GGG's `ItemProperty.values[i][1]` codes
/// (`0` Default White, `1` Augmented Blue, `2` Unmet Red, `4` Fire, `5` Cold, `6` Lightning, `7` Chaos)
/// plus muted gray property/requirement labels (`Label`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TooltipSpanStyle {
    Label,
    Default,
    Augmented,
    Unmet,
    Fire,
    Cold,
    Lightning,
    Chaos,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooltipSpan {
    pub text: String,
    pub style: TooltipSpanStyle,
}

pub type StyledTooltipLine = Vec<TooltipSpan>;

/// Computed in-game gem Level & Quality bonus breakdown from socket colour, host item local mods,
/// linked support gems (Empower / Enhance / Awakened Supports), equipped items, passive jewels,
/// and passive skill tree nodes/masteries/overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GemBonusBreakdown {
    pub base_level: u8,
    pub is_max_level: bool,
    pub item_levels: i32,
    pub support_levels: i32,
    pub global_levels: i32,
    pub base_quality: u8,
    pub item_quality: i32,
    pub support_quality: i32,
    pub global_quality: i32,
    pub socket_colour_quality: i32,
}

impl GemBonusBreakdown {
    pub fn total_level_bonus(&self) -> i32 {
        self.item_levels + self.support_levels + self.global_levels
    }

    pub fn effective_level(&self) -> i32 {
        (self.base_level as i32 + self.total_level_bonus()).max(1)
    }

    pub fn total_quality_bonus(&self) -> i32 {
        self.item_quality + self.support_quality + self.global_quality + self.socket_colour_quality
    }
}

/// Structured per-mod metadata preserved from GGG 3.29+ `ItemMod` objects (`hash`, `mods[].magnitudes`, `tier`)
/// so Trade queries get exact stat IDs and official `(min, max)` roll bounds with zero guesswork.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemModMeta {
    pub domain: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trade_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<u8>,
}

/// Rich in-game Path of Exile item tooltip metadata parsed directly from GGG's stash/character APIs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemTooltipData {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styled_properties: Vec<StyledTooltipLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styled_requirements: Vec<StyledTooltipLine>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sec_descr_text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enchant_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implicit_mods: Vec<String>,
    /// Inherent base utility flask effects (e.g. `40% increased Movement Speed` on Quicksilver Flask),
    /// kept separately so Trade pricing never mistakes base flask effects for corrupted implicits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub utility_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fractured_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explicit_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crafted_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub veiled_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crucible_mods: Vec<String>,
    /// Optional structured GGG 3.29+ per-mod hashes and `(roll_min, roll_max)` bounds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mod_meta: Vec<ItemModMeta>,
    /// Optional tooltip header override for Vaal Hybrid Skill Gems whose primary stats belong to
    /// `hybrid.baseTypeName` (e.g. `Cold Snap of Power`) while the secondary Vaal block belongs
    /// to `typeLine` (e.g. `Vaal Cold Snap`). Keeps `NormalizedItem.display_name` intact for pricing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub display_title_override: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hybrid_title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hybrid_properties: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styled_hybrid_properties: Vec<StyledTooltipLine>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hybrid_sec_descr: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hybrid_explicit_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flavour_text: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub descr_text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub card_art: String,
    /// Raw GGG markup lines for Divination Card rewards (`<uniqueitem>{...}`, `<currencyitem>{...}`,
    /// `<corrupted>{...}`) so authentic in-game reward colors render inside the card frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub card_reward_raw: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub twice_corrupted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_foulborn: bool,
}

impl ItemTooltipData {
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty()
            && self.styled_properties.is_empty()
            && self.requirements.is_empty()
            && self.styled_requirements.is_empty()
            && self.sec_descr_text.is_empty()
            && self.enchant_mods.is_empty()
            && self.implicit_mods.is_empty()
            && self.fractured_mods.is_empty()
            && self.explicit_mods.is_empty()
            && self.crafted_mods.is_empty()
            && self.veiled_mods.is_empty()
            && self.crucible_mods.is_empty()
            && self.display_title_override.is_empty()
            && self.hybrid_title.is_empty()
            && self.flavour_text.is_empty()
            && self.descr_text.is_empty()
            && self.card_art.is_empty()
    }
}

/// Equipped character item, flask, passive-tree jewel, or socketed gem/Abyssal Jewel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CharacterItem {
    pub id: String,
    /// Clean title (`name` when present, otherwise `typeLine` so Magic/Flask titles stay complete).
    pub name: String,
    /// Clean `typeLine` (shown as secondary header line when distinct from `name`).
    pub type_line: String,
    pub base_type: String,
    pub frame_type: u8,
    pub ilvl: u16,
    pub w: u8,
    pub h: u8,
    pub x: u16,
    pub y: u16,
    pub inventory_id: String,
    pub corrupted: bool,
    #[serde(default)]
    pub twice_corrupted: bool,
    pub identified: bool,
    pub mirrored: bool,
    pub split: bool,
    pub fractured: bool,
    pub synthesised: bool,
    pub is_relic: bool,
    pub searing: bool,
    pub tangled: bool,
    pub influences: Vec<String>,
    pub sockets: Vec<ItemSocket>,
    pub links: u8,
    pub socket_index: Option<u8>,
    #[serde(default)]
    pub gem_colour: String,
    pub is_support: bool,
    pub is_abyss_jewel: bool,
    pub gem_level: Option<u8>,
    pub gem_quality: Option<u8>,
    pub icon: String,
    pub tooltip: ItemTooltipData,
    pub socketed_items: Vec<CharacterItem>,
}

impl CharacterItem {
    /// Canonical PoE rarity visual class (`0` Normal, `1` Magic, `2` Rare, `3` Unique/Relic, `4` Gem).
    pub fn effective_item_class(&self) -> u8 {
        match self.frame_type {
            15 => 15,
            3 | 9 | 10 => 3,
            4 => 4,
            6 => 6,
            5 => 5,
            2 => 2,
            1 => 1,
            _ => 0,
        }
    }

    /// Returns secondary title line for authentic 2-line PoE headers (Rare/Unique items).
    pub fn subtitle_line(&self) -> &str {
        if !self.type_line.is_empty() && !self.type_line.eq_ignore_ascii_case(&self.name) {
            self.type_line.as_str()
        } else if !self.base_type.is_empty() && !self.base_type.eq_ignore_ascii_case(&self.name) {
            self.base_type.as_str()
        } else {
            ""
        }
    }
}

/// Complete bare-bones snapshot of a character's equipped gear, flasks, and passive-tree jewels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterGearSnapshot {
    pub character_name: String,
    pub league: String,
    pub class: String,
    pub level: u32,
    pub fetched_at: DateTime<Utc>,
    /// Equipped items excluding `MainInventory` (Weapon, Offhand, Weapon2, Offhand2, Helm,
    /// BodyArmour, Gloves, Boots, Belt, Amulet, Ring, Ring2, Trinket, Flask).
    pub equipped: Vec<CharacterItem>,
    /// Jewels & Cluster Jewels socketed in the Passive Skill Tree (`get-passive-skills`).
    pub passive_jewels: Vec<CharacterItem>,
    /// Equipped Wickerman / league-mechanic Viscera (`VisceraHead`, `VisceraBody`,
    /// `VisceraArm`, `VisceraLeg` from `get-items` `items` or `wickerman` arrays).
    #[serde(default)]
    pub viscera: Vec<CharacterItem>,
    /// Global gem level / quality modifier lines resolved from allocated passive tree nodes,
    /// masteries (`Cold Mastery`, `Chaos Mastery`, `Critical Mastery`), and `skill_overrides`
    /// (such as Runegrafts & Tattoos).
    #[serde(default)]
    pub passive_global_mods: Vec<String>,
    /// True when the character has allocated `The Unseen Hand` (Nameless Bloodline Ascendancy
    /// node `43902`, `+1 Ring Slot`) on the passive skill tree.
    #[serde(default)]
    pub has_third_ring_slot: bool,
}

impl CharacterGearSnapshot {
    pub fn item_in_slot(&self, inventory_id: &str) -> Option<&CharacterItem> {
        self.equipped
            .iter()
            .find(|i| i.inventory_id.eq_ignore_ascii_case(inventory_id))
    }

    pub fn flask_in_slot(&self, slot_index: u16) -> Option<&CharacterItem> {
        self.equipped
            .iter()
            .find(|i| i.inventory_id.eq_ignore_ascii_case("Flask") && i.x == slot_index)
    }

    pub fn has_weapon_swap(&self) -> bool {
        self.item_in_slot("Weapon2").is_some() || self.item_in_slot("Offhand2").is_some()
    }

    pub fn has_third_ring_visible(&self) -> bool {
        self.has_third_ring_slot || self.item_in_slot("Ring3").is_some()
    }

    pub fn has_trinket_equipped(&self) -> bool {
        self.item_in_slot("Trinket").is_some()
    }

    pub fn gear_count(&self) -> usize {
        self.equipped
            .iter()
            .filter(|i| !i.inventory_id.eq_ignore_ascii_case("Flask"))
            .count()
    }

    pub fn flask_count(&self) -> usize {
        self.equipped
            .iter()
            .filter(|i| i.inventory_id.eq_ignore_ascii_case("Flask"))
            .count()
    }

    pub fn viscera_count(&self) -> usize {
        self.viscera.len()
    }

    pub fn total_socketed_gems(&self) -> usize {
        self.equipped
            .iter()
            .flat_map(|i| i.socketed_items.iter())
            .filter(|s| !s.is_abyss_jewel)
            .count()
    }

    pub fn total_jewels(&self) -> usize {
        let abyss_in_gear = self
            .equipped
            .iter()
            .flat_map(|i| i.socketed_items.iter())
            .filter(|s| s.is_abyss_jewel)
            .count();
        self.passive_jewels.len() + abyss_in_gear
    }
}

/// Normalized PoE item extracted from a stash tab.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedItem {
    pub id: String,
    pub display_name: String,
    pub base_type: String,
    pub stack_size: u32,
    pub frame_type: u8,
    pub ilvl: u16,
    pub corrupted: bool,
    pub identified: bool,
    pub links: u8,
    pub gem_level: Option<u8>,
    pub gem_quality: Option<u8>,
    pub map_tier: Option<u8>,
    /// Endgame map classification/influence hint extracted from `implicitMods`, `influences`,
    /// `isRelic`, and base type (`Valdo`, `Nightmare`, `Originator`, `Blight-ravaged`, `Blighted`,
    /// `Baran`, `Al-Hezmin`, `Drox`, `Veritania`, `The Purifier`, `The Constrictor`,
    /// `The Eradicator`, `The Enslaver`, `Shaper Guardian`).
    #[serde(default)]
    pub map_hint: Option<String>,
    pub flask_count_hint: Option<u8>,
    pub inventory_id: String,
    pub source_tab: String,
    #[serde(default)]
    pub tab_id: String,
    pub icon: String,
    #[serde(default)]
    pub tooltip: ItemTooltipData,
}

impl NormalizedItem {
    pub fn is_map(&self) -> bool {
        if self.map_tier.is_some() || self.map_hint.is_some() {
            return true;
        }
        let b = self.base_type.as_str();
        b.ends_with(" Map")
            || b.starts_with("Map (Tier ")
            || b.starts_with("Blighted ")
            || b.starts_with("Blight-ravaged ")
            || self.display_name.ends_with(" Map")
            || self.display_name.starts_with("Map (Tier ")
    }
}

/// Returns `true` for zero-value basic scrolls and scroll scraps (`Portal Scroll`,
/// `Scroll of Wisdom`, `Scroll Fragment`) that should be excluded completely from
/// stash parsing, pricing, and economy snapshots so they never inflate net worth.
pub fn is_ignored_scroll_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("Portal Scroll")
        || trimmed.eq_ignore_ascii_case("Scroll of Wisdom")
        || trimmed.eq_ignore_ascii_case("Scroll Fragment")
        || trimmed.eq_ignore_ascii_case("Scroll Scrap")
}

/// Returns `true` when a normalized item represents a basic scroll or scroll scrap.
pub fn is_ignored_scroll_item(item: &NormalizedItem) -> bool {
    is_ignored_scroll_name(&item.display_name) || is_ignored_scroll_name(&item.base_type)
}

pub fn is_viscera_inventory_slot(inventory_id: &str) -> bool {
    inventory_id.eq_ignore_ascii_case("VisceraHead")
        || inventory_id.eq_ignore_ascii_case("VisceraBody")
        || inventory_id.eq_ignore_ascii_case("VisceraArm")
        || inventory_id.eq_ignore_ascii_case("VisceraLeg")
}

pub fn viscera_slot_order(inventory_id: &str) -> u8 {
    if inventory_id.eq_ignore_ascii_case("VisceraHead") {
        0
    } else if inventory_id.eq_ignore_ascii_case("VisceraBody") {
        1
    } else if inventory_id.eq_ignore_ascii_case("VisceraArm") {
        2
    } else if inventory_id.eq_ignore_ascii_case("VisceraLeg") {
        3
    } else {
        4
    }
}
