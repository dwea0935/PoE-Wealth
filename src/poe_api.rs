use anyhow::{bail, Context, Result};
use reqwest::header::{COOKIE, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::rate_limit::GggRateLimiter;

pub const SYNC_CANCELLED_ERR: &str = "SYNC_CANCELLED";

const POE_BASE_URL: &str = "https://www.pathofexile.com";
const APP_USER_AGENT: &str = crate::app_info::GGG_USER_AGENT;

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

#[derive(Debug, Clone, Default)]
struct RawSocket {
    group: u8,
    colour: String,
    attr: String,
}

#[derive(Debug, Clone)]
struct RawProperty {
    name: String,
    values: Vec<serde_json::Value>,
    display_mode: u8,
    suffix: String,
}

#[derive(Debug, Clone)]
struct RawPoeItem {
    id: String,
    name: String,
    type_line: String,
    base_type: String,
    stack_size: Option<u32>,
    frame_type: u8,
    ilvl: u16,
    w: u8,
    h: u8,
    x: u16,
    y: u16,
    corrupted: bool,
    twice_corrupted: bool,
    identified: bool,
    mirrored: bool,
    split: bool,
    fractured: bool,
    synthesised: bool,
    is_relic: bool,
    foulborn: bool,
    searing: bool,
    tangled: bool,
    inventory_id: String,
    sockets: Vec<RawSocket>,
    socket_index: Option<u8>,
    gem_colour: String,
    is_support: bool,
    is_abyss_jewel: bool,
    properties: Vec<RawProperty>,
    requirements: Vec<RawProperty>,
    enchant_mods: Vec<String>,
    implicit_mods: Vec<String>,
    utility_mods: Vec<String>,
    mutated_mods: Vec<String>,
    fractured_mods: Vec<String>,
    explicit_mods: Vec<String>,
    crafted_mods: Vec<String>,
    veiled_mods: Vec<String>,
    crucible_mods: Vec<String>,
    mod_meta: Vec<ItemModMeta>,
    hybrid_is_vaal: bool,
    hybrid_title: String,
    hybrid_properties: Vec<RawProperty>,
    hybrid_sec_descr: String,
    hybrid_explicit_mods: Vec<String>,
    flavour_text: Vec<String>,
    descr_text: String,
    sec_descr_text: String,
    art_filename: String,
    influences: Vec<String>,
    icon: String,
    socketed_items: Vec<RawPoeItem>,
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
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub fetched_at: chrono::DateTime<chrono::Utc>,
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

struct ParsedItemMod {
    text: String,
    fractured: bool,
    crafted: bool,
    trade_hash: Option<String>,
    roll_min: Option<f64>,
    roll_max: Option<f64>,
    tier: Option<u8>,
}

fn parse_json_f64(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

/// Parses both GGG 3.29+ `ItemMod` objects (`{"description": "...", "hash": "...", "mods": [...], "flags": {...}}`)
/// and legacy plain string modifiers seamlessly.
fn parse_item_mod_value(v: &serde_json::Value) -> Option<ParsedItemMod> {
    if let Some(s) = v.as_str() {
        return Some(ParsedItemMod {
            text: s.to_string(),
            fractured: false,
            crafted: false,
            trade_hash: None,
            roll_min: None,
            roll_max: None,
            tier: None,
        });
    }
    let obj = v.as_object()?;
    let text = obj
        .get("description")
        .or_else(|| obj.get("text"))
        .and_then(|x| x.as_str())?
        .to_string();
    let flags = obj.get("flags").and_then(|f| f.as_object());
    let fractured = flags
        .and_then(|f| f.get("fractured"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let crafted = flags
        .and_then(|f| f.get("crafted"))
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let trade_hash = obj
        .get("hash")
        .and_then(|h| h.as_str())
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(|h| h.strip_prefix("stat.").unwrap_or(h).to_string());
    let mut roll_min = None;
    let mut roll_max = None;
    let mut tier = None;
    if let Some(first_mod) = obj
        .get("mods")
        .and_then(|m| m.as_array())
        .and_then(|arr| arr.first())
        .and_then(|m| m.as_object())
    {
        if let Some(t_str) = first_mod.get("tier").and_then(|t| t.as_str()) {
            let digits: String = t_str.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u8>() {
                if n > 0 {
                    tier = Some(n);
                }
            }
        }
        if let Some(mags) = first_mod.get("magnitudes").and_then(|m| m.as_array()) {
            if mags.len() == 1 {
                if let Some(mo) = mags[0].as_object() {
                    roll_min = mo.get("min").and_then(parse_json_f64);
                    roll_max = mo.get("max").and_then(parse_json_f64);
                }
            } else if mags.len() == 2 {
                // Range-style mods like `Adds X to Y Damage`: store average min/max bounds
                if let (Some(m0), Some(m1)) = (mags[0].as_object(), mags[1].as_object()) {
                    if let (Some(a0), Some(b0), Some(a1), Some(b1)) = (
                        m0.get("min").and_then(parse_json_f64),
                        m0.get("max").and_then(parse_json_f64),
                        m1.get("min").and_then(parse_json_f64),
                        m1.get("max").and_then(parse_json_f64),
                    ) {
                        roll_min = Some((a0 + a1) * 0.5);
                        roll_max = Some((b0 + b1) * 0.5);
                    }
                }
            }
        }
    }
    Some(ParsedItemMod {
        text,
        fractured,
        crafted,
        trade_hash,
        roll_min,
        roll_max,
        tier,
    })
}

fn check_ggg_error(root: &serde_json::Value, endpoint: &str) -> Result<()> {
    if let Some(err) = root.get("error").filter(|v| !v.is_null()) {
        if let Some(obj) = err.as_object() {
            let code = obj.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
            let msg = obj
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown GGG API error");
            bail!("GGG {endpoint} error ({code}): {msg}");
        }
        if let Some(s) = err.as_str() {
            bail!("GGG {endpoint} error: {s}");
        }
    }
    Ok(())
}

fn parse_tab_meta(v: &serde_json::Value, fallback_index: usize) -> Option<StashTabMeta> {
    let obj = v.as_object()?;
    let id = obj
        .get("id")
        .and_then(|x| {
            x.as_str()
                .map(str::to_string)
                .or_else(|| x.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| format!("tab-{fallback_index}"));
    let name = obj
        .get("n")
        .or_else(|| obj.get("name"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let index = obj
        .get("i")
        .or_else(|| obj.get("index"))
        .and_then(|x| x.as_u64())
        .map(|n| n as usize)
        .unwrap_or(fallback_index);
    let tab_type = obj
        .get("type")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    // GGG's PHP backend can serialize empty colour structs as `[]` or `null`.
    let colour = obj
        .get("colour")
        .and_then(|c| c.as_object())
        .map(|c| TabColour {
            r: c.get("r").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
            g: c.get("g").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
            b: c.get("b").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
        });
    let hidden = obj
        .get("hidden")
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
        || tab_type.eq_ignore_ascii_case("Folder");

    Some(StashTabMeta {
        id,
        name,
        index,
        tab_type,
        colour,
        hidden,
    })
}

fn parse_raw_item(v: &serde_json::Value) -> Option<RawPoeItem> {
    let obj = v.as_object()?;
    let id = obj
        .get("id")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let name = obj
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let type_line = obj
        .get("typeLine")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let base_type = obj
        .get("baseType")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let stack_size = obj
        .get("stackSize")
        .and_then(|x| x.as_u64())
        .map(|n| n.min(u32::MAX as u64) as u32);
    let frame_type = obj
        .get("frameType")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min(255) as u8;
    let ilvl = obj
        .get("ilvl")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min(u16::MAX as u64) as u16;
    let w = obj
        .get("w")
        .and_then(|x| x.as_u64())
        .unwrap_or(1)
        .clamp(1, 4) as u8;
    let h = obj
        .get("h")
        .and_then(|x| x.as_u64())
        .unwrap_or(1)
        .clamp(1, 6) as u8;
    let x = obj
        .get("x")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u16::MAX as u64) as u16;
    let y = obj
        .get("y")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u16::MAX as u64) as u16;
    let corrupted = obj
        .get("corrupted")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let twice_corrupted = obj
        .get("twiceCorrupted")
        .or_else(|| obj.get("doubleCorrupted"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let identified = obj
        .get("identified")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    let mirrored = obj
        .get("duplicated")
        .or_else(|| obj.get("mirrored"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let split = obj
        .get("split")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let fractured = obj
        .get("fractured")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let synthesised = obj
        .get("synthesised")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let is_relic = obj
        .get("isRelic")
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
        || obj.get("foilVariation").is_some_and(|v| !v.is_null());
    let foulborn = obj
        .get("foulborn")
        .or_else(|| obj.get("foulbornItem"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
        || name.starts_with("Foulborn ")
        || type_line.starts_with("Foulborn ");
    let searing = obj
        .get("searing")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let tangled = obj
        .get("tangled")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let inventory_id = obj
        .get("inventoryId")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let sockets = obj
        .get("sockets")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let g = s.get("group").and_then(|v| v.as_u64())?;
                    let attr = s
                        .get("attr")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let colour = s
                        .get("sColour")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| match attr.as_str() {
                            "S" => "R".to_string(),
                            "D" => "G".to_string(),
                            "I" => "B".to_string(),
                            "G" => "W".to_string(),
                            "A" => "A".to_string(),
                            "DV" => "DV".to_string(),
                            _ => "W".to_string(),
                        });
                    Some(RawSocket {
                        group: g.min(255) as u8,
                        colour,
                        attr,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let socket_index = obj
        .get("socket")
        .and_then(|v| v.as_u64())
        .map(|n| n.min(255) as u8);
    let gem_colour = obj
        .get("colour")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let is_support = obj
        .get("support")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let is_abyss_jewel = obj
        .get("abyssJewel")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let parse_props_from =
        |map: &serde_json::Map<String, serde_json::Value>, key: &str| -> Vec<RawProperty> {
            map.get(key)
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let po = p.as_object()?;
                            let pname = po
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let values = po
                                .get("values")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let display_mode = po
                                .get("displayMode")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                                .min(255) as u8;
                            let suffix = po
                                .get("suffix")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            Some(RawProperty {
                                name: pname,
                                values,
                                display_mode,
                                suffix,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
    let parse_props = |key: &str| -> Vec<RawProperty> { parse_props_from(obj, key) };
    let parse_str_arr = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(parse_item_mod_value)
                    .map(|m| m.text)
                    .collect()
            })
            .unwrap_or_default()
    };
    let parse_typed_mods = |key: &str| -> Vec<ParsedItemMod> {
        obj.get(key)
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(parse_item_mod_value).collect())
            .unwrap_or_default()
    };
    let properties = parse_props("properties");
    let requirements = parse_props("requirements");
    let mut mod_meta: Vec<ItemModMeta> = Vec::new();
    let mut record_meta = |domain: &str, m: &ParsedItemMod| {
        if m.trade_hash.is_some() || m.roll_min.is_some() || m.roll_max.is_some() || m.tier.is_some() {
            for line in m.text.split('\n') {
                let clean = strip_poe_markup(line);
                if !clean.is_empty() {
                    mod_meta.push(ItemModMeta {
                        domain: domain.to_string(),
                        text: clean,
                        trade_hash: m.trade_hash.clone(),
                        roll_min: m.roll_min,
                        roll_max: m.roll_max,
                        tier: m.tier,
                    });
                }
            }
        }
    };
    let mut enchant_mods = Vec::new();
    for m in parse_typed_mods("enchantMods") {
        record_meta("enchant", &m);
        enchant_mods.push(m.text);
    }
    let mut implicit_mods = Vec::new();
    for m in parse_typed_mods("implicitMods") {
        record_meta("implicit", &m);
        implicit_mods.push(m.text);
    }
    for m in parse_typed_mods("scourgeMods") {
        record_meta("implicit", &m);
        implicit_mods.push(m.text);
    }
    let utility_mods = parse_str_arr("utilityMods");
    let mut mutated_mods = Vec::new();
    for m in parse_typed_mods("mutatedMods") {
        record_meta("explicit", &m);
        mutated_mods.push(m.text);
    }
    let mut fractured_mods = Vec::new();
    for m in parse_typed_mods("fracturedMods") {
        record_meta("fractured", &m);
        fractured_mods.push(m.text);
    }
    let mut explicit_mods = Vec::new();
    let mut crafted_mods = Vec::new();
    for m in parse_typed_mods("craftedMods") {
        record_meta("crafted", &m);
        crafted_mods.push(m.text);
    }
    let veiled_mods = parse_str_arr("veiledMods");
    let crucible_mods = parse_str_arr("crucibleMods");
    for m in parse_typed_mods("explicitMods") {
        if m.fractured {
            record_meta("fractured", &m);
            fractured_mods.push(m.text);
        } else if m.crafted {
            record_meta("crafted", &m);
            crafted_mods.push(m.text);
        } else {
            record_meta("explicit", &m);
            explicit_mods.push(m.text);
        }
    }
    let foulborn = foulborn || (matches!(frame_type, 3 | 9 | 10) && !mutated_mods.is_empty());
    // Vaal / Hybrid Skill Gems carry secondary skill metadata under `hybrid`.
    let mut hybrid_is_vaal = obj
        .get("isVaalGem")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut hybrid_title = String::new();
    let mut hybrid_properties = Vec::new();
    let mut hybrid_sec_descr = String::new();
    let mut hybrid_explicit_mods = Vec::new();
    if let Some(hyb) = obj.get("hybrid").and_then(|h| h.as_object()) {
        if hyb
            .get("isVaalGem")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            hybrid_is_vaal = true;
        }
        if let Some(bt) = hyb.get("baseTypeName").and_then(|x| x.as_str()) {
            hybrid_title = bt.to_string();
        }
        hybrid_properties = parse_props_from(hyb, "properties");
        if let Some(sec) = hyb.get("secDescrText").and_then(|x| x.as_str()) {
            hybrid_sec_descr = sec.to_string();
        }
        if let Some(arr) = hyb.get("explicitMods").and_then(|x| x.as_array()) {
            let hmods: Vec<String> = arr
                .iter()
                .filter_map(parse_item_mod_value)
                .map(|m| m.text)
                .collect();
            if explicit_mods.is_empty() {
                explicit_mods = hmods;
            } else {
                hybrid_explicit_mods = hmods;
            }
        }
    }
    let flavour_text = parse_str_arr("flavourText");
    let descr_text = obj
        .get("descrText")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let mut sec_descr_text = obj
        .get("secDescrText")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if sec_descr_text.is_empty() && !hybrid_sec_descr.is_empty() {
        sec_descr_text = std::mem::take(&mut hybrid_sec_descr);
    }
    let art_filename = obj
        .get("artFilename")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut influences: Vec<String> = obj
        .get("influences")
        .and_then(|x| x.as_object())
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v.as_bool().unwrap_or(false))
                .map(|(k, _)| k.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    if obj.get("shaper").and_then(|v| v.as_bool()).unwrap_or(false)
        && !influences.iter().any(|s| s == "shaper")
    {
        influences.push("shaper".to_string());
    }
    if obj.get("elder").and_then(|v| v.as_bool()).unwrap_or(false)
        && !influences.iter().any(|s| s == "elder")
    {
        influences.push("elder".to_string());
    }
    let icon = obj
        .get("icon")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let socketed_items = obj
        .get("socketedItems")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(parse_raw_item).collect())
        .unwrap_or_default();

    Some(RawPoeItem {
        id,
        name,
        type_line,
        base_type,
        stack_size,
        frame_type,
        ilvl,
        w,
        h,
        x,
        y,
        corrupted,
        twice_corrupted,
        identified,
        mirrored,
        split,
        fractured,
        synthesised,
        is_relic,
        foulborn,
        searing,
        tangled,
        inventory_id,
        sockets,
        socket_index,
        gem_colour,
        is_support,
        is_abyss_jewel,
        properties,
        requirements,
        enchant_mods,
        implicit_mods,
        utility_mods,
        mutated_mods,
        fractured_mods,
        explicit_mods,
        crafted_mods,
        veiled_mods,
        crucible_mods,
        mod_meta,
        hybrid_is_vaal,
        hybrid_title,
        hybrid_properties,
        hybrid_sec_descr,
        hybrid_explicit_mods,
        flavour_text,
        descr_text,
        sec_descr_text,
        art_filename,
        influences,
        icon,
        socketed_items,
    })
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

fn parse_stash_response(
    body: &str,
    tab_index: usize,
    tab_label: Option<&str>,
) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
    let root: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("Invalid get-stash-items JSON: {}", truncate_preview(body, 140)))?;
    check_ggg_error(&root, "get-stash-items")?;

    let tabs: Vec<StashTabMeta> = root
        .get("tabs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, t)| parse_tab_meta(t, idx))
                .collect()
        })
        .unwrap_or_default();

    let resolved_label = tab_label
        .map(str::to_string)
        .or_else(|| {
            tabs.iter()
                .find(|t| t.index == tab_index)
                .map(|t| t.name.clone())
        })
        .unwrap_or_else(|| format!("Tab #{tab_index}"));

    let items: Vec<NormalizedItem> = root
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_raw_item)
                .map(|raw| normalize_raw_item(raw, resolved_label.clone()))
                .filter(|item| !is_ignored_scroll_item(item))
                .collect()
        })
        .unwrap_or_default();

    Ok((tabs, items))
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

#[derive(Clone)]
pub struct PoeApiClient {
    http: reqwest::Client,
    /// Stash endpoint pacer (`get-stash-items`).
    limiter: GggRateLimiter,
    /// Dedicated Character endpoint pacer (`get-characters`, `get-items`, `get-passive-skills`)
    /// so GGG's looser Character rate-limit headers never overwrite Stash window caps.
    char_limiter: GggRateLimiter,
}

impl PoeApiClient {
    pub fn new(limiter: GggRateLimiter) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .context("Failed to initialize HTTP client")?;
        Ok(Self {
            http,
            limiter,
            char_limiter: GggRateLimiter::new(),
        })
    }

    pub fn limiter(&self) -> &GggRateLimiter {
        &self.limiter
    }

    async fn get_text_with_cookie_lim(
        &self,
        url: &str,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
        limiter: &GggRateLimiter,
    ) -> Result<String> {
        let sess = poesessid.trim();
        if sess.is_empty() {
            bail!("POESESSID is empty — open Settings and sign in with Path of Exile.");
        }

        for attempt in 0..4 {
            if !limiter.acquire_cancellable(cancel).await {
                bail!("{SYNC_CANCELLED_ERR}");
            }
            let resp = self
                .http
                .get(url)
                .header(USER_AGENT, APP_USER_AGENT)
                .header(COOKIE, format!("POESESSID={sess}"))
                .send()
                .await
                .with_context(|| "Network error talking to pathofexile.com")?;

            let status = resp.status().as_u16();
            limiter.record_response_headers(resp.headers(), status);

            if status == 429 && attempt < 3 {
                // `record_response_headers` set `blocked_until`; the next loop iteration sleeps
                // cleanly until the Retry-After window expires and then resumes.
                continue;
            }

            let body = resp.text().await.unwrap_or_default();
            if status == 401 || status == 403 {
                bail!(
                    "GGG returned HTTP {status} (unauthorized). Re-authenticate in Settings."
                );
            }
            if status == 404 {
                bail!("GGG returned HTTP 404 — check accountName#discriminator, character name, and league.");
            }
            if !(200..300).contains(&status) {
                bail!("GGG API returned HTTP {status}: {}", truncate_preview(&body, 160));
            }
            return Ok(body);
        }

        bail!("GGG rate limit (HTTP 429) persisted after waiting; try again shortly.")
    }

    /// Lists all characters on the account (used in Settings dropdown).
    pub async fn fetch_characters(
        &self,
        account_name: &str,
        realm: &str,
        poesessid: &str,
    ) -> Result<Vec<CharacterSummary>> {
        let mut url = format!(
            "{POE_BASE_URL}/character-window/get-characters?realm={}",
            urlencoding::encode(realm.trim())
        );
        if !account_name.trim().is_empty() {
            url.push_str("&accountName=");
            url.push_str(&urlencoding::encode(account_name.trim()));
        }
        let body = self
            .get_text_with_cookie_lim(&url, poesessid, None, &self.char_limiter)
            .await?;
        if body.trim_start().starts_with('{') {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                if let Some(msg) = val
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                {
                    bail!("GGG get-characters error: {msg}");
                }
            }
        }
        let chars: Vec<CharacterSummary> = serde_json::from_str(&body)
            .with_context(|| format!("Unexpected get-characters JSON: {}", truncate_preview(&body, 140)))?;
        Ok(chars)
    }

    /// Fetches a single stash tab (and optionally the full tab list metadata when `include_tabs = true`).
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_stash_tab(
        &self,
        account_name: &str,
        league: &str,
        realm: &str,
        tab_index: usize,
        tab_label: Option<&str>,
        include_tabs: bool,
        poesessid: &str,
    ) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
        self.fetch_stash_tab_cancellable(
            account_name,
            league,
            realm,
            tab_index,
            tab_label,
            include_tabs,
            poesessid,
            None,
        )
        .await
    }

    /// Cancellable variant used by continuous slow-mode full-stash syncs.
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_stash_tab_cancellable(
        &self,
        account_name: &str,
        league: &str,
        realm: &str,
        tab_index: usize,
        tab_label: Option<&str>,
        include_tabs: bool,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
        if account_name.trim().is_empty() || league.trim().is_empty() {
            bail!("Configure Account Name (Name#1234) and League in Settings first.");
        }
        let url = format!(
            "{POE_BASE_URL}/character-window/get-stash-items?accountName={}&realm={}&league={}&tabs={}&tabIndex={}",
            urlencoding::encode(account_name.trim()),
            urlencoding::encode(realm.trim()),
            urlencoding::encode(league.trim()),
            if include_tabs { 1 } else { 0 },
            tab_index,
        );
        let body = self
            .get_text_with_cookie_lim(&url, poesessid, cancel, &self.limiter)
            .await?;
        parse_stash_response(&body, tab_index, tab_label)
    }

    /// Fetches equipped gear, flasks, socketed gems/Abyssal Jewels (`get-items`), and
    /// passive-tree jewels (`get-passive-skills`) for the selected character.
    pub async fn fetch_character_gear(
        &self,
        account_name: &str,
        character_name: &str,
        realm: &str,
        poesessid: &str,
    ) -> Result<(CharacterGearSnapshot, Option<String>)> {
        let acct = account_name.trim();
        let ch = character_name.trim();
        if acct.is_empty() || ch.is_empty() {
            bail!("Configure Account Name and Character in Settings first.");
        }
        let enc_acct = urlencoding::encode(acct);
        let enc_char = urlencoding::encode(ch);
        let enc_realm = urlencoding::encode(realm.trim());

        let items_url = format!(
            "{POE_BASE_URL}/character-window/get-items?accountName={enc_acct}&realm={enc_realm}&character={enc_char}"
        );
        let items_body = self
            .get_text_with_cookie_lim(&items_url, poesessid, None, &self.char_limiter)
            .await?;
        let mut snap = parse_character_items_response(&items_body, ch)?;

        let passive_url = format!(
            "{POE_BASE_URL}/character-window/get-passive-skills?accountName={enc_acct}&realm={enc_realm}&character={enc_char}"
        );
        let passive_warn = match self
            .get_text_with_cookie_lim(&passive_url, poesessid, None, &self.char_limiter)
            .await
        {
            Ok(body) => match parse_passive_skills_response(&body) {
                Ok(parsed) => {
                    snap.passive_jewels = parsed.jewels;
                    snap.passive_global_mods = parsed.global_mods;
                    snap.has_third_ring_slot = parsed.has_third_ring_slot;
                    if !parsed.viscera.is_empty() {
                        merge_equipped_viscera(&mut snap.viscera, parsed.viscera);
                    }
                    None
                }
                Err(err) => Some(format!("Passive jewels parse skipped: {err}")),
            },
            Err(err) => Some(format!("Passive tree jewels unavailable: {err}")),
        };

        Ok((snap, passive_warn))
    }
}

fn raw_to_character_item(raw: RawPoeItem) -> CharacterItem {
    let clean_name = strip_loc_tags(&raw.name);
    let clean_type = strip_loc_tags(&raw.type_line);
    let clean_base = if !raw.base_type.trim().is_empty() {
        strip_loc_tags(&raw.base_type)
    } else {
        clean_type.clone()
    };
    let name = if !clean_name.is_empty() {
        clean_name
    } else if !clean_type.is_empty() {
        clean_type.clone()
    } else {
        clean_base.clone()
    };
    let links = max_socket_links(&raw.sockets);
    let (gem_level, gem_quality, _) = extract_properties(&raw.properties);
    let tooltip = build_item_tooltip_data(&raw);
    let sockets: Vec<ItemSocket> = raw
        .sockets
        .into_iter()
        .map(|s| ItemSocket {
            group: s.group,
            colour: s.colour,
            attr: s.attr,
        })
        .collect();
    let mut socketed_items: Vec<CharacterItem> = raw
        .socketed_items
        .into_iter()
        .map(raw_to_character_item)
        .collect();
    socketed_items.sort_by_key(|s| s.socket_index.unwrap_or(u8::MAX));

    CharacterItem {
        id: raw.id,
        name,
        type_line: clean_type,
        base_type: clean_base,
        frame_type: raw.frame_type,
        ilvl: raw.ilvl,
        w: raw.w,
        h: raw.h,
        x: raw.x,
        y: raw.y,
        inventory_id: raw.inventory_id,
        corrupted: raw.corrupted,
        twice_corrupted: raw.twice_corrupted,
        identified: raw.identified,
        mirrored: raw.mirrored,
        split: raw.split,
        fractured: raw.fractured || !tooltip.fractured_mods.is_empty(),
        synthesised: raw.synthesised,
        is_relic: raw.is_relic,
        searing: raw.searing,
        tangled: raw.tangled,
        influences: raw.influences,
        sockets,
        links,
        socket_index: raw.socket_index,
        gem_colour: raw.gem_colour,
        is_support: raw.is_support,
        is_abyss_jewel: raw.is_abyss_jewel,
        gem_level,
        gem_quality,
        icon: raw.icon,
        tooltip,
        socketed_items,
    }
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

fn canonicalize_viscera_inventory_id(item: &CharacterItem) -> String {
    if item.inventory_id.eq_ignore_ascii_case("VisceraHead") {
        return "VisceraHead".to_string();
    }
    if item.inventory_id.eq_ignore_ascii_case("VisceraBody") {
        return "VisceraBody".to_string();
    }
    if item.inventory_id.eq_ignore_ascii_case("VisceraArm") {
        return "VisceraArm".to_string();
    }
    if item.inventory_id.eq_ignore_ascii_case("VisceraLeg") {
        return "VisceraLeg".to_string();
    }
    for prop_line in &item.tooltip.properties {
        let pl = prop_line.trim().to_ascii_lowercase();
        if pl == "head" {
            return "VisceraHead".to_string();
        }
        if pl == "torso" || pl == "body" {
            return "VisceraBody".to_string();
        }
        if pl == "upper limb" || pl == "arm" {
            return "VisceraArm".to_string();
        }
        if pl == "lower limb" || pl == "leg" {
            return "VisceraLeg".to_string();
        }
    }
    if !item.inventory_id.trim().is_empty() {
        item.inventory_id.clone()
    } else {
        "Viscera".to_string()
    }
}

fn is_equipped_viscera_raw(raw: &RawPoeItem) -> bool {
    if is_viscera_inventory_slot(&raw.inventory_id) {
        return true;
    }
    raw.frame_type == 15
        && !raw.inventory_id.eq_ignore_ascii_case("MainInventory")
        && !raw.inventory_id.to_ascii_lowercase().starts_with("stash")
}

fn merge_equipped_viscera(dest: &mut Vec<CharacterItem>, incoming: Vec<CharacterItem>) {
    for mut item in incoming {
        item.inventory_id = canonicalize_viscera_inventory_id(&item);
        let dup = if !item.id.trim().is_empty() {
            dest.iter().any(|existing| existing.id == item.id)
        } else {
            dest.iter().any(|existing| {
                existing.inventory_id.eq_ignore_ascii_case(&item.inventory_id)
                    && existing.name.eq_ignore_ascii_case(&item.name)
            })
        };
        if !dup {
            dest.push(item);
        }
    }
    dest.sort_by(|a, b| {
        viscera_slot_order(&a.inventory_id)
            .cmp(&viscera_slot_order(&b.inventory_id))
            .then_with(|| a.name.cmp(&b.name))
    });
}

fn is_equipped_inventory_slot(inventory_id: &str) -> bool {
    matches!(
        inventory_id,
        "Weapon"
            | "Offhand"
            | "Weapon2"
            | "Offhand2"
            | "Helm"
            | "BodyArmour"
            | "Gloves"
            | "Boots"
            | "Belt"
            | "Amulet"
            | "Ring"
            | "Ring2"
            | "Ring3"
            | "Trinket"
            | "Flask"
    )
}

pub fn parse_character_items_response(
    body: &str,
    fallback_character: &str,
) -> Result<CharacterGearSnapshot> {
    let root: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("Invalid get-items JSON: {}", truncate_preview(body, 140)))?;
    check_ggg_error(&root, "get-items")?;

    let char_obj = root.get("character").and_then(|v| v.as_object());
    let character_name = char_obj
        .and_then(|c| c.get("name"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_character)
        .to_string();
    let league = char_obj
        .and_then(|c| c.get("league"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let class = char_obj
        .and_then(|c| c.get("class"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let level = char_obj
        .and_then(|c| c.get("level"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;

    let mut equipped: Vec<CharacterItem> = Vec::new();
    let mut viscera: Vec<CharacterItem> = Vec::new();
    if let Some(arr) = root.get("items").and_then(|v| v.as_array()) {
        for raw in arr.iter().filter_map(parse_raw_item) {
            if is_equipped_inventory_slot(&raw.inventory_id) {
                equipped.push(raw_to_character_item(raw));
            } else if is_equipped_viscera_raw(&raw) {
                viscera.push(raw_to_character_item(raw));
            }
        }
    }
    for wick_arr in [
        root.get("wickerman").and_then(|v| v.as_array()),
        root.get("character")
            .and_then(|c| c.get("wickerman"))
            .and_then(|v| v.as_array()),
    ]
    .into_iter()
    .flatten()
    {
        let extra: Vec<CharacterItem> = wick_arr
            .iter()
            .filter_map(parse_raw_item)
            .map(raw_to_character_item)
            .collect();
        merge_equipped_viscera(&mut viscera, extra);
    }
    let initial_viscera = std::mem::take(&mut viscera);
    merge_equipped_viscera(&mut viscera, initial_viscera);

    Ok(CharacterGearSnapshot {
        character_name,
        league,
        class,
        level,
        fetched_at: chrono::Utc::now(),
        equipped,
        passive_jewels: Vec::new(),
        viscera,
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    })
}

/// Parsed output of GGG `character-window/get-passive-skills`.
#[derive(Debug, Clone, Default)]
pub struct PassiveSkillsParsed {
    pub jewels: Vec<CharacterItem>,
    pub viscera: Vec<CharacterItem>,
    pub global_mods: Vec<String>,
    /// True when `The Unseen Hand` (Nameless Bloodline Ascendancy node `43902`, `+1 Ring Slot`) is allocated.
    pub has_third_ring_slot: bool,
}

/// Parses GGG `character-window/get-passive-skills` JSON into socketed passive-tree jewels,
/// global gem-level/quality modifier lines, and Bloodline Ascendancy slot unlocks (`The Unseen Hand`).
pub fn parse_passive_skills_response(body: &str) -> Result<PassiveSkillsParsed> {
    let root: serde_json::Value = serde_json::from_str(body).with_context(|| {
        format!(
            "Invalid get-passive-skills JSON: {}",
            truncate_preview(body, 140)
        )
    })?;
    check_ggg_error(&root, "get-passive-skills")?;

    let mut jewels: Vec<CharacterItem> = Vec::new();
    let mut viscera: Vec<CharacterItem> = Vec::new();
    if let Some(arr) = root.get("items").and_then(|v| v.as_array()) {
        for raw in arr.iter().filter_map(parse_raw_item) {
            if is_equipped_viscera_raw(&raw) {
                viscera.push(raw_to_character_item(raw));
            } else {
                jewels.push(raw_to_character_item(raw));
            }
        }
    }
    if let Some(wick_arr) = root.get("wickerman").and_then(|v| v.as_array()) {
        let extra: Vec<CharacterItem> = wick_arr
            .iter()
            .filter_map(parse_raw_item)
            .map(raw_to_character_item)
            .collect();
        merge_equipped_viscera(&mut viscera, extra);
    }
    let initial_viscera = std::mem::take(&mut viscera);
    merge_equipped_viscera(&mut viscera, initial_viscera);

    // Organize cleanly: Cluster Jewels -> Unique Jewels -> Rare -> Magic -> socket index
    jewels.sort_by(|a, b| {
        let rank = |item: &CharacterItem| -> u8 {
            if item.base_type.contains("Cluster Jewel") {
                0
            } else if matches!(item.frame_type, 3 | 9 | 10) {
                1
            } else if item.frame_type == 2 {
                2
            } else {
                3
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.x.cmp(&b.x))
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut allocated_hashes: std::collections::HashSet<u64> = std::collections::HashSet::new();
    for key in ["hashes", "hashes_ex"] {
        if let Some(arr) = root.get(key).and_then(|v| v.as_array()) {
            for h in arr {
                if let Some(n) = h.as_u64() {
                    allocated_hashes.insert(n);
                }
            }
        }
    }

    let mut passive_global_mods: Vec<String> = Vec::new();
    // Official GGG `grindinggear/skilltree-export` passive nodes granting global gem levels:
    for &nid in &allocated_hashes {
        match nid {
            28034 => passive_global_mods.push("+2 to Level of all Link Skill Gems".to_string()),
            34591 => passive_global_mods.push("+2 to Level of all Curse Skill Gems".to_string()),
            6344 => passive_global_mods.push(
                "+2 to Level of all Lightning Skill Gems if at least 4 Foulborn Unique Items are Equipped"
                    .to_string(),
            ),
            48711 => passive_global_mods.push(
                "+2 to Level of all Cold Skill Gems if at least 4 Foulborn Unique Items are Equipped"
                    .to_string(),
            ),
            _ => {}
        }
    }

    // Allocated Mastery Effects (`{"nodeHash": effectId}` or array of effect IDs):
    let mut push_mastery_effect = |effect_id: u64| match effect_id {
        38814 => passive_global_mods.push("+1 to Level of all Cold Skill Gems".to_string()),
        59574 => passive_global_mods.push("+1 to Level of all Chaos Skill Gems".to_string()),
        38070 => passive_global_mods.push("+3 to Level of all Critical Support Gems".to_string()),
        _ => {}
    };
    if let Some(me) = root.get("mastery_effects") {
        if let Some(map) = me.as_object() {
            for val in map.values() {
                if let Some(eff) = val.as_u64() {
                    push_mastery_effect(eff);
                }
            }
        } else if let Some(arr) = me.as_array() {
            for entry in arr {
                if let Some(eff) = entry.as_u64() {
                    push_mastery_effect(eff);
                } else if let Some(pair) = entry.as_array() {
                    if let Some(eff) = pair.get(1).and_then(|v| v.as_u64()) {
                        push_mastery_effect(eff);
                    }
                }
            }
        }
    }

    // Dynamic node overrides (`skill_overrides`, e.g., Runegraft of Gemcraft & Tattoos):
    if let Some(overrides) = root.get("skill_overrides").and_then(|v| v.as_object()) {
        for (node_key, ov) in overrides {
            let is_active = allocated_hashes.is_empty()
                || node_key
                    .parse::<u64>()
                    .map(|nid| allocated_hashes.contains(&nid))
                    .unwrap_or(true);
            if !is_active {
                continue;
            }
            if let Some(stats) = ov.get("stats").and_then(|v| v.as_array()) {
                for st in stats {
                    if let Some(s) = st.as_str() {
                        let clean = strip_poe_markup(s);
                        if !clean.is_empty() {
                            passive_global_mods.push(clean);
                        }
                    }
                }
            }
        }
    }

    // Official GGG `grindinggear/skilltree-export` Bloodline Ascendancy node `43902`:
    // `The Unseen Hand` (`KingInTheMists` / Nameless Bloodline) -> `+1 Ring Slot`.
    let has_third_ring_slot = allocated_hashes.contains(&43902);

    Ok(PassiveSkillsParsed {
        jewels,
        viscera,
        global_mods: passive_global_mods,
        has_third_ring_slot,
    })
}

#[cfg(test)]
pub fn parse_passive_jewels_response(body: &str) -> Result<Vec<CharacterItem>> {
    parse_passive_skills_response(body).map(|p| p.jewels)
}

fn normalize_raw_item(raw: RawPoeItem, source_tab: String) -> NormalizedItem {
    let clean_name = strip_loc_tags(&raw.name);
    let clean_type = strip_loc_tags(&raw.type_line);
    let clean_base = if !raw.base_type.trim().is_empty() {
        strip_loc_tags(&raw.base_type)
    } else {
        clean_type.clone()
    };

    let display_name = if !clean_name.is_empty() {
        clean_name
    } else if !clean_type.is_empty() {
        clean_type.clone()
    } else {
        clean_base.clone()
    };

    let links = max_socket_links(&raw.sockets);
    let (gem_level, gem_quality, mut map_tier) = extract_properties(&raw.properties);
    let flask_count_hint = extract_mageblood_flask_count(&raw.explicit_mods);
    if map_tier.is_none() {
        map_tier = extract_tier_from_name(&clean_base).or_else(|| extract_tier_from_name(&clean_type));
    }
    let looks_like_map = map_tier.is_some()
        || clean_base.ends_with(" Map")
        || clean_type.ends_with(" Map")
        || clean_base.starts_with("Map (Tier ")
        || clean_base.starts_with("Blighted ")
        || clean_base.starts_with("Blight-ravaged ");
    let map_hint = if looks_like_map {
        extract_map_hint(&raw, &clean_base, &clean_type, map_tier)
    } else {
        None
    };

    // Normalize Vaal Transfigured Skill Gem names (`"Vaal Cold Snap (Cold Snap of Power)"`)
    // and Rare/Magic map display names so Stash valuation, grouping, and `poe.ninja` lookups
    // stay 100% consistent with Character gem canonical naming.
    let tooltip = build_item_tooltip_data(&raw);
    let display_name = if raw.frame_type == 4 {
        resolve_gem_display_title(
            &tooltip.display_title_override,
            &tooltip.hybrid_title,
            &[display_name.as_str()],
        )
    } else if looks_like_map
        && matches!(raw.frame_type, 0..=2)
        && map_hint.as_deref() != Some("Valdo")
    {
        canonical_map_display_name(&clean_base, map_hint.as_deref(), map_tier, &display_name)
    } else {
        display_name
    };

    NormalizedItem {
        id: raw.id,
        display_name,
        base_type: clean_base,
        stack_size: raw.stack_size.unwrap_or(1).max(1),
        frame_type: raw.frame_type,
        ilvl: raw.ilvl,
        corrupted: raw.corrupted,
        identified: raw.identified,
        links,
        gem_level,
        gem_quality,
        map_tier,
        map_hint,
        flask_count_hint,
        inventory_id: raw.inventory_id,
        source_tab,
        tab_id: String::new(),
        icon: raw.icon,
        tooltip,
    }
}

/// Strips GGG rich-text markup tags (`<uniqueitem>{Headhunter}`, `<size:26>{<default>{Corrupted}}`,
/// `<<set:MS>>`) while keeping clean readable inner text.
/// Strips GGG's markup syntax from item strings:
/// - `<<set:MS>>` localization prefixes
/// - `<tag>` formatting wrappers and `{...}` braces
/// - PoE 3.26+/3.29 hyperlinked keyword/skill/notable/keystone tags:
///   - `[internal_id|Display Text]` -> `Display Text` (e.g.
///     `[affliction_notable_blanketed_snow|Blanketed Snow]`,
///     `[AspectOfTheSpider::30|Aspect of the Spider]`,
///     `[KeystoneColdPurist|Bitter Frost]`)
///   - `[Keyword]` -> `Keyword` (e.g. `[Unnerve]`, `[Cold Exposure]`)
fn strip_poe_markup_keep_edges(input: &str) -> String {
    let mut base = input;
    while let Some(rest) = base.strip_prefix("<<") {
        if let Some(end) = rest.find(">>") {
            base = &rest[end + 2..];
        } else {
            break;
        }
    }
    let mut no_angle = String::with_capacity(base.len());
    let mut chars = base.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            // Skip tag up to matching `>`
            let mut found_end = false;
            for nc in chars.by_ref() {
                if nc == '>' {
                    found_end = true;
                    break;
                }
            }
            if !found_end {
                break;
            }
        } else if c == '{' || c == '}' {
            continue;
        } else {
            no_angle.push(c);
        }
    }

    // Resolve `[internal_id|Display Text]` and `[Keyword]` highlightable tooltip tokens
    let mut out = String::with_capacity(no_angle.len());
    let mut rest = no_angle.as_str();
    while let Some(open_idx) = rest.find('[') {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 1..];
        if let Some(close_rel) = after_open.find(']') {
            let inner = &after_open[..close_rel];
            let display = match inner.rfind('|') {
                Some(pipe_idx) => &inner[pipe_idx + 1..],
                None => inner,
            };
            out.push_str(display);
            rest = &after_open[close_rel + 1..];
        } else {
            // Unclosed `[` — preserve literally rather than dropping trailing text
            out.push('[');
            rest = after_open;
        }
    }
    out.push_str(rest);
    out.replace('\r', "")
}

pub fn strip_poe_markup(input: &str) -> String {
    strip_poe_markup_keep_edges(input).trim().to_string()
}

fn value_type_to_style(val_type: u64) -> TooltipSpanStyle {
    match val_type {
        1 => TooltipSpanStyle::Augmented,
        2 => TooltipSpanStyle::Unmet,
        4 => TooltipSpanStyle::Fire,
        5 => TooltipSpanStyle::Cold,
        6 => TooltipSpanStyle::Lightning,
        7 => TooltipSpanStyle::Chaos,
        _ => TooltipSpanStyle::Default,
    }
}

pub fn styled_line_to_plain(spans: &[TooltipSpan]) -> String {
    let mut s = String::new();
    for sp in spans {
        s.push_str(&sp.text);
    }
    s.trim().to_string()
}

fn push_span(spans: &mut Vec<TooltipSpan>, text: String, style: TooltipSpanStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.style == style {
            last.text.push_str(&text);
            return;
        }
    }
    spans.push(TooltipSpan { text, style });
}

fn trim_styled_line_edges(spans: &mut Vec<TooltipSpan>) {
    while let Some(first) = spans.first_mut() {
        let trimmed = first.text.trim_start().to_string();
        if trimmed.is_empty() {
            spans.remove(0);
        } else {
            first.text = trimmed;
            break;
        }
    }
    while let Some(last) = spans.last_mut() {
        let trimmed = last.text.trim_end().to_string();
        if trimmed.is_empty() {
            spans.pop();
        } else {
            last.text = trimmed;
            break;
        }
    }
}

fn push_value_with_unit_split(
    spans: &mut Vec<TooltipSpan>,
    prop_name: &str,
    val_text: String,
    style: TooltipSpanStyle,
) {
    // In-game PoE renders `Weapon Range: 1.3 metres` with `1.3` white and ` metres` muted gray.
    if prop_name.eq_ignore_ascii_case("Weapon Range") {
        for unit in [" metres", " metre"] {
            if let Some(num) = val_text.strip_suffix(unit) {
                if !num.is_empty() {
                    push_span(spans, num.to_string(), style);
                    push_span(spans, unit.to_string(), TooltipSpanStyle::Label);
                    return;
                }
            }
        }
    }
    push_span(spans, val_text, style);
}

fn format_raw_property_styled(prop: &RawProperty) -> Option<StyledTooltipLine> {
    let vals: Vec<(String, TooltipSpanStyle)> = prop
        .values
        .iter()
        .filter_map(|v| {
            let arr = v.as_array()?;
            let text = arr.first()?.as_str().map(strip_poe_markup)?;
            if text.is_empty() {
                return None;
            }
            let style = arr
                .get(1)
                .and_then(|x| x.as_u64())
                .map(value_type_to_style)
                .unwrap_or(TooltipSpanStyle::Default);
            Some((text, style))
        })
        .collect();
    let raw_name = strip_loc_tags(&prop.name);
    let clean_suffix = strip_poe_markup(&prop.suffix);
    if raw_name.trim().is_empty() && vals.is_empty() {
        return None;
    }

    let mut spans: Vec<TooltipSpan> = Vec::new();
    if prop.display_mode == 3 || raw_name.contains("{0}") {
        // Template substitution: preserve literal spaces around `{0}`, `{1}`, ...
        let mut cursor = raw_name.as_str();
        while let Some(open) = cursor.find('{') {
            let before = &cursor[..open];
            let after_open = &cursor[open + 1..];
            if let Some(close) = after_open.find('}') {
                let idx_str = &after_open[..close];
                if let Ok(idx) = idx_str.parse::<usize>() {
                    if let Some((vtxt, vstyle)) = vals.get(idx) {
                        if !before.is_empty() {
                            push_span(
                                &mut spans,
                                strip_poe_markup_keep_edges(before),
                                TooltipSpanStyle::Label,
                            );
                        }
                        push_span(&mut spans, vtxt.clone(), *vstyle);
                        cursor = &after_open[close + 1..];
                        continue;
                    }
                }
            }
            // Non-placeholder brace -> strip cleanly
            if !before.is_empty() {
                push_span(
                    &mut spans,
                    strip_poe_markup_keep_edges(before),
                    TooltipSpanStyle::Label,
                );
            }
            cursor = after_open;
        }
        if !cursor.is_empty() {
            push_span(
                &mut spans,
                strip_poe_markup_keep_edges(cursor),
                TooltipSpanStyle::Label,
            );
        }
        if !clean_suffix.is_empty() {
            push_span(
                &mut spans,
                format!(" {clean_suffix}"),
                TooltipSpanStyle::Label,
            );
        }
        trim_styled_line_edges(&mut spans);
        return (!spans.is_empty()).then_some(spans);
    }

    let name = strip_poe_markup(&raw_name);
    if vals.is_empty() {
        push_span(&mut spans, name, TooltipSpanStyle::Label);
        if !clean_suffix.is_empty() {
            push_span(
                &mut spans,
                format!(" {clean_suffix}"),
                TooltipSpanStyle::Label,
            );
        }
        trim_styled_line_edges(&mut spans);
        return (!spans.is_empty()).then_some(spans);
    }

    if prop.display_mode == 1 {
        for (i, (vtxt, vstyle)) in vals.into_iter().enumerate() {
            if i > 0 {
                push_span(&mut spans, ", ".to_string(), TooltipSpanStyle::Label);
            }
            push_span(&mut spans, vtxt, vstyle);
        }
        if !name.is_empty() {
            push_span(&mut spans, format!(" {name}"), TooltipSpanStyle::Label);
        }
        if !clean_suffix.is_empty() {
            push_span(
                &mut spans,
                format!(" {clean_suffix}"),
                TooltipSpanStyle::Label,
            );
        }
        trim_styled_line_edges(&mut spans);
        return (!spans.is_empty()).then_some(spans);
    }

    if !name.is_empty() {
        push_span(&mut spans, format!("{name}: "), TooltipSpanStyle::Label);
    }
    for (i, (vtxt, vstyle)) in vals.into_iter().enumerate() {
        if i > 0 {
            push_span(&mut spans, ", ".to_string(), TooltipSpanStyle::Label);
        }
        push_value_with_unit_split(&mut spans, &name, vtxt, vstyle);
    }
    if !clean_suffix.is_empty() {
        push_span(
            &mut spans,
            format!(" {clean_suffix}"),
            TooltipSpanStyle::Label,
        );
    }
    trim_styled_line_edges(&mut spans);
    (!spans.is_empty()).then_some(spans)
}

/// Converts a plain-text property line (for Goals or legacy cached SQLite stash rows lacking
/// `styled_properties`) into authentic PoE multi-colour label/value spans.
pub fn style_plain_property_line(raw: &str) -> StyledTooltipLine {
    let line = strip_poe_markup(raw);
    if line.is_empty() {
        return Vec::new();
    }
    let lower = line.to_ascii_lowercase();
    if line.starts_with('+') && lower.contains(" from ") {
        return vec![TooltipSpan {
            text: line,
            style: TooltipSpanStyle::Augmented,
        }];
    }
    if lower.contains(" levels from gem") || lower.contains(" level from gem") {
        return vec![TooltipSpan {
            text: line,
            style: TooltipSpanStyle::Default,
        }];
    }
    if let Some((lhs, rhs)) = line.split_once(':') {
        let lhs_trim = lhs.trim();
        let rhs_trim = rhs.trim();
        if rhs_trim.is_empty() {
            return vec![TooltipSpan {
                text: line,
                style: TooltipSpanStyle::Label,
            }];
        }
        let lhs_l = lhs_trim.to_ascii_lowercase();
        let val_style = if (lhs_l == "quality"
            || lhs_l.starts_with("quality ")
            || matches!(
                lhs_l.as_str(),
                "item quantity"
                    | "item rarity"
                    | "monster pack size"
                    | "more maps"
                    | "more scarabs"
                    | "more currency"
                    | "more divination cards"
            ))
            && rhs_trim.starts_with('+')
        {
            TooltipSpanStyle::Augmented
        } else {
            TooltipSpanStyle::Default
        };
        let mut spans = Vec::new();
        push_span(&mut spans, format!("{lhs_trim}: "), TooltipSpanStyle::Label);
        push_value_with_unit_split(&mut spans, lhs_trim, rhs_trim.to_string(), val_style);
        return spans;
    }
    // Template-style lines such as `Lasts 6.00 Seconds` or `Can Store 2 Uses`
    if lower.starts_with("lasts ")
        || lower.starts_with("can store ")
        || lower.starts_with("recovers ")
        || lower.starts_with("consumes ")
        || lower.starts_with("gem level ")
    {
        return style_numbers_in_label(&line, true);
    }
    vec![TooltipSpan {
        text: line,
        style: TooltipSpanStyle::Label,
    }]
}

/// Converts a plain-text requirement line (e.g. `Requires Level 84, 114 Str (gem), 224 Int`)
/// into muted gray labels with crisp white requirement numbers.
pub fn style_plain_requirement_line(raw: &str) -> StyledTooltipLine {
    let line = strip_poe_markup(raw);
    if line.is_empty() {
        return Vec::new();
    }
    style_numbers_in_label(&line, false)
}

fn style_numbers_in_label(line: &str, highlight_plus_pct: bool) -> StyledTooltipLine {
    let mut spans: Vec<TooltipSpan> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_signed_num = (bytes[i] == b'+' || bytes[i] == b'-')
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit();
        let is_num = bytes[i].is_ascii_digit() || is_signed_num;
        if is_num {
            let start = i;
            if bytes[i] == b'+' || bytes[i] == b'-' {
                i += 1;
            }
            while i < bytes.len()
                && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b'%')
            {
                i += 1;
            }
            let tok = &line[start..i];
            let style = if highlight_plus_pct && tok.starts_with('+') && tok.ends_with('%') {
                TooltipSpanStyle::Augmented
            } else {
                TooltipSpanStyle::Default
            };
            push_span(&mut spans, tok.to_string(), style);
        } else {
            let start = i;
            i += line[i..].chars().next().map_or(1, char::len_utf8);
            while i < bytes.len() {
                let next_signed = (bytes[i] == b'+' || bytes[i] == b'-')
                    && i + 1 < bytes.len()
                    && bytes[i + 1].is_ascii_digit();
                if bytes[i].is_ascii_digit() || next_signed {
                    break;
                }
                i += line[i..].chars().next().map_or(1, char::len_utf8);
            }
            push_span(&mut spans, line[start..i].to_string(), TooltipSpanStyle::Label);
        }
    }
    spans
}

fn build_item_tooltip_data(raw: &RawPoeItem) -> ItemTooltipData {
    let styled_properties: Vec<StyledTooltipLine> = raw
        .properties
        .iter()
        .filter_map(format_raw_property_styled)
        .collect();
    let properties: Vec<String> = styled_properties
        .iter()
        .map(|line| styled_line_to_plain(line))
        .collect();

    let mut req_spans: StyledTooltipLine = Vec::new();
    for req in &raw.requirements {
        let Some((val_txt, val_style)) = req.values.first().and_then(|v| {
            let arr = v.as_array()?;
            let text = arr.first()?.as_str().map(strip_poe_markup)?;
            if text.is_empty() {
                return None;
            }
            let style = arr
                .get(1)
                .and_then(|x| x.as_u64())
                .map(value_type_to_style)
                .unwrap_or(TooltipSpanStyle::Default);
            Some((text, style))
        }) else {
            continue;
        };
        let rname = strip_poe_markup(&req.name);
        let suffix = strip_poe_markup(&req.suffix);
        if req_spans.is_empty() {
            push_span(&mut req_spans, "Requires ".to_string(), TooltipSpanStyle::Label);
        } else {
            push_span(&mut req_spans, ", ".to_string(), TooltipSpanStyle::Label);
        }
        if rname.eq_ignore_ascii_case("Level") {
            push_span(&mut req_spans, "Level ".to_string(), TooltipSpanStyle::Label);
            push_span(&mut req_spans, val_txt, val_style);
        } else {
            push_span(&mut req_spans, val_txt, val_style);
            if !rname.is_empty() {
                push_span(&mut req_spans, format!(" {rname}"), TooltipSpanStyle::Label);
            }
        }
        if !suffix.is_empty() {
            push_span(&mut req_spans, format!(" {suffix}"), TooltipSpanStyle::Label);
        }
    }
    let (requirements, styled_requirements) = if req_spans.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let plain = styled_line_to_plain(&req_spans);
        (vec![plain], vec![req_spans])
    };

    let clean_vec = |v: &[String]| -> Vec<String> {
        v.iter()
            .flat_map(|s| s.split('\n'))
            .map(strip_poe_markup)
            .filter(|s| !s.is_empty())
            .collect()
    };

    let sec_descr_text = strip_poe_markup(&raw.sec_descr_text);
    let descr_text = strip_poe_markup(&raw.descr_text);
    let card_art = if !raw.art_filename.is_empty() {
        format!(
            "https://web.poecdn.com/image/divination-card/{}.png",
            raw.art_filename
        )
    } else {
        String::new()
    };

    let mut implicit_mods = clean_vec(&raw.implicit_mods);
    if !raw.utility_mods.is_empty() {
        implicit_mods.extend(clean_vec(&raw.utility_mods));
    }
    let mut explicit_mods = clean_vec(&raw.explicit_mods);
    if !raw.mutated_mods.is_empty() {
        if raw.frame_type == 15 && implicit_mods.is_empty() {
            implicit_mods.extend(clean_vec(&raw.mutated_mods));
        } else {
            explicit_mods.extend(clean_vec(&raw.mutated_mods));
        }
    }

    let card_reward_raw: Vec<String> = if raw.frame_type == 6 {
        raw.explicit_mods
            .iter()
            .flat_map(|s| s.split('\n'))
            .map(|s| s.replace('\r', "").trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        Vec::new()
    };

    let styled_hybrid_properties: Vec<StyledTooltipLine> = raw
        .hybrid_properties
        .iter()
        .filter_map(format_raw_property_styled)
        .collect();
    let hybrid_properties: Vec<String> = styled_hybrid_properties
        .iter()
        .map(|line| styled_line_to_plain(line))
        .collect();

    // GGG Vaal Hybrid Gems (e.g. `Cold Snap of Power` + `Vaal Cold Snap`):
    // When `hybrid.isVaalGem` is true and `hybrid.properties` holds the Vaal skill (`Souls Per Use`),
    // the top properties/mods belong to `hybrid.baseTypeName` and the secondary Vaal block belongs
    // to `typeLine`, matching in-game tooltip headers.
    let mut display_title_override = String::new();
    let mut hybrid_title = strip_poe_markup(&raw.hybrid_title);
    let clean_type_line = strip_poe_markup(&raw.type_line);
    let hybrid_has_souls = hybrid_properties.iter().any(|p| {
        let l = p.to_ascii_lowercase();
        l.starts_with("souls per use") || l.starts_with("soul gain prevention")
    });
    if raw.hybrid_is_vaal
        && hybrid_has_souls
        && !hybrid_title.is_empty()
        && !clean_type_line.is_empty()
        && !hybrid_title.eq_ignore_ascii_case(&clean_type_line)
    {
        display_title_override = std::mem::replace(&mut hybrid_title, clean_type_line);
    }

    ItemTooltipData {
        properties,
        styled_properties,
        requirements,
        styled_requirements,
        sec_descr_text,
        enchant_mods: clean_vec(&raw.enchant_mods),
        implicit_mods,
        utility_mods: clean_vec(&raw.utility_mods),
        fractured_mods: clean_vec(&raw.fractured_mods),
        explicit_mods,
        crafted_mods: clean_vec(&raw.crafted_mods),
        veiled_mods: clean_vec(&raw.veiled_mods),
        crucible_mods: clean_vec(&raw.crucible_mods),
        mod_meta: raw.mod_meta.clone(),
        display_title_override,
        hybrid_title,
        hybrid_properties,
        styled_hybrid_properties,
        hybrid_sec_descr: strip_poe_markup(&raw.hybrid_sec_descr),
        hybrid_explicit_mods: clean_vec(&raw.hybrid_explicit_mods),
        flavour_text: clean_vec(&raw.flavour_text),
        descr_text,
        card_art,
        card_reward_raw,
        twice_corrupted: raw.twice_corrupted,
        is_foulborn: raw.foulborn,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GemModScope {
    Socketed,
    Global,
    Supported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GemTargetKind {
    Any,
    ActiveSkill,
    Support,
}

struct ParsedGemTargetSpec {
    target: GemTargetKind,
    tag_clauses: Vec<Vec<String>>,
    exclude_exceptional: bool,
    exclude_vaal: bool,
    exclude_channelling: bool,
    exclude_curse: bool,
}

#[derive(Debug, Clone)]
struct ParsedGemMod {
    scope: GemModScope,
    target: GemTargetKind,
    amount: i32,
    is_quality: bool,
    /// Disjunctive normal form: outer Vec is OR clauses, inner Vec is AND tag tokens.
    tag_clauses: Vec<Vec<String>>,
    required_socket_colour: Option<char>,
    exclude_exceptional: bool,
    exclude_vaal: bool,
    exclude_channelling: bool,
    exclude_curse: bool,
    requires_4_foulborn_uniques: bool,
}

fn normalize_colour_char(raw: &str) -> Option<char> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "S" | "R" | "RED" | "STRENGTH" => Some('R'),
        "D" | "G" | "GREEN" | "DEXTERITY" => Some('G'),
        "I" | "B" | "BLUE" | "INTELLIGENCE" => Some('B'),
        "W" | "WHITE" => Some('W'),
        _ => None,
    }
}

fn resolve_gem_colour_char(gem: &CharacterItem) -> Option<char> {
    if let Some(c) = normalize_colour_char(&gem.gem_colour) {
        return Some(c);
    }
    let req_str = gem.tooltip.requirements.join(" ");
    let parse_attr = |tag: &str| -> u32 {
        req_str
            .split(|c: char| !c.is_ascii_alphanumeric())
            .collect::<Vec<_>>()
            .windows(2)
            .find_map(|w| {
                if w[1].eq_ignore_ascii_case(tag) {
                    w[0].parse::<u32>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0)
    };
    let s = parse_attr("Str");
    let d = parse_attr("Dex");
    let i = parse_attr("Int");
    if s > 0 || d > 0 || i > 0 {
        if s >= d && s >= i {
            return Some('R');
        } else if d >= s && d >= i {
            return Some('G');
        } else {
            return Some('B');
        }
    }
    None
}

fn extract_gem_tags(gem: &CharacterItem) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(first) = gem.tooltip.properties.first() {
        if !first.contains(':') {
            for part in first.split(',') {
                let t = part.trim().to_ascii_lowercase();
                if !t.is_empty() && !tags.contains(&t) {
                    tags.push(t);
                }
            }
        }
    }
    if gem.is_support && !tags.iter().any(|t| t == "support") {
        tags.push("support".to_string());
    }
    if (gem.name.starts_with("Vaal ")
        || gem.type_line.starts_with("Vaal ")
        || gem.tooltip.hybrid_title.starts_with("Vaal "))
        && !tags.iter().any(|t| t == "vaal")
    {
        tags.push("vaal".to_string());
    }
    tags
}

fn is_exceptional_support_gem(gem: &CharacterItem, gem_tags: &[String]) -> bool {
    if gem_tags.iter().any(|t| t == "exceptional") {
        return true;
    }
    let l = if !gem.base_type.is_empty() {
        gem.base_type.to_ascii_lowercase()
    } else {
        gem.name.to_ascii_lowercase()
    };
    l.contains("empower support")
        || l.contains("enhance support")
        || l.contains("enlighten support")
}

fn extract_gem_base_level_and_max(gem: &CharacterItem) -> (u8, bool) {
    for prop in &gem.tooltip.properties {
        let l = prop.to_ascii_lowercase();
        if let Some(rhs) = l.strip_prefix("level:") {
            let trimmed = rhs.trim();
            let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(lv) = digits.parse::<u8>() {
                return (lv, trimmed.contains("(max)"));
            }
        }
    }
    (gem.gem_level.unwrap_or(1), false)
}

fn parse_signed_int_prefix(s: &str) -> Option<(i32, &str)> {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    if bytes[0] == b'+' || bytes[0] == b'-' {
        i = 1;
    }
    let start_digits = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start_digits {
        return None;
    }
    let val = s[..i].parse::<i32>().ok()?;
    Some((val, &s[i..]))
}

fn parse_gem_target_spec(spec_raw: &str) -> Option<ParsedGemTargetSpec> {
    let spec = spec_raw.trim().trim_end_matches('.');
    let (mut target, tag_part) = if let Some(p) = spec
        .strip_suffix(" active skill gems")
        .or_else(|| spec.strip_suffix(" active skill gem"))
        .or_else(|| spec.strip_suffix(" skill gems"))
        .or_else(|| spec.strip_suffix(" skill gem"))
    {
        (GemTargetKind::ActiveSkill, p.trim())
    } else if spec == "active skill gems" || spec == "skill gems" {
        (GemTargetKind::ActiveSkill, "")
    } else if let Some(p) = spec
        .strip_suffix(" support gems")
        .or_else(|| spec.strip_suffix(" support gem"))
    {
        (GemTargetKind::Support, p.trim())
    } else if spec == "support gems" {
        (GemTargetKind::Support, "")
    } else if let Some(p) = spec
        .strip_suffix(" gems")
        .or_else(|| spec.strip_suffix(" gem"))
    {
        (GemTargetKind::Any, p.trim())
    } else if spec == "gems" {
        (GemTargetKind::Any, "")
    } else {
        return None;
    };

    let normalized = tag_part.replace("area of effect", "aoe");
    let mut exclude_exceptional = false;
    let mut exclude_vaal = false;
    let mut exclude_channelling = false;
    let mut exclude_curse = false;

    let mut clauses: Vec<Vec<String>> = Vec::new();
    if !normalized.trim().is_empty() {
        for or_clause in normalized.split(" or ") {
            let mut and_tags: Vec<String> = Vec::new();
            for raw_tok in or_clause.split_whitespace() {
                let tok = raw_tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
                match tok {
                    "" | "all" => {}
                    "non-exceptional" => exclude_exceptional = true,
                    "non-vaal" => exclude_vaal = true,
                    "non-channelling" | "non-channeling" => exclude_channelling = true,
                    "non-curse" => exclude_curse = true,
                    "active" => target = GemTargetKind::ActiveSkill,
                    other => and_tags.push(other.to_string()),
                }
            }
            if !and_tags.is_empty() {
                clauses.push(and_tags);
            }
        }
    }

    Some(ParsedGemTargetSpec {
        target,
        tag_clauses: clauses,
        exclude_exceptional,
        exclude_vaal,
        exclude_channelling,
        exclude_curse,
    })
}

fn parse_gem_mod_line(raw_line: &str) -> Option<ParsedGemMod> {
    let clean = strip_poe_markup(raw_line);
    let mut lower = clean.to_ascii_lowercase();
    if lower.contains(" per ") {
        return None;
    }

    let mut requires_4_foulborn_uniques = false;
    if let Some(stripped) =
        lower.strip_suffix(" if at least 4 foulborn unique items are equipped")
    {
        requires_4_foulborn_uniques = true;
        lower = stripped.trim().to_string();
    } else if lower.contains(" if ")
        || lower.contains(" while ")
        || lower.contains(" when ")
        || lower.contains(" recently")
    {
        return None;
    }

    // Pattern 1: Dialla's Malefaction (`Gems Socketed in Red Sockets have +2 to Level` /
    // `Gems Socketed in Green Sockets have +30% to Quality`)
    if let Some(rest) = lower.strip_prefix("gems socketed in ") {
        if let Some((col_word, after_sock)) = rest.split_once(" sockets have ") {
            let sock_col = normalize_colour_char(col_word)?;
            let (amount, after_num) = parse_signed_int_prefix(after_sock)?;
            let after_num = after_num.trim();
            if after_num == "to level" || after_num == "to level of gem" {
                return Some(ParsedGemMod {
                    scope: GemModScope::Socketed,
                    target: GemTargetKind::Any,
                    amount,
                    is_quality: false,
                    tag_clauses: Vec::new(),
                    required_socket_colour: Some(sock_col),
                    exclude_exceptional: false,
                    exclude_vaal: false,
                    exclude_channelling: false,
                    exclude_curse: false,
                    requires_4_foulborn_uniques,
                });
            }
            if after_num == "% to quality" || after_num == "% to quality of gem" {
                return Some(ParsedGemMod {
                    scope: GemModScope::Socketed,
                    target: GemTargetKind::Any,
                    amount,
                    is_quality: true,
                    tag_clauses: Vec::new(),
                    required_socket_colour: Some(sock_col),
                    exclude_exceptional: false,
                    exclude_vaal: false,
                    exclude_channelling: false,
                    exclude_curse: false,
                    requires_4_foulborn_uniques,
                });
            }
        }
        return None;
    }

    // Pattern 2: `Socketed <Spec> have +N to Level` / `Socketed <Spec> have +N% to Quality`
    if let Some(after_sock) = lower.strip_prefix("socketed ") {
        if let Some((spec_part, after_have)) = after_sock.split_once(" have ") {
            if let Some((amount, after_num)) = parse_signed_int_prefix(after_have) {
                let after_num = after_num.trim();
                let is_quality = if after_num == "to level" {
                    Some(false)
                } else if after_num == "% to quality" {
                    Some(true)
                } else {
                    None
                };
                if let Some(is_quality) = is_quality {
                    let parsed = parse_gem_target_spec(spec_part)?;
                    return Some(ParsedGemMod {
                        scope: GemModScope::Socketed,
                        target: parsed.target,
                        amount,
                        is_quality,
                        tag_clauses: parsed.tag_clauses,
                        required_socket_colour: None,
                        exclude_exceptional: parsed.exclude_exceptional,
                        exclude_vaal: parsed.exclude_vaal,
                        exclude_channelling: parsed.exclude_channelling,
                        exclude_curse: parsed.exclude_curse,
                        requires_4_foulborn_uniques,
                    });
                }
            }
        }
    }

    // Pattern 3: `+N to Level of <all|Socketed|Supported> <Spec>` or `+N% to Quality of <all|Socketed|Supported> <Spec>`
    let (amount, after_num) = parse_signed_int_prefix(&lower)?;
    let (is_quality, after_of) = if let Some(rest) = after_num.strip_prefix(" to level of ") {
        (false, rest)
    } else {
        let rest = after_num.strip_prefix("% to quality of ")?;
        (true, rest)
    };

    let (scope, spec_raw) = if let Some(rest) = after_of.strip_prefix("all ") {
        (GemModScope::Global, rest)
    } else if let Some(rest) = after_of.strip_prefix("socketed ") {
        (GemModScope::Socketed, rest)
    } else {
        let rest = after_of.strip_prefix("supported ")?;
        (GemModScope::Supported, rest)
    };

    let parsed = parse_gem_target_spec(spec_raw)?;
    Some(ParsedGemMod {
        scope,
        target: parsed.target,
        amount,
        is_quality,
        tag_clauses: parsed.tag_clauses,
        required_socket_colour: None,
        exclude_exceptional: parsed.exclude_exceptional,
        exclude_vaal: parsed.exclude_vaal,
        exclude_channelling: parsed.exclude_channelling,
        exclude_curse: parsed.exclude_curse,
        requires_4_foulborn_uniques,
    })
}

fn gem_matches_tag(gem: &CharacterItem, gem_tags: &[String], gem_col: Option<char>, tag: &str) -> bool {
    match tag {
        "elemental" => gem_tags
            .iter()
            .any(|t| matches!(t.as_str(), "elemental" | "fire" | "cold" | "lightning")),
        "strength" | "red" => gem_col == Some('R'),
        "dexterity" | "green" => gem_col == Some('G'),
        "intelligence" | "blue" => gem_col == Some('B'),
        "curse" => gem_tags
            .iter()
            .any(|t| matches!(t.as_str(), "curse" | "hex" | "mark")),
        "channelling" | "channeling" => gem_tags
            .iter()
            .any(|t| matches!(t.as_str(), "channelling" | "channeling")),
        "area" | "aoe" => gem_tags.iter().any(|t| t == "aoe"),
        "active" => !gem.is_support,
        "support" => gem.is_support,
        other => gem_tags.iter().any(|t| t == other),
    }
}

fn gem_matches_parsed_mod(
    m: &ParsedGemMod,
    gem: &CharacterItem,
    gem_tags: &[String],
    gem_col: Option<char>,
    is_exceptional: bool,
    host_socket_colour: Option<char>,
    foulborn_unique_count: usize,
) -> bool {
    if m.requires_4_foulborn_uniques && foulborn_unique_count < 4 {
        return false;
    }
    if let Some(req_col) = m.required_socket_colour {
        if host_socket_colour != Some(req_col) {
            return false;
        }
    }
    match m.target {
        GemTargetKind::Any => {}
        GemTargetKind::ActiveSkill => {
            if gem.is_support {
                return false;
            }
        }
        GemTargetKind::Support => {
            if !gem.is_support {
                return false;
            }
        }
    }
    if m.exclude_exceptional && is_exceptional {
        return false;
    }
    if m.exclude_vaal && gem_tags.iter().any(|t| t == "vaal") {
        return false;
    }
    if m.exclude_channelling
        && gem_tags
            .iter()
            .any(|t| matches!(t.as_str(), "channelling" | "channeling"))
    {
        return false;
    }
    if m.exclude_curse
        && gem_tags
            .iter()
            .any(|t| matches!(t.as_str(), "curse" | "hex" | "mark"))
    {
        return false;
    }
    if m.tag_clauses.is_empty() {
        return true;
    }
    m.tag_clauses.iter().any(|and_clause| {
        and_clause
            .iter()
            .all(|tag| gem_matches_tag(gem, gem_tags, gem_col, tag))
    })
}

fn iter_item_all_mods(item: &CharacterItem) -> impl Iterator<Item = &str> {
    item.tooltip
        .enchant_mods
        .iter()
        .chain(item.tooltip.implicit_mods.iter())
        .chain(item.tooltip.fractured_mods.iter())
        .chain(item.tooltip.explicit_mods.iter())
        .chain(item.tooltip.crafted_mods.iter())
        .chain(item.tooltip.veiled_mods.iter())
        .chain(item.tooltip.crucible_mods.iter())
        .map(String::as_str)
}

fn is_active_equipped_item(item: &CharacterItem, use_weapon_set_two: bool) -> bool {
    let id = item.inventory_id.as_str();
    if id.eq_ignore_ascii_case("Flask") {
        return false;
    }
    if use_weapon_set_two {
        !id.eq_ignore_ascii_case("Weapon") && !id.eq_ignore_ascii_case("Offhand")
    } else {
        !id.eq_ignore_ascii_case("Weapon2") && !id.eq_ignore_ascii_case("Offhand2")
    }
}

fn count_foulborn_uniques(snap: &CharacterGearSnapshot, use_weapon_set_two: bool) -> usize {
    snap.equipped
        .iter()
        .filter(|i| is_active_equipped_item(i, use_weapon_set_two))
        .filter(|i| matches!(i.frame_type, 3 | 9 | 10))
        .filter(|i| {
            i.name.to_ascii_lowercase().contains("foulborn")
                || i.type_line.to_ascii_lowercase().contains("foulborn")
                || i.base_type.to_ascii_lowercase().contains("foulborn")
                || iter_item_all_mods(i).any(|m| m.to_ascii_lowercase().contains("foulborn"))
        })
        .count()
}

fn collect_global_gem_mods(
    snap: &CharacterGearSnapshot,
    use_weapon_set_two: bool,
) -> Vec<ParsedGemMod> {
    let mut out = Vec::new();
    let mut push_from_item = |item: &CharacterItem| {
        for m in iter_item_all_mods(item) {
            if let Some(pm) = parse_gem_mod_line(m) {
                if pm.scope == GemModScope::Global {
                    out.push(pm);
                }
            }
        }
    };

    for item in &snap.equipped {
        if !is_active_equipped_item(item, use_weapon_set_two) {
            continue;
        }
        push_from_item(item);
        // Handle Kalandra's Touch (`Reflects your other Ring`) cleanly
        if item.inventory_id.eq_ignore_ascii_case("Ring")
            && iter_item_all_mods(item)
                .any(|m| m.to_ascii_lowercase().contains("reflects your other ring"))
        {
            if let Some(other) = snap.item_in_slot("Ring2") {
                push_from_item(other);
            }
        } else if item.inventory_id.eq_ignore_ascii_case("Ring2")
            && iter_item_all_mods(item)
                .any(|m| m.to_ascii_lowercase().contains("reflects your other ring"))
        {
            if let Some(other) = snap.item_in_slot("Ring") {
                push_from_item(other);
            }
        }
    }

    for jewel in &snap.passive_jewels {
        push_from_item(jewel);
    }

    for pmod in &snap.passive_global_mods {
        if let Some(pm) = parse_gem_mod_line(pmod) {
            if pm.scope == GemModScope::Global {
                out.push(pm);
            }
        }
    }

    out
}

/// Computes in-game Level and Quality bonus breakdowns for a gem socketed inside `host_item`
/// across the host item's local modifiers, matching socket colour (+10% quality in PoE 3.29),
/// linked support gems (Empower, Enhance, Awakened Supports), active equipped gear, passive jewels,
/// and passive tree nodes/masteries/overrides.
pub fn compute_socketed_gem_bonuses(
    snap: &CharacterGearSnapshot,
    host_item: &CharacterItem,
    gem: &CharacterItem,
    weapon_set_two: bool,
) -> GemBonusBreakdown {
    if gem.frame_type != 4 || gem.is_abyss_jewel {
        return GemBonusBreakdown::default();
    }

    let use_set_two = if host_item.inventory_id.eq_ignore_ascii_case("Weapon2")
        || host_item.inventory_id.eq_ignore_ascii_case("Offhand2")
    {
        true
    } else if host_item.inventory_id.eq_ignore_ascii_case("Weapon")
        || host_item.inventory_id.eq_ignore_ascii_case("Offhand")
    {
        false
    } else {
        weapon_set_two
    };

    let foulborn_count = count_foulborn_uniques(snap, use_set_two);
    let global_mods = collect_global_gem_mods(snap, use_set_two);
    let host_socketed_mods: Vec<ParsedGemMod> = iter_item_all_mods(host_item)
        .filter_map(parse_gem_mod_line)
        .filter(|m| m.scope == GemModScope::Socketed)
        .collect();
    let host_always_socket_colour_qual = iter_item_all_mods(host_item)
        .any(|m| m.to_ascii_lowercase().contains("always have the quality bonus from socket colour"));

    let compute_local_and_global = |target_gem: &CharacterItem| -> (i32, i32, i32, i32, i32) {
        let tags = extract_gem_tags(target_gem);
        let gem_col = resolve_gem_colour_char(target_gem);
        let is_exc = is_exceptional_support_gem(target_gem, &tags);
        let sock_col = target_gem
            .socket_index
            .and_then(|idx| host_item.sockets.get(idx as usize))
            .and_then(|s| normalize_colour_char(&s.colour));

        let mut item_lv = 0_i32;
        let mut item_q = 0_i32;
        for m in &host_socketed_mods {
            if gem_matches_parsed_mod(m, target_gem, &tags, gem_col, is_exc, sock_col, foulborn_count)
            {
                if m.is_quality {
                    item_q += m.amount;
                } else {
                    item_lv += m.amount;
                }
            }
        }

        let mut glob_lv = 0_i32;
        let mut glob_q = 0_i32;
        for m in &global_mods {
            if gem_matches_parsed_mod(m, target_gem, &tags, gem_col, is_exc, sock_col, foulborn_count)
            {
                if m.is_quality {
                    glob_q += m.amount;
                } else {
                    glob_lv += m.amount;
                }
            }
        }

        // PoE 3.29 Socket Colour Quality rule: matching R/G/B gem in matching R/G/B socket grants +10% Quality
        let sock_q = if host_always_socket_colour_qual
            || matches!(
                (gem_col, sock_col),
                (Some('R'), Some('R')) | (Some('G'), Some('G')) | (Some('B'), Some('B'))
            ) {
            10
        } else {
            0
        };

        (item_lv, item_q, glob_lv, glob_q, sock_q)
    };

    let (base_level, is_max_level) = extract_gem_base_level_and_max(gem);
    let base_quality = gem.gem_quality.unwrap_or(0);
    let (item_levels, item_quality, global_levels, global_quality, socket_colour_quality) =
        compute_local_and_global(gem);

    // Linked support gems in the SAME socket group (Empower / Enhance / Awakened Supports)
    let mut support_levels = 0_i32;
    let mut support_quality = 0_i32;
    if !gem.is_support {
        let target_group = gem
            .socket_index
            .and_then(|idx| host_item.sockets.get(idx as usize))
            .map(|s| s.group);
        if let Some(grp) = target_group {
            let target_tags = extract_gem_tags(gem);
            let target_col = resolve_gem_colour_char(gem);
            let target_sock_col = gem
                .socket_index
                .and_then(|idx| host_item.sockets.get(idx as usize))
                .and_then(|s| normalize_colour_char(&s.colour));

            for other in &host_item.socketed_items {
                if !other.is_support || other.is_abyss_jewel || other.socket_index == gem.socket_index
                {
                    continue;
                }
                let other_group = other
                    .socket_index
                    .and_then(|idx| host_item.sockets.get(idx as usize))
                    .map(|s| s.group);
                if other_group != Some(grp) {
                    continue;
                }

                let sup_name_l = if !other.base_type.is_empty() {
                    other.base_type.to_ascii_lowercase()
                } else {
                    other.name.to_ascii_lowercase()
                };
                if sup_name_l.contains("empower support") {
                    let (sup_base_lv, _) = extract_gem_base_level_and_max(other);
                    let (sup_item_lv, _, sup_glob_lv, _, _) = compute_local_and_global(other);
                    let eff_lv = (sup_base_lv as i32 + sup_item_lv + sup_glob_lv).max(1);
                    if eff_lv >= 2 {
                        support_levels += eff_lv - 1;
                    }
                } else if sup_name_l.contains("enhance support") {
                    let (sup_base_lv, _) = extract_gem_base_level_and_max(other);
                    let (sup_item_lv, _, sup_glob_lv, _, _) = compute_local_and_global(other);
                    let eff_lv = (sup_base_lv as i32 + sup_item_lv + sup_glob_lv).max(1);
                    if eff_lv >= 2 {
                        support_quality += (eff_lv - 1) * 8;
                    }
                } else {
                    // Awakened Support Gems (`+1 to Level of Supported Cold Skill Gems`, etc.)
                    for m in other.tooltip.explicit_mods.iter() {
                        if let Some(pm) = parse_gem_mod_line(m) {
                            if pm.scope == GemModScope::Supported
                                && gem_matches_parsed_mod(
                                    &pm,
                                    gem,
                                    &target_tags,
                                    target_col,
                                    false,
                                    target_sock_col,
                                    foulborn_count,
                                )
                            {
                                if pm.is_quality {
                                    support_quality += pm.amount;
                                } else {
                                    support_levels += pm.amount;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    GemBonusBreakdown {
        base_level,
        is_max_level,
        item_levels,
        support_levels,
        global_levels,
        base_quality,
        item_quality,
        support_quality,
        global_quality,
        socket_colour_quality,
    }
}

fn format_signed_delta(n: i32) -> String {
    if n >= 0 {
        format!("+{n}")
    } else {
        n.to_string()
    }
}

fn plural_level(n: i32) -> &'static str {
    if n.abs() == 1 {
        "Level"
    } else {
        "Levels"
    }
}

/// Applies a computed `GemBonusBreakdown` onto a gem's styled property lines so `Level:` expands
/// into the exact in-game augmented breakdown (`Level: 29` / `21 Levels from Gem (Max)` /
/// `+2 Levels from Item` / `+6 Levels from Global Modifiers`) and quality bonus lines appear
/// immediately below `Quality:` (`+29% Quality from Global Modifiers`, `+10% Quality from Socket Colour`).
pub fn apply_gem_bonuses_to_styled_properties(
    base_lines: Vec<StyledTooltipLine>,
    bonuses: &GemBonusBreakdown,
) -> Vec<StyledTooltipLine> {
    if bonuses.total_level_bonus() == 0 && bonuses.total_quality_bonus() == 0 {
        return base_lines;
    }

    let push_quality_bonus_lines = |out: &mut Vec<StyledTooltipLine>| {
        if bonuses.item_quality != 0 {
            out.push(vec![TooltipSpan {
                text: format!("{}% Quality from Item", format_signed_delta(bonuses.item_quality)),
                style: TooltipSpanStyle::Augmented,
            }]);
        }
        if bonuses.support_quality != 0 {
            out.push(vec![TooltipSpan {
                text: format!(
                    "{}% Quality from Support Gems",
                    format_signed_delta(bonuses.support_quality)
                ),
                style: TooltipSpanStyle::Augmented,
            }]);
        }
        if bonuses.global_quality != 0 {
            out.push(vec![TooltipSpan {
                text: format!(
                    "{}% Quality from Global Modifiers",
                    format_signed_delta(bonuses.global_quality)
                ),
                style: TooltipSpanStyle::Augmented,
            }]);
        }
        if bonuses.socket_colour_quality != 0 {
            out.push(vec![TooltipSpan {
                text: format!(
                    "{}% Quality from Socket Colour",
                    format_signed_delta(bonuses.socket_colour_quality)
                ),
                style: TooltipSpanStyle::Augmented,
            }]);
        }
    };

    let mut out: Vec<StyledTooltipLine> = Vec::with_capacity(base_lines.len() + 8);
    let mut inserted_quality_bonuses = false;

    for line in base_lines {
        let plain_l = styled_line_to_plain(&line).to_ascii_lowercase();
        if plain_l.starts_with("level:") && bonuses.total_level_bonus() != 0 {
            out.push(vec![
                TooltipSpan {
                    text: "Level: ".to_string(),
                    style: TooltipSpanStyle::Label,
                },
                TooltipSpan {
                    text: bonuses.effective_level().to_string(),
                    style: TooltipSpanStyle::Augmented,
                },
            ]);
            let max_suf = if bonuses.is_max_level { " (Max)" } else { "" };
            out.push(vec![TooltipSpan {
                text: format!(
                    "{} {} from Gem{max_suf}",
                    bonuses.base_level,
                    plural_level(bonuses.base_level as i32)
                ),
                style: TooltipSpanStyle::Default,
            }]);
            if bonuses.item_levels != 0 {
                out.push(vec![TooltipSpan {
                    text: format!(
                        "{} {} from Item",
                        format_signed_delta(bonuses.item_levels),
                        plural_level(bonuses.item_levels)
                    ),
                    style: TooltipSpanStyle::Augmented,
                }]);
            }
            if bonuses.support_levels != 0 {
                out.push(vec![TooltipSpan {
                    text: format!(
                        "{} {} from Support Gems",
                        format_signed_delta(bonuses.support_levels),
                        plural_level(bonuses.support_levels)
                    ),
                    style: TooltipSpanStyle::Augmented,
                }]);
            }
            if bonuses.global_levels != 0 {
                out.push(vec![TooltipSpan {
                    text: format!(
                        "{} {} from Global Modifiers",
                        format_signed_delta(bonuses.global_levels),
                        plural_level(bonuses.global_levels)
                    ),
                    style: TooltipSpanStyle::Augmented,
                }]);
            }
        } else if plain_l.starts_with("quality:") {
            out.push(line);
            if bonuses.total_quality_bonus() != 0 {
                push_quality_bonus_lines(&mut out);
                inserted_quality_bonuses = true;
            }
        } else {
            out.push(line);
        }
    }

    if !inserted_quality_bonuses && bonuses.total_quality_bonus() != 0 {
        push_quality_bonus_lines(&mut out);
    }

    out
}

fn extract_tier_from_name(s: &str) -> Option<u8> {
    let idx = s.find("(Tier ")?;
    let rest = &s[idx + 6..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u8>().ok()
}

fn extract_map_hint(
    raw: &RawPoeItem,
    clean_base: &str,
    clean_type: &str,
    map_tier: Option<u8>,
) -> Option<String> {
    let base_l = clean_base.to_ascii_lowercase();
    let type_l = clean_type.to_ascii_lowercase();
    let all_mods_l: Vec<String> = raw
        .implicit_mods
        .iter()
        .chain(raw.explicit_mods.iter())
        .map(|m| m.to_ascii_lowercase())
        .collect();

    // 1. Valdo's Puzzle Box maps (foil/relic rare maps with Reward lines)
    if (raw.is_relic || raw.frame_type == 9)
        && (raw.frame_type == 2 || raw.frame_type == 9)
        && (all_mods_l.iter().any(|m| m.starts_with("reward:"))
            || raw.explicit_mods.iter().any(|m| m.contains("Reward:"))
            || raw.frame_type == 2)
    {
        return Some("Valdo".to_string());
    }
    if all_mods_l.iter().any(|m| m.starts_with("reward:")) {
        return Some("Valdo".to_string());
    }

    // 2. Blight-ravaged & Blighted maps
    if base_l.contains("blight-ravaged")
        || type_l.contains("blight-ravaged")
        || all_mods_l.iter().any(|m| m.contains("blight-ravaged"))
    {
        return Some("Blight-ravaged".to_string());
    }
    if base_l.contains("blighted")
        || type_l.contains("blighted")
        || all_mods_l
            .iter()
            .any(|m| m.contains("infested with fungal growths"))
    {
        return Some("Blighted".to_string());
    }

    // 3. Conqueror-influenced maps
    for (needle, label) in [
        ("baran", "Baran"),
        ("al-hezmin", "Al-Hezmin"),
        ("drox", "Drox"),
        ("veritania", "Veritania"),
    ] {
        if all_mods_l.iter().any(|m| m.contains(needle))
            || type_l.starts_with(needle)
            || base_l.starts_with(needle)
        {
            return Some(label.to_string());
        }
    }

    // 4. Elder Guardian maps
    for (needle, label) in [
        ("the purifier", "The Purifier"),
        ("the constrictor", "The Constrictor"),
        ("the eradicator", "The Eradicator"),
        ("the enslaver", "The Enslaver"),
    ] {
        if all_mods_l.iter().any(|m| m.contains(needle))
            || type_l.contains(needle)
            || base_l.contains(needle)
        {
            return Some(label.to_string());
        }
    }

    // 5. Shaper Guardian maps
    if matches!(
        base_l.as_str(),
        "forge of the phoenix map"
            | "lair of the hydra map"
            | "maze of the minotaur map"
            | "pit of the chimera map"
            | "shaper guardian map"
    ) || raw.influences.iter().any(|i| i == "shaper")
        || all_mods_l.iter().any(|m| {
            m.contains("influenced by the shaper")
                || m.contains("guardian of the phoenix")
                || m.contains("guardian of the hydra")
                || m.contains("guardian of the minotaur")
                || m.contains("guardian of the chimera")
        })
    {
        return Some("Shaper Guardian".to_string());
    }

    // 6. Originator-influenced / memory maps
    if base_l.contains("originator")
        || type_l.contains("originator")
        || raw.influences.iter().any(|i| i.contains("originator"))
        || all_mods_l.iter().any(|m| m.contains("originator"))
    {
        return Some("Originator".to_string());
    }

    // 7. Tier 17 / Nightmare endgame maps
    if map_tier == Some(17)
        || base_l.contains("nightmare")
        || type_l.contains("nightmare")
        || matches!(
            base_l.as_str(),
            "abomination map"
                | "citadel map"
                | "fortress map"
                | "sanctuary map"
                | "ziggurat map"
        )
    {
        return Some("Nightmare".to_string());
    }

    None
}

fn canonical_map_display_name(
    clean_base: &str,
    map_hint: Option<&str>,
    map_tier: Option<u8>,
    fallback: &str,
) -> String {
    let base_l = clean_base.to_ascii_lowercase();
    let tier = map_tier.unwrap_or(16);
    if base_l == "vaal temple map" {
        return match map_hint {
            Some(
                h @ ("Baran"
                | "Al-Hezmin"
                | "Drox"
                | "Veritania"
                | "The Purifier"
                | "The Constrictor"
                | "The Eradicator"
                | "The Enslaver"),
            ) => format!("{h} Vaal Temple Map"),
            _ => "Vaal Temple Map".to_string(),
        };
    }
    match map_hint {
        Some(
            h @ ("Baran"
            | "Al-Hezmin"
            | "Drox"
            | "Veritania"
            | "The Purifier"
            | "The Constrictor"
            | "The Eradicator"
            | "The Enslaver"),
        ) => format!("{h} Map (Tier {tier})"),
        Some("Shaper Guardian") => "Shaper Guardian Map".to_string(),
        Some("Nightmare") => "Nightmare Map".to_string(),
        Some("Originator") => format!("Originator Map (Tier {tier})"),
        Some("Blight-ravaged") => format!("Blight-ravaged Map (Tier {tier})"),
        Some("Blighted") => format!("Blighted Map (Tier {tier})"),
        _ => {
            if !clean_base.is_empty() {
                clean_base.to_string()
            } else {
                fallback.to_string()
            }
        }
    }
}

fn strip_loc_tags(s: &str) -> String {
    let mut out = s.trim();
    while let Some(rest) = out.strip_prefix("<<") {
        if let Some(end) = rest.find(">>") {
            out = rest[end + 2..].trim_start();
        } else {
            break;
        }
    }
    out.to_string()
}

fn max_socket_links(sockets: &[RawSocket]) -> u8 {
    let mut counts: HashMap<u8, u8> = HashMap::new();
    let mut best = 0u8;
    for s in sockets {
        let c = counts.entry(s.group).or_insert(0);
        *c = c.saturating_add(1);
        best = best.max(*c);
    }
    best
}

fn extract_properties(props: &[RawProperty]) -> (Option<u8>, Option<u8>, Option<u8>) {
    let mut gem_level = None;
    let mut gem_quality = None;
    let mut map_tier = None;

    for prop in props {
        let first_val = prop
            .values
            .first()
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match prop.name.as_str() {
            "Level" => {
                let digits: String = first_val
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u8>() {
                    gem_level = Some(n);
                }
            }
            name if name == "Quality" || name.starts_with("Quality") => {
                let digits: String = first_val
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u8>() {
                    gem_quality = Some(n);
                }
            }
            "Map Tier" => {
                if let Ok(n) = first_val.trim().parse::<u8>() {
                    map_tier = Some(n);
                }
            }
            _ => {}
        }
    }
    (gem_level, gem_quality, map_tier)
}

/// Canonical display & lookup title for a Skill Gem across Stash (`NormalizedItem`) and Character
/// (`CharacterItem`), distinguishing normal Vaal gems (`Vaal Impurity of Ice`) from Vaal
/// Transfigured gems (`Vaal Cold Snap (Cold Snap of Power)`).
pub fn resolve_gem_display_title(
    display_title_override: &str,
    hybrid_title: &str,
    fallbacks: &[&str],
) -> String {
    let ov = display_title_override.trim();
    let hyb = hybrid_title.trim();
    if !hyb.is_empty() && !ov.is_empty() {
        if let Some(hyb_base) = hyb.strip_prefix("Vaal ") {
            if !ov.eq_ignore_ascii_case(hyb_base) {
                return format!("{hyb} ({ov})");
            }
            return hyb.to_string();
        }
    }
    if !ov.is_empty() {
        return ov.to_string();
    }
    for fb in fallbacks {
        let trimmed = fb.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

/// Returns all tooltip lines on a Skill Gem that reference an Imbued modifier.
pub fn collect_imbued_gem_lines(tooltip: &ItemTooltipData) -> Vec<&str> {
    tooltip
        .properties
        .iter()
        .chain(tooltip.enchant_mods.iter())
        .chain(tooltip.implicit_mods.iter())
        .chain(tooltip.explicit_mods.iter())
        .map(String::as_str)
        .filter(|s| s.to_ascii_lowercase().contains("imbued"))
        .collect()
}

pub fn extract_mageblood_flask_count(mods: &[String]) -> Option<u8> {
    for m in mods {
        if m.contains("Magic Utility Flasks constantly apply their Flask Effects") {
            for tok in m.split_whitespace() {
                if let Ok(n) = tok.parse::<u8>() {
                    if (2..=5).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let clean: String = s.chars().take(max_chars).collect();
    clean.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ggg_loc_tags_and_counts_links() {
        assert_eq!(
            strip_loc_tags("<<set:MS>><<set:M>><<set:S>>Uzaza's Valley"),
            "Uzaza's Valley"
        );
        let sockets = vec![
            RawSocket { group: 0, ..Default::default() },
            RawSocket { group: 0, ..Default::default() },
            RawSocket { group: 0, ..Default::default() },
            RawSocket { group: 0, ..Default::default() },
            RawSocket { group: 0, ..Default::default() },
            RawSocket { group: 0, ..Default::default() },
        ];
        assert_eq!(max_socket_links(&sockets), 6);
        assert_eq!(
            extract_mageblood_flask_count(&[
                "Magic Utility Flasks cannot be Used".into(),
                "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you".into()
            ]),
            Some(4)
        );
    }

    #[test]
    fn parses_ggg_stash_json_with_php_quirks_folders_and_nulls() {
        let json = r#"{
            "numTabs": 3,
            "tabs": [
                {"n":"Currency","i":0,"id":"6dc270","type":"CurrencyStash","colour":{"r":124,"g":84,"b":54}},
                {"n":"DumpFolder","i":1,"id":"fld1","type":"Folder","colour":[]},
                {"n":"Delve","i":2,"id":"delve1","type":"DelveStash","colour":null,"hidden":false}
            ],
            "items": [
                {"id":"i1","name":"","typeLine":"Divine Orb","baseType":"Divine Orb","stackSize":12,"frameType":5,"ilvl":0,"sockets":null,"properties":null,"explicitMods":null}
            ]
        }"#;
        let (tabs, items) = parse_stash_response(json, 0, None).expect("resilient parse");
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0].name, "Currency");
        assert!(tabs[1].hidden, "Folder tabs must be marked hidden/non-trackable");
        assert!(tabs[2].colour.is_none());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].display_name, "Divine Orb");
        assert_eq!(items[0].stack_size, 12);
    }

    #[test]
    fn parses_endgame_maps_with_influences_nightmare_originator_and_valdo_hints() {
        let json = r#"{
            "tabs": [],
            "items": [
                {"id":"m1","name":"Horror Bastion","typeLine":"Abomination Map","baseType":"Abomination Map","frameType":2,"properties":[{"name":"Map Tier","values":[["17",0]]}]},
                {"id":"m2","name":"Storm Keep","typeLine":"Vaal Temple Map","baseType":"Vaal Temple Map","frameType":2,"properties":[{"name":"Map Tier","values":[["16",0]]}],"implicitMods":["Map contains Baran's Citadel"]},
                {"id":"m3","name":"Echoing Dunes","typeLine":"Dunes Map","baseType":"Dunes Map","frameType":2,"properties":[{"name":"Map Tier","values":[["16",0]]}],"implicitMods":["Area is influenced by the Originator"]},
                {"id":"m4","name":"Hidden Sanctuary","typeLine":"Sanctuary Map","baseType":"Sanctuary Map","frameType":9,"isRelic":true,"properties":[{"name":"Map Tier","values":[["17",0]]}],"explicitMods":["Reward: Foil Mageblood"]},
                {"id":"m5","name":"Doryani's Machinarium","typeLine":"Maze Map","baseType":"Maze Map","frameType":3,"properties":[{"name":"Map Tier","values":[["16",0]]}]}
            ]
        }"#;
        let (_, items) = parse_stash_response(json, 0, Some("Dump")).expect("map parse");
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].map_hint.as_deref(), Some("Nightmare"));
        assert_eq!(items[0].display_name, "Nightmare Map");
        assert_eq!(items[1].map_hint.as_deref(), Some("Baran"));
        assert_eq!(items[1].display_name, "Baran Vaal Temple Map");
        assert_eq!(items[2].map_hint.as_deref(), Some("Originator"));
        assert_eq!(items[2].display_name, "Originator Map (Tier 16)");
        assert_eq!(items[3].map_hint.as_deref(), Some("Valdo"));
        assert_eq!(items[3].display_name, "Hidden Sanctuary");
        assert_eq!(items[4].display_name, "Doryani's Machinarium");
        assert!(items[4].is_map());
    }

    #[test]
    fn parses_full_ggg_tooltip_metadata_and_strips_poe_markup() {
        assert_eq!(
            strip_poe_markup("<size:26>{<uniqueitem>{Headhunter}}\r\n<corrupted>{Corrupted}"),
            "Headhunter\nCorrupted"
        );
        // PoE 3.26+/3.29 hyperlinked notable, skill, keystone, and keyword markup
        assert_eq!(
            strip_poe_markup("1 Added Passive Skill is [affliction_notable_blanketed_snow|Blanketed Snow]"),
            "1 Added Passive Skill is Blanketed Snow"
        );
        assert_eq!(
            strip_poe_markup("1 Added Passive Skill is [affliction_notable_doryani's_lesson|Doryani's Lesson]"),
            "1 Added Passive Skill is Doryani's Lesson"
        );
        assert_eq!(
            strip_poe_markup("Grants Level 30 [AspectOfTheSpider::30|Aspect of the Spider]"),
            "Grants Level 30 Aspect of the Spider"
        );
        assert_eq!(
            strip_poe_markup("[KeystoneColdPurist|Bitter Frost]"),
            "Bitter Frost"
        );
        assert_eq!(
            strip_poe_markup("<default>{15% chance to [Unnerve] Enemies for 4 seconds on [HitDamage|Hit]}"),
            "15% chance to Unnerve Enemies for 4 seconds on Hit"
        );
        assert_eq!(
            strip_poe_markup("Unclosed [bracket stays safe"),
            "Unclosed [bracket stays safe"
        );
        let json = r#"{
            "tabs": [],
            "items": [
                {
                    "id": "card1",
                    "name": "",
                    "typeLine": "The Apothecary",
                    "baseType": "The Apothecary",
                    "stackSize": 2,
                    "frameType": 6,
                    "properties": [{"name": "Stack Size", "values": [["2/5", 0]], "displayMode": 0}],
                    "explicitMods": ["<uniqueitem>{Mageblood}"],
                    "flavourText": ["Some things are better left bottled."]
                },
                {
                    "id": "flask1",
                    "name": "",
                    "typeLine": "Quicksilver Flask",
                    "baseType": "Quicksilver Flask",
                    "frameType": 0,
                    "ilvl": 84,
                    "properties": [{"name": "Lasts {0} Seconds", "values": [["6.00", 0]], "displayMode": 3}],
                    "requirements": [{"name": "Level", "values": [["4", 0]], "displayMode": 0}],
                    "descrText": "Right click to drink."
                }
            ]
        }"#;
        let (_, items) = parse_stash_response(json, 0, Some("Cards")).expect("tooltip parse");
        assert_eq!(items[0].tooltip.properties, vec!["Stack Size: 2/5"]);
        assert_eq!(items[0].tooltip.explicit_mods, vec!["Mageblood"]);
        assert_eq!(
            items[0].tooltip.flavour_text,
            vec!["Some things are better left bottled."]
        );
        assert_eq!(items[1].tooltip.properties, vec!["Lasts 6.00 Seconds"]);
        assert_eq!(
            items[1].tooltip.styled_properties[0],
            vec![
                TooltipSpan {
                    text: "Lasts ".to_string(),
                    style: TooltipSpanStyle::Label,
                },
                TooltipSpan {
                    text: "6.00".to_string(),
                    style: TooltipSpanStyle::Default,
                },
                TooltipSpan {
                    text: " Seconds".to_string(),
                    style: TooltipSpanStyle::Label,
                },
            ]
        );
        assert_eq!(items[1].tooltip.requirements, vec!["Requires Level 4"]);
        assert_eq!(
            items[1].tooltip.styled_requirements[0],
            vec![
                TooltipSpan {
                    text: "Requires Level ".to_string(),
                    style: TooltipSpanStyle::Label,
                },
                TooltipSpan {
                    text: "4".to_string(),
                    style: TooltipSpanStyle::Default,
                },
            ]
        );
        assert_eq!(items[1].tooltip.descr_text, "Right click to drink.");
    }

    #[test]
    fn parses_gem_quality_and_viscera_implicit_mods() {
        let json = r#"{
            "tabs": [],
            "items": [
                {
                    "id": "gem1",
                    "name": "",
                    "typeLine": "Penance Brand of Dissipation",
                    "baseType": "Penance Brand of Dissipation",
                    "frameType": 4,
                    "corrupted": true,
                    "properties": [
                        {"name": "Spell, Brand, Lightning", "values": [], "displayMode": 0},
                        {"name": "Level", "values": [["20 (Max)", 0]], "displayMode": 0},
                        {"name": "Quality", "values": [["+23%", 1]], "displayMode": 0}
                    ]
                },
                {
                    "id": "visc1",
                    "name": "",
                    "typeLine": "Greater Gemling Torso",
                    "baseType": "Greater Gemling Torso",
                    "frameType": 15,
                    "ilvl": 83,
                    "properties": [{"name": "Torso", "values": [], "displayMode": 0}],
                    "implicitMods": ["18% increased Energy Shield from Equipped Body Armour"],
                    "descrText": "Take this to the Wickerman in a town or hideout to attach it."
                }
            ]
        }"#;
        let (_, items) = parse_stash_response(json, 0, Some("Viscera")).expect("parse");
        assert_eq!(items[0].gem_level, Some(20));
        assert_eq!(items[0].gem_quality, Some(23));
        assert!(items[0].corrupted);
        assert_eq!(items[1].frame_type, 15);
        assert_eq!(
            items[1].tooltip.implicit_mods,
            vec!["18% increased Energy Shield from Equipped Body Armour"]
        );
        assert!(items[1].tooltip.descr_text.contains("Wickerman"));
    }

    #[test]
    fn parses_ggg_329_item_mod_objects_for_viscera_gems_flasks_currency_and_div_cards() {
        let json = r#"{
            "tabs": [],
            "items": [
                {
                    "id": "lycia1",
                    "name": "",
                    "typeLine": "Nightmarish Wings of Lycia",
                    "baseType": "Nightmarish Wings of Lycia",
                    "frameType": 15,
                    "ilvl": 83,
                    "properties": [{"name": "Torso", "values": [], "displayMode": 0}],
                    "implicitMods": [
                        {"description": "12% increased Damage taken from Damage over Time"},
                        {"description": "+2% to maximum Chaos Resistance", "flags": {"mutated": true}}
                    ],
                    "descrText": "Take this to the Wickerman in a town or hideout to attach it."
                },
                {
                    "id": "card1",
                    "name": "",
                    "typeLine": "The Apothecary",
                    "baseType": "The Apothecary",
                    "artFilename": "TheApothecary",
                    "stackSize": 2,
                    "frameType": 6,
                    "properties": [{"name": "Stack Size", "values": [["2/5", 0]], "displayMode": 0}],
                    "explicitMods": [
                        {"description": "<uniqueitem>{Mageblood}"}
                    ],
                    "flavourText": ["Some things are better left bottled."]
                },
                {
                    "id": "gem1",
                    "name": "",
                    "typeLine": "Penance Brand of Dissipation",
                    "baseType": "Penance Brand of Dissipation",
                    "frameType": 4,
                    "properties": [
                        {"name": "Level", "values": [["19", 0]], "displayMode": 0},
                        {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0}
                    ],
                    "secDescrText": "Creates a magical brand which can attach to a nearby enemy.",
                    "explicitMods": [
                        {"description": "Deals 567 to 851 Physical Damage"},
                        {"description": "50% of Physical Damage Converted to Lightning Damage"}
                    ],
                    "descrText": "Place into an item socket to gain this skill."
                },
                {
                    "id": "curr1",
                    "name": "",
                    "typeLine": "Orb of Unmaking",
                    "baseType": "Orb of Unmaking",
                    "frameType": 5,
                    "explicitMods": [
                        {"description": "Grants 1 Atlas Passive Refund Point"}
                    ],
                    "descrText": "Right click on this item to use it."
                },
                {
                    "id": "rare1",
                    "name": "Brimstone Band",
                    "typeLine": "Amethyst Ring",
                    "baseType": "Amethyst Ring",
                    "frameType": 2,
                    "implicitMods": [{"description": "+23% to Chaos Resistance"}],
                    "explicitMods": [
                        {"description": "+78 to maximum Life", "flags": {"fractured": true}},
                        {"description": "+45% to Cold Resistance"},
                        {"description": "-7 to Total Mana Cost of Non-Channelling Skills", "flags": {"crafted": true}}
                    ]
                }
            ]
        }"#;

        let (_, items) = parse_stash_response(json, 0, Some("Test")).expect("3.29 ItemMod parse");
        assert_eq!(items.len(), 5);

        // Viscera (`Nightmarish Wings of Lycia`) ItemMod implicits parsed cleanly
        assert_eq!(
            items[0].tooltip.implicit_mods,
            vec![
                "12% increased Damage taken from Damage over Time",
                "+2% to maximum Chaos Resistance",
            ]
        );

        // Divination Card reward + full `web.poecdn.com` card artwork URL
        assert_eq!(items[1].tooltip.explicit_mods, vec!["Mageblood"]);
        assert_eq!(
            items[1].tooltip.card_art,
            "https://web.poecdn.com/image/divination-card/TheApothecary.png"
        );

        // Skill Gem `secDescrText` separated cleanly from `descrText` + explicit stat mods parsed
        assert_eq!(
            items[2].tooltip.sec_descr_text,
            "Creates a magical brand which can attach to a nearby enemy."
        );
        assert_eq!(
            items[2].tooltip.explicit_mods,
            vec![
                "Deals 567 to 851 Physical Damage",
                "50% of Physical Damage Converted to Lightning Damage",
            ]
        );
        assert_eq!(
            items[2].tooltip.descr_text,
            "Place into an item socket to gain this skill."
        );

        // Currency explicit effect parsed cleanly
        assert_eq!(
            items[3].tooltip.explicit_mods,
            vec!["Grants 1 Atlas Passive Refund Point"]
        );

        // Fractured & crafted ItemMod flags routed cleanly to distinct mod sections
        assert_eq!(items[4].tooltip.implicit_mods, vec!["+23% to Chaos Resistance"]);
        assert_eq!(items[4].tooltip.fractured_mods, vec!["+78 to maximum Life"]);
        assert_eq!(items[4].tooltip.explicit_mods, vec!["+45% to Cold Resistance"]);
        assert_eq!(
            items[4].tooltip.crafted_mods,
            vec!["-7 to Total Mana Cost of Non-Channelling Skills"]
        );
    }

    #[test]
    fn skips_portal_scrolls_wisdom_scrolls_and_scroll_fragments_while_keeping_real_items() {
        let json = r#"{
            "tabs": [{"n":"Currency","i":0,"id":"t0","type":"CurrencyStash"}],
            "items": [
                {"id":"s1","name":"","typeLine":"Portal Scroll","baseType":"Portal Scroll","stackSize":234,"frameType":5,"ilvl":0,"identified":true,"inventoryId":"Stash1"},
                {"id":"s2","name":"","typeLine":"Scroll of Wisdom","baseType":"Scroll of Wisdom","stackSize":187,"frameType":5,"ilvl":0,"identified":true,"inventoryId":"Stash1"},
                {"id":"s3","name":"","typeLine":"Scroll Fragment","baseType":"Scroll Fragment","stackSize":4,"frameType":5,"ilvl":0,"identified":true,"inventoryId":"Stash1"},
                {"id":"g1","name":"","typeLine":"Portal","baseType":"Portal","frameType":4,"ilvl":0,"identified":true,"inventoryId":"Stash1"},
                {"id":"c1","name":"","typeLine":"Armourer's Scrap","baseType":"Armourer's Scrap","stackSize":400,"frameType":5,"ilvl":0,"identified":true,"inventoryId":"Stash1"},
                {"id":"c2","name":"","typeLine":"Chaos Orb","baseType":"Chaos Orb","stackSize":50,"frameType":5,"ilvl":0,"identified":true,"inventoryId":"Stash1"}
            ]
        }"#;
        let (_tabs, items) = parse_stash_response(json, 0, Some("Currency")).unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.display_name.as_str()).collect();
        assert_eq!(names, vec!["Portal", "Armourer's Scrap", "Chaos Orb"]);
    }

    #[test]
    fn parses_character_gear_sockets_gems_flasks_and_passive_jewels_excluding_backpack() {
        let items_json = r#"{
            "character": {"name": "StormBrandExile", "league": "Covens", "class": "Elementalist", "level": 98},
            "items": [
                {
                    "id": "body1",
                    "name": "Bramble Jack",
                    "typeLine": "Vaal Regalia",
                    "baseType": "Vaal Regalia",
                    "frameType": 2,
                    "ilvl": 86,
                    "w": 2,
                    "h": 3,
                    "inventoryId": "BodyArmour",
                    "searing": true,
                    "tangled": true,
                    "sockets": [
                        {"group": 0, "attr": "I", "sColour": "B"},
                        {"group": 0, "attr": "I", "sColour": "B"},
                        {"group": 0, "attr": "D", "sColour": "G"},
                        {"group": 0, "attr": "S", "sColour": "R"},
                        {"group": 0, "attr": "G", "sColour": "W"},
                        {"group": 0, "attr": "I", "sColour": "B"}
                    ],
                    "implicitMods": ["+14% to Cold Resistance", "12% increased Effect of Non-Curse Auras"],
                    "explicitMods": [
                        {"description": "+115 to maximum Energy Shield", "flags": {"fractured": true}},
                        {"description": "+48% to Lightning Resistance"}
                    ],
                    "socketedItems": [
                        {
                            "id": "gem_vls",
                            "socket": 0,
                            "name": "",
                            "typeLine": "Vaal Lightning Strike",
                            "baseType": "Vaal Lightning Strike",
                            "frameType": 4,
                            "corrupted": true,
                            "properties": [
                                {"name": "Level", "values": [["21 (Max)", 0]], "displayMode": 0},
                                {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0}
                            ],
                            "secDescrText": "Infuses your melee weapon with electrical energies.",
                            "explicitMods": ["Fires 3 Projectiles"],
                            "hybrid": {
                                "baseTypeName": "Vaal Lightning Strike",
                                "properties": [{"name": "Souls Per Use", "values": [["30", 0]], "displayMode": 0}],
                                "secDescrText": "Strikes the ground to unleash lightning pulses.",
                                "explicitMods": ["Fires 7 Projectiles"]
                            }
                        },
                        {
                            "id": "gem_sup",
                            "socket": 1,
                            "support": true,
                            "name": "",
                            "typeLine": "Awakened Elemental Damage with Attacks Support",
                            "baseType": "Awakened Elemental Damage with Attacks Support",
                            "frameType": 4,
                            "properties": [{"name": "Level", "values": [["5", 0]], "displayMode": 0}]
                        }
                    ]
                },
                {
                    "id": "belt1",
                    "name": "Mageblood",
                    "typeLine": "Heavy Belt",
                    "baseType": "Heavy Belt",
                    "frameType": 3,
                    "ilvl": 84,
                    "w": 2,
                    "h": 1,
                    "inventoryId": "Belt",
                    "explicitMods": ["Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"]
                },
                {
                    "id": "flask2",
                    "name": "",
                    "typeLine": "Alchemist's Quicksilver Flask of the Cheetah",
                    "baseType": "Quicksilver Flask",
                    "frameType": 1,
                    "ilvl": 85,
                    "w": 1,
                    "h": 2,
                    "x": 1,
                    "inventoryId": "Flask",
                    "utilityMods": ["40% increased Movement Speed"]
                },
                {
                    "id": "bag_junk",
                    "name": "",
                    "typeLine": "Chaos Orb",
                    "baseType": "Chaos Orb",
                    "frameType": 5,
                    "inventoryId": "MainInventory"
                }
            ]
        }"#;
        let snap = parse_character_items_response(items_json, "Fallback").expect("character parse");
        assert_eq!(snap.character_name, "StormBrandExile");
        assert_eq!(snap.level, 98);
        assert_eq!(snap.equipped.len(), 3, "MainInventory must be excluded");
        let body = snap.item_in_slot("BodyArmour").expect("body slot");
        assert_eq!(body.links, 6);
        assert_eq!(body.sockets.len(), 6);
        assert_eq!(body.sockets[4].colour, "W");
        assert!(body.fractured);
        assert!(body.searing && body.tangled);
        assert_eq!(body.socketed_items.len(), 2);
        let vls = &body.socketed_items[0];
        assert_eq!(vls.gem_level, Some(21));
        assert_eq!(vls.gem_quality, Some(20));
        assert_eq!(vls.tooltip.hybrid_title, "Vaal Lightning Strike");
        assert_eq!(vls.tooltip.hybrid_explicit_mods, vec!["Fires 7 Projectiles"]);
        assert!(body.socketed_items[1].is_support);

        let flask = snap.flask_in_slot(1).expect("flask slot 2 (x=1)");
        assert_eq!(flask.name, "Alchemist's Quicksilver Flask of the Cheetah");
        assert_eq!(flask.tooltip.implicit_mods, vec!["40% increased Movement Speed"]);

        let passive_json = r#"{
            "items": [
                {"id": "j1", "name": "Blight Glimmer", "typeLine": "Cobalt Jewel", "baseType": "Cobalt Jewel", "frameType": 2, "x": 5, "inventoryId": "PassiveJewels"},
                {"id": "j2", "name": "Watcher's Eye", "typeLine": "Prismatic Jewel", "baseType": "Prismatic Jewel", "frameType": 3, "x": 2, "inventoryId": "PassiveJewels"},
                {"id": "j3", "name": "Dusk Essence", "typeLine": "Large Cluster Jewel", "baseType": "Large Cluster Jewel", "frameType": 2, "x": 9, "inventoryId": "PassiveJewels"}
            ]
        }"#;
        let jewels = parse_passive_jewels_response(passive_json).expect("passive jewels parse");
        assert_eq!(jewels.len(), 3);
        assert_eq!(jewels[0].base_type, "Large Cluster Jewel");
        assert_eq!(jewels[1].name, "Watcher's Eye");
        assert_eq!(jewels[2].name, "Blight Glimmer");
    }

    #[test]
    fn styled_properties_requirements_vaal_headers_and_gem_bonuses_match_in_game() {
        let items_json = r#"{
            "character": {"name": "DweatideBrand", "league": "Covens", "class": "Elementalist", "level": 97},
            "items": [
                {
                    "id": "staff1",
                    "name": "Taryn's Shiver",
                    "typeLine": "Maelström Staff",
                    "baseType": "Maelström Staff",
                    "frameType": 3,
                    "ilvl": 84,
                    "w": 2,
                    "h": 4,
                    "inventoryId": "Weapon",
                    "properties": [
                        {"name": "Warstaff", "values": [], "displayMode": 0},
                        {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0},
                        {"name": "Physical Damage", "values": [["71-147", 0]], "displayMode": 0},
                        {"name": "Weapon Range", "values": [["1.3 metres", 0]], "displayMode": 0}
                    ],
                    "requirements": [
                        {"name": "Level", "values": [["72", 0]], "displayMode": 0, "suffix": "(gem)"},
                        {"name": "Str", "values": [["113", 0]], "displayMode": 1},
                        {"name": "Dex", "values": [["100", 0]], "displayMode": 1, "suffix": "(gem)"},
                        {"name": "Int", "values": [["113", 0]], "displayMode": 1}
                    ],
                    "explicitMods": [
                        "+4 to Level of all Cold Spell Skill Gems"
                    ]
                },
                {
                    "id": "helm1",
                    "name": "Grim Brow",
                    "typeLine": "Lich's Circlet",
                    "baseType": "Lich's Circlet",
                    "frameType": 2,
                    "ilvl": 86,
                    "w": 2,
                    "h": 2,
                    "inventoryId": "Helm",
                    "properties": [
                        {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0},
                        {"name": "Energy Shield", "values": [["399", 1]], "displayMode": 0}
                    ],
                    "requirements": [
                        {"name": "Level", "values": [["84", 0]], "displayMode": 0},
                        {"name": "Str", "values": [["114", 0]], "displayMode": 1, "suffix": "(gem)"},
                        {"name": "Dex", "values": [["100", 0]], "displayMode": 1, "suffix": "(gem)"},
                        {"name": "Int", "values": [["224", 0]], "displayMode": 1}
                    ]
                },
                {
                    "id": "amulet1",
                    "name": "Ashes of the Stars",
                    "typeLine": "Onyx Amulet",
                    "baseType": "Onyx Amulet",
                    "frameType": 3,
                    "ilvl": 85,
                    "w": 1,
                    "h": 1,
                    "inventoryId": "Amulet",
                    "explicitMods": [
                        "+1 to Level of all Skill Gems",
                        "+29% to Quality of all Skill Gems"
                    ]
                },
                {
                    "id": "body1",
                    "name": "Dusk Coat",
                    "typeLine": "Twilight Regalia",
                    "baseType": "Twilight Regalia",
                    "frameType": 2,
                    "ilvl": 86,
                    "w": 2,
                    "h": 3,
                    "inventoryId": "BodyArmour",
                    "sockets": [
                        {"group": 0, "attr": "I", "sColour": "B"},
                        {"group": 0, "attr": "S", "sColour": "R"},
                        {"group": 1, "attr": "I", "sColour": "B"},
                        {"group": 1, "attr": "S", "sColour": "R"},
                        {"group": 1, "attr": "D", "sColour": "G"}
                    ],
                    "implicitMods": [
                        "+2 to Level of Socketed AoE Gems"
                    ],
                    "socketedItems": [
                        {
                            "id": "gem_cs",
                            "socket": 0,
                            "colour": "I",
                            "support": false,
                            "name": "",
                            "typeLine": "Vaal Cold Snap",
                            "baseType": "Vaal Cold Snap",
                            "frameType": 4,
                            "corrupted": true,
                            "twiceCorrupted": true,
                            "properties": [
                                {"name": "Critical, Spell, AoE, Duration, Vaal, Cold", "values": [], "displayMode": 0},
                                {"name": "Level", "values": [["21 (Max)", 0]], "displayMode": 0},
                                {"name": "Cost", "values": [["21 Mana", 0]], "displayMode": 0},
                                {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0}
                            ],
                            "requirements": [
                                {"name": "Level", "values": [["72", 0]], "displayMode": 0},
                                {"name": "Dex", "values": [["70", 0]], "displayMode": 1},
                                {"name": "Int", "values": [["100", 0]], "displayMode": 1}
                            ],
                            "secDescrText": "Creates a sudden burst of cold in a targeted area.",
                            "explicitMods": ["Deals 1952 to 2927 Cold Damage"],
                            "hybrid": {
                                "isVaalGem": true,
                                "baseTypeName": "Cold Snap of Power",
                                "properties": [
                                    {"name": "Souls Per Use", "values": [["25", 0]], "displayMode": 0},
                                    {"name": "Can Store {0} Uses", "values": [["2", 0]], "displayMode": 3}
                                ],
                                "secDescrText": "Creates a sudden burst of cold around you.",
                                "explicitMods": ["Deals 2111 to 3167 Cold Damage"]
                            }
                        },
                        {
                            "id": "gem_insp",
                            "socket": 1,
                            "colour": "S",
                            "support": true,
                            "name": "",
                            "typeLine": "Inspiration Support",
                            "baseType": "Inspiration Support",
                            "frameType": 4,
                            "corrupted": true,
                            "properties": [
                                {"name": "Critical, Support", "values": [], "displayMode": 0},
                                {"name": "Level", "values": [["21 (Max)", 0]], "displayMode": 0},
                                {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0}
                            ],
                            "requirements": [
                                {"name": "Level", "values": [["72", 0]], "displayMode": 0},
                                {"name": "Str", "values": [["72", 0]], "displayMode": 1},
                                {"name": "Int", "values": [["50", 0]], "displayMode": 1}
                            ]
                        },
                        {
                            "id": "gem_arc",
                            "socket": 2,
                            "colour": "I",
                            "support": false,
                            "name": "",
                            "typeLine": "Frostblink",
                            "baseType": "Frostblink",
                            "frameType": 4,
                            "properties": [
                                {"name": "Spell, AoE, Cold, Travel, Blink", "values": [], "displayMode": 0},
                                {"name": "Level", "values": [["20 (Max)", 0]], "displayMode": 0},
                                {"name": "Quality", "values": [["+20%", 1]], "displayMode": 0}
                            ]
                        },
                        {
                            "id": "gem_emp",
                            "socket": 3,
                            "colour": "S",
                            "support": true,
                            "name": "",
                            "typeLine": "Empower Support",
                            "baseType": "Empower Support",
                            "frameType": 4,
                            "properties": [
                                {"name": "Exceptional, Support", "values": [], "displayMode": 0},
                                {"name": "Level", "values": [["4 (Max)", 0]], "displayMode": 0}
                            ]
                        },
                        {
                            "id": "gem_enh",
                            "socket": 4,
                            "colour": "D",
                            "support": true,
                            "name": "",
                            "typeLine": "Enhance Support",
                            "baseType": "Enhance Support",
                            "frameType": 4,
                            "properties": [
                                {"name": "Exceptional, Support", "values": [], "displayMode": 0},
                                {"name": "Level", "values": [["4 (Max)", 0]], "displayMode": 0}
                            ]
                        }
                    ]
                },
                {
                    "id": "swap_wep",
                    "name": "Swap Wand",
                    "typeLine": "Profane Wand",
                    "baseType": "Profane Wand",
                    "frameType": 2,
                    "inventoryId": "Weapon2",
                    "explicitMods": [
                        "+2 to Level of all Cold Skill Gems"
                    ]
                },
                {
                    "id": "ring3_item",
                    "name": "Nameless Band",
                    "typeLine": "Amethyst Ring",
                    "baseType": "Amethyst Ring",
                    "frameType": 2,
                    "inventoryId": "Ring3",
                    "explicitMods": ["+35% to Chaos Resistance"]
                },
                {
                    "id": "trinket1",
                    "name": "Thief's Charm",
                    "typeLine": "Thieves' Trinket",
                    "baseType": "Thieves' Trinket",
                    "frameType": 2,
                    "inventoryId": "Trinket",
                    "explicitMods": ["2% chance in Heist to receive Divine Orbs instead of Chaos Orbs"]
                }
            ]
        }"#;
        let passive_json = r#"{
            "hashes": [17380, 43902, 99999],
            "mastery_effects": {"17380": 38814},
            "skill_overrides": {
                "99999": {"stats": ["+1 to Level of all non-Exceptional Support Gems"]}
            },
            "items": []
        }"#;

        let mut snap = parse_character_items_response(items_json, "DweatideBrand").expect("parse");
        let parsed_passives = parse_passive_skills_response(passive_json).expect("passives");
        snap.passive_jewels = parsed_passives.jewels;
        snap.passive_global_mods = parsed_passives.global_mods;
        snap.has_third_ring_slot = parsed_passives.has_third_ring_slot;
        assert!(snap.has_third_ring_slot, "Node 43902 (The Unseen Hand) must unlock Ring3");
        assert!(snap.has_third_ring_visible());
        assert_eq!(snap.item_in_slot("Ring3").map(|r| r.name.as_str()), Some("Nameless Band"));
        assert!(snap.has_trinket_equipped());
        assert_eq!(snap.item_in_slot("Trinket").map(|t| t.name.as_str()), Some("Thief's Charm"));

        // 1. Taryn's Shiver: Quality augmented blue, Physical Damage default white, Weapon Range split, `(gem)` requirement suffix
        let staff = snap.item_in_slot("Weapon").expect("staff");
        assert_eq!(
            staff.tooltip.styled_properties[1],
            vec![
                TooltipSpan { text: "Quality: ".into(), style: TooltipSpanStyle::Label },
                TooltipSpan { text: "+20%".into(), style: TooltipSpanStyle::Augmented },
            ]
        );
        assert_eq!(
            staff.tooltip.styled_properties[2],
            vec![
                TooltipSpan { text: "Physical Damage: ".into(), style: TooltipSpanStyle::Label },
                TooltipSpan { text: "71-147".into(), style: TooltipSpanStyle::Default },
            ]
        );
        assert_eq!(
            staff.tooltip.styled_properties[3],
            vec![
                TooltipSpan { text: "Weapon Range: ".into(), style: TooltipSpanStyle::Label },
                TooltipSpan { text: "1.3".into(), style: TooltipSpanStyle::Default },
                TooltipSpan { text: " metres".into(), style: TooltipSpanStyle::Label },
            ]
        );
        assert_eq!(
            staff.tooltip.requirements[0],
            "Requires Level 72 (gem), 113 Str, 100 Dex (gem), 113 Int"
        );
        assert!(
            !staff.tooltip.properties.iter().any(|p| p.starts_with("Item Level")),
            "Item Level must stay cleanly separated from Properties"
        );

        // 2. Grim Brow: BOTH Quality and Energy Shield highlighted augmented blue!
        let helm = snap.item_in_slot("Helm").expect("helm");
        assert_eq!(
            helm.tooltip.styled_properties[1],
            vec![
                TooltipSpan { text: "Energy Shield: ".into(), style: TooltipSpanStyle::Label },
                TooltipSpan { text: "399".into(), style: TooltipSpanStyle::Augmented },
            ]
        );

        // 3. Cold Snap of Power / Vaal Cold Snap: exact Vaal title swap, Twice Corrupted, and Level 29 + 59% Quality breakdown!
        let body = snap.item_in_slot("BodyArmour").expect("body");
        let cold_snap = &body.socketed_items[0];
        assert_eq!(cold_snap.tooltip.display_title_override, "Cold Snap of Power");
        assert_eq!(cold_snap.tooltip.hybrid_title, "Vaal Cold Snap");
        assert!(cold_snap.twice_corrupted);
        let cs_bonuses = compute_socketed_gem_bonuses(&snap, body, cold_snap, false);
        assert_eq!(cs_bonuses.base_level, 21);
        assert!(cs_bonuses.is_max_level);
        assert_eq!(cs_bonuses.item_levels, 2, "+2 AoE from BodyArmour");
        assert_eq!(cs_bonuses.support_levels, 0, "group 0 has no Empower");
        assert_eq!(
            cs_bonuses.global_levels, 6,
            "+4 Taryn's Shiver + 1 Ashes + 1 Cold Mastery (and NOT Weapon2!)"
        );
        assert_eq!(cs_bonuses.effective_level(), 29);
        assert_eq!(cs_bonuses.global_quality, 29, "+29% Ashes of the Stars");
        assert_eq!(cs_bonuses.socket_colour_quality, 10, "Blue gem in Blue socket");
        let expanded = apply_gem_bonuses_to_styled_properties(
            cold_snap.tooltip.styled_properties.clone(),
            &cs_bonuses,
        );
        let expanded_plain: Vec<String> = expanded.iter().map(|l| styled_line_to_plain(l)).collect();
        assert_eq!(
            expanded_plain,
            vec![
                "Critical, Spell, AoE, Duration, Vaal, Cold",
                "Level: 29",
                "21 Levels from Gem (Max)",
                "+2 Levels from Item",
                "+6 Levels from Global Modifiers",
                "Cost: 21 Mana",
                "Quality: +20%",
                "+29% Quality from Global Modifiers",
                "+10% Quality from Socket Colour",
            ]
        );
        // Verify augmented blue on Level 29 & bonuses, white on `21 Levels from Gem (Max)`
        assert_eq!(expanded[1][1].style, TooltipSpanStyle::Augmented);
        assert_eq!(expanded[2][0].style, TooltipSpanStyle::Default);
        assert_eq!(expanded[3][0].style, TooltipSpanStyle::Augmented);
        assert_eq!(expanded[4][0].style, TooltipSpanStyle::Augmented);
        assert_eq!(expanded[7][0].style, TooltipSpanStyle::Augmented);
        assert_eq!(expanded[8][0].style, TooltipSpanStyle::Augmented);

        // 4. Inspiration Support: gets +1 from Runegraft of Gemcraft (non-Exceptional Support) & +10% Socket Colour,
        //    and ZERO levels/quality from Ashes/Taryn's/Cold Mastery/BodyArmour AoE!
        let insp = &body.socketed_items[1];
        let insp_bonuses = compute_socketed_gem_bonuses(&snap, body, insp, false);
        assert_eq!(insp_bonuses.item_levels, 0);
        assert_eq!(insp_bonuses.global_levels, 1, "Runegraft of Gemcraft applies to non-Exceptional support");
        assert_eq!(insp_bonuses.global_quality, 0, "Ashes only affects active Skill Gems");
        assert_eq!(insp_bonuses.socket_colour_quality, 10, "Red gem in Red socket");

        // 5. Frostblink linked in group 1 with Empower Lv4 + Enhance Lv4:
        //    Empower is Exceptional so Runegraft does NOT boost it (stays Lv4 -> +3 Levels from Support Gems),
        //    Enhance stays Lv4 -> +24% Quality from Support Gems!
        let fb = &body.socketed_items[2];
        let fb_bonuses = compute_socketed_gem_bonuses(&snap, body, fb, false);
        assert_eq!(fb_bonuses.support_levels, 3, "Empower Lv4 -> +3 Levels from Support Gems");
        assert_eq!(fb_bonuses.support_quality, 24, "Enhance Lv4 -> +24% Quality from Support Gems");
        assert_eq!(fb_bonuses.item_levels, 2, "+2 AoE from BodyArmour");
        assert_eq!(fb_bonuses.global_levels, 6);
        assert_eq!(fb_bonuses.effective_level(), 31);
        assert_eq!(fb_bonuses.global_quality, 29);
        assert_eq!(fb_bonuses.socket_colour_quality, 10);
    }

    #[test]
    fn parse_character_items_collects_equipped_viscera_from_items_and_wickerman() {
        let json = r#"{
            "character": {"name": "WickExile", "league": "Covens", "class": "Elementalist", "level": 97},
            "items": [
                {
                    "id": "helm1",
                    "inventoryId": "Helm",
                    "name": "Crown of Eyes",
                    "typeLine": "Hubris Circlet",
                    "baseType": "Hubris Circlet",
                    "frameType": 3
                },
                {
                    "id": "visc_leg",
                    "inventoryId": "VisceraLeg",
                    "name": "",
                    "typeLine": "Greater Arachnid Leg",
                    "baseType": "Greater Arachnid Leg",
                    "frameType": 15,
                    "ilvl": 84,
                    "properties": [{"name": "Lower Limb", "values": [], "displayMode": 0}],
                    "implicitMods": ["Immune to Hinder"]
                },
                {
                    "id": "visc_head",
                    "inventoryId": "VisceraHead",
                    "name": "",
                    "typeLine": "Greater Shaper's Head",
                    "baseType": "Greater Shaper's Head",
                    "frameType": 15,
                    "ilvl": 85,
                    "properties": [{"name": "Head", "values": [], "displayMode": 0}],
                    "implicitMods": [
                        {
                            "description": "Utility Flasks gain 2 Charges every 3 seconds",
                            "domain": "implicit",
                            "hash": "stat.implicit.stat_123456",
                            "mods": [{"magnitudes": [{"min": "1", "max": "2"}]}]
                        }
                    ]
                },
                {
                    "id": "bag_visc",
                    "inventoryId": "MainInventory",
                    "name": "",
                    "typeLine": "Lesser Pocked Leg",
                    "baseType": "Lesser Pocked Leg",
                    "frameType": 15,
                    "implicitMods": ["5% increased Armour"]
                }
            ],
            "wickerman": [
                {
                    "id": "visc_body",
                    "name": "",
                    "typeLine": "Lesser Champion's Banner",
                    "baseType": "Lesser Champion's Banner",
                    "frameType": 15,
                    "ilvl": 78,
                    "properties": [{"name": "Torso", "values": [], "displayMode": 0}],
                    "implicitMods": ["Enemies near your Banner take 5% increased Cold Damage"]
                },
                {
                    "id": "visc_head",
                    "inventoryId": "VisceraHead",
                    "name": "",
                    "typeLine": "Greater Shaper's Head",
                    "baseType": "Greater Shaper's Head",
                    "frameType": 15
                },
                {
                    "id": "visc_arm",
                    "inventoryId": "VisceraArm",
                    "name": "",
                    "typeLine": "Greater Scorched Arm",
                    "baseType": "Greater Scorched Arm",
                    "frameType": 15,
                    "ilvl": 83,
                    "properties": [{"name": "Upper Limb", "values": [], "displayMode": 0}],
                    "implicitMods": ["Ignites you inflict deal Damage 12% Faster"]
                }
            ]
        }"#;

        let snap = parse_character_items_response(json, "Fallback").unwrap();
        assert_eq!(snap.equipped.len(), 1);
        assert_eq!(snap.equipped[0].id, "helm1");

        // All 4 equipped Viscera collected, deduped, MainInventory excluded, sorted Head->Body->Arm->Leg
        assert_eq!(snap.viscera.len(), 4);
        let slots: Vec<&str> = snap.viscera.iter().map(|v| v.inventory_id.as_str()).collect();
        assert_eq!(slots, vec!["VisceraHead", "VisceraBody", "VisceraArm", "VisceraLeg"]);
        assert_eq!(snap.viscera[0].name, "Greater Shaper's Head");
        assert_eq!(snap.viscera[1].name, "Lesser Champion's Banner");
        assert_eq!(snap.viscera[2].name, "Greater Scorched Arm");
        assert_eq!(snap.viscera[3].name, "Greater Arachnid Leg");
        assert_eq!(
            snap.viscera[0].tooltip.implicit_mods,
            vec!["Utility Flasks gain 2 Charges every 3 seconds"]
        );
        assert_eq!(
            snap.viscera[0].tooltip.mod_meta[0].trade_hash.as_deref(),
            Some("implicit.stat_123456")
        );
    }
}
