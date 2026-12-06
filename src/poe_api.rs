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
    identified: bool,
    mirrored: bool,
    split: bool,
    fractured: bool,
    synthesised: bool,
    is_relic: bool,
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

/// Rich in-game Path of Exile item tooltip metadata parsed directly from GGG's stash/character APIs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemTooltipData {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sec_descr_text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enchant_mods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub implicit_mods: Vec<String>,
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hybrid_title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hybrid_properties: Vec<String>,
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
}

impl ItemTooltipData {
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty()
            && self.requirements.is_empty()
            && self.sec_descr_text.is_empty()
            && self.enchant_mods.is_empty()
            && self.implicit_mods.is_empty()
            && self.fractured_mods.is_empty()
            && self.explicit_mods.is_empty()
            && self.crafted_mods.is_empty()
            && self.veiled_mods.is_empty()
            && self.crucible_mods.is_empty()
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
}

/// Parses both GGG 3.29+ `ItemMod` objects (`{"description": "...", "flags": {"fractured": true, ...}}`)
/// and legacy plain string modifiers seamlessly.
fn parse_item_mod_value(v: &serde_json::Value) -> Option<ParsedItemMod> {
    if let Some(s) = v.as_str() {
        return Some(ParsedItemMod {
            text: s.to_string(),
            fractured: false,
            crafted: false,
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
    Some(ParsedItemMod {
        text,
        fractured,
        crafted,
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
                            Some(RawProperty {
                                name: pname,
                                values,
                                display_mode,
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
    let enchant_mods = parse_str_arr("enchantMods");
    let mut implicit_mods = parse_str_arr("implicitMods");
    let scourge_mods = parse_str_arr("scourgeMods");
    if !scourge_mods.is_empty() {
        implicit_mods.extend(scourge_mods);
    }
    let utility_mods = parse_str_arr("utilityMods");
    let mutated_mods = parse_str_arr("mutatedMods");
    let mut fractured_mods = parse_str_arr("fracturedMods");
    let mut explicit_mods = Vec::new();
    let mut crafted_mods = parse_str_arr("craftedMods");
    let veiled_mods = parse_str_arr("veiledMods");
    let crucible_mods = parse_str_arr("crucibleMods");
    for m in parse_typed_mods("explicitMods") {
        if m.fractured {
            fractured_mods.push(m.text);
        } else if m.crafted {
            crafted_mods.push(m.text);
        } else {
            explicit_mods.push(m.text);
        }
    }
    // Vaal / Hybrid Skill Gems carry secondary skill metadata under `hybrid`.
    let mut hybrid_title = String::new();
    let mut hybrid_properties = Vec::new();
    let mut hybrid_sec_descr = String::new();
    let mut hybrid_explicit_mods = Vec::new();
    if let Some(hyb) = obj.get("hybrid").and_then(|h| h.as_object()) {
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
        identified,
        mirrored,
        split,
        fractured,
        synthesised,
        is_relic,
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
    limiter: GggRateLimiter,
}

impl PoeApiClient {
    pub fn new(limiter: GggRateLimiter) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .context("Failed to initialize HTTP client")?;
        Ok(Self { http, limiter })
    }

    pub fn limiter(&self) -> &GggRateLimiter {
        &self.limiter
    }

    async fn get_text_with_cookie(
        &self,
        url: &str,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<String> {
        let sess = poesessid.trim();
        if sess.is_empty() {
            bail!("POESESSID is empty — open Settings and sign in with Path of Exile.");
        }

        for attempt in 0..4 {
            if !self.limiter.acquire_cancellable(cancel).await {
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
            self.limiter.record_response_headers(resp.headers(), status);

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
        let body = self.get_text_with_cookie(&url, poesessid, None).await?;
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
        let body = self.get_text_with_cookie(&url, poesessid, cancel).await?;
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
        let items_body = self.get_text_with_cookie(&items_url, poesessid, None).await?;
        let mut snap = parse_character_items_response(&items_body, ch)?;

        let passive_url = format!(
            "{POE_BASE_URL}/character-window/get-passive-skills?accountName={enc_acct}&realm={enc_realm}&character={enc_char}"
        );
        let passive_warn = match self.get_text_with_cookie(&passive_url, poesessid, None).await {
            Ok(body) => match parse_passive_jewels_response(&body) {
                Ok(jewels) => {
                    snap.passive_jewels = jewels;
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

    let equipped: Vec<CharacterItem> = root
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_raw_item)
                .filter(|raw| is_equipped_inventory_slot(&raw.inventory_id))
                .map(raw_to_character_item)
                .collect()
        })
        .unwrap_or_default();

    Ok(CharacterGearSnapshot {
        character_name,
        league,
        class,
        level,
        fetched_at: chrono::Utc::now(),
        equipped,
        passive_jewels: Vec::new(),
    })
}

pub fn parse_passive_jewels_response(body: &str) -> Result<Vec<CharacterItem>> {
    let root: serde_json::Value = serde_json::from_str(body).with_context(|| {
        format!(
            "Invalid get-passive-skills JSON: {}",
            truncate_preview(body, 140)
        )
    })?;
    check_ggg_error(&root, "get-passive-skills")?;

    let mut jewels: Vec<CharacterItem> = root
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_raw_item)
                .map(raw_to_character_item)
                .collect()
        })
        .unwrap_or_default();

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

    Ok(jewels)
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

    // Normalize Rare/Magic map display names so identical influenced/special maps group cleanly
    // instead of splitting by random rare names, while preserving Unique & Valdo map names!
    let display_name = if looks_like_map
        && matches!(raw.frame_type, 0..=2)
        && map_hint.as_deref() != Some("Valdo")
    {
        canonical_map_display_name(&clean_base, map_hint.as_deref(), map_tier, &display_name)
    } else {
        display_name
    };

    let tooltip = build_item_tooltip_data(&raw);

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
pub fn strip_poe_markup(input: &str) -> String {
    let base = strip_loc_tags(input);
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
    out.replace('\r', "").trim().to_string()
}

fn format_raw_property(prop: &RawProperty) -> Option<String> {
    let vals: Vec<String> = prop
        .values
        .iter()
        .filter_map(|v| {
            v.as_array()
                .and_then(|a| a.first())
                .and_then(|s| s.as_str())
                .map(strip_poe_markup)
                .filter(|s| !s.is_empty())
        })
        .collect();
    let raw_name = strip_loc_tags(&prop.name);
    if raw_name.trim().is_empty() && vals.is_empty() {
        return None;
    }
    if prop.display_mode == 3 || raw_name.contains("{0}") {
        let mut rendered = raw_name;
        for (i, val) in vals.iter().enumerate() {
            rendered = rendered.replace(&format!("{{{i}}}"), val);
        }
        return Some(strip_poe_markup(&rendered));
    }
    let name = strip_poe_markup(&raw_name);
    if vals.is_empty() {
        return Some(name);
    }
    if prop.display_mode == 1 {
        return Some(format!("{} {}", vals.join(", "), name));
    }
    Some(format!("{name}: {}", vals.join(", ")))
}

fn build_item_tooltip_data(raw: &RawPoeItem) -> ItemTooltipData {
    let mut properties: Vec<String> = raw
        .properties
        .iter()
        .filter_map(format_raw_property)
        .collect();
    if raw.ilvl > 0 && !matches!(raw.frame_type, 4..=6) {
        properties.push(format!("Item Level: {}", raw.ilvl));
    }

    let req_parts: Vec<String> = raw
        .requirements
        .iter()
        .filter_map(|req| {
            let val = req
                .values
                .first()
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|s| s.as_str())
                .map(strip_poe_markup)?;
            let rname = strip_poe_markup(&req.name);
            if rname.eq_ignore_ascii_case("Level") {
                Some(format!("Level {val}"))
            } else {
                Some(format!("{val} {rname}"))
            }
        })
        .collect();
    let requirements = if req_parts.is_empty() {
        Vec::new()
    } else {
        vec![format!("Requires {}", req_parts.join(", "))]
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

    let hybrid_properties: Vec<String> = raw
        .hybrid_properties
        .iter()
        .filter_map(format_raw_property)
        .collect();

    ItemTooltipData {
        properties,
        requirements,
        sec_descr_text,
        enchant_mods: clean_vec(&raw.enchant_mods),
        implicit_mods,
        fractured_mods: clean_vec(&raw.fractured_mods),
        explicit_mods,
        crafted_mods: clean_vec(&raw.crafted_mods),
        veiled_mods: clean_vec(&raw.veiled_mods),
        crucible_mods: clean_vec(&raw.crucible_mods),
        hybrid_title: strip_poe_markup(&raw.hybrid_title),
        hybrid_properties,
        hybrid_sec_descr: strip_poe_markup(&raw.hybrid_sec_descr),
        hybrid_explicit_mods: clean_vec(&raw.hybrid_explicit_mods),
        flavour_text: clean_vec(&raw.flavour_text),
        descr_text,
        card_art,
        card_reward_raw,
    }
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

fn extract_mageblood_flask_count(mods: &[String]) -> Option<u8> {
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
        assert_eq!(
            items[1].tooltip.properties,
            vec!["Lasts 6.00 Seconds", "Item Level: 84"]
        );
        assert_eq!(items[1].tooltip.requirements, vec!["Requires Level 4"]);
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
}
