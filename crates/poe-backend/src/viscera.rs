use anyhow::{anyhow, bail, Context, Result};
use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::io::Read;

use crate::poe_api::{CharacterItem, ItemModMeta, ItemTooltipData};
use crate::pricing::PriceTable;

/// Official Wickerman Viscera base types mapped to their canonical GGG slot (`VisceraHead`,
/// `VisceraBody`, `VisceraArm`, `VisceraLeg`). Kept sorted alphabetically in lowercase for
/// zero-allocation binary search.
const WICKERMAN_BASE_SLOTS: &[(&str, &str)] = &[
    ("adherent's crown", "VisceraHead"),
    ("al-hezmin's head", "VisceraHead"),
    ("ancestor's club", "VisceraArm"),
    ("arachnid egg sac", "VisceraBody"),
    ("arachnid fangs", "VisceraHead"),
    ("arachnid leg", "VisceraLeg"),
    ("aristocrat's torso", "VisceraBody"),
    ("armoured leg", "VisceraLeg"),
    ("artificial appendage", "VisceraArm"),
    ("bandit rogue's head", "VisceraHead"),
    ("bandit warrior's head", "VisceraHead"),
    ("bandit witch's head", "VisceraHead"),
    ("baran's head", "VisceraHead"),
    ("bat's wings", "VisceraBody"),
    ("bear head", "VisceraHead"),
    ("blackened lungs", "VisceraBody"),
    ("blackguard's leg", "VisceraLeg"),
    ("blazing skull", "VisceraHead"),
    ("bloodied arm", "VisceraArm"),
    ("boar head", "VisceraHead"),
    ("bonestalker's ribcage", "VisceraBody"),
    ("broken bust", "VisceraHead"),
    ("brute's arm", "VisceraArm"),
    ("calcified leg", "VisceraLeg"),
    ("captain's leg", "VisceraLeg"),
    ("carved haunches", "VisceraLeg"),
    ("champion's banner", "VisceraBody"),
    ("chaos golem's core", "VisceraBody"),
    ("charred leg", "VisceraLeg"),
    ("chimera's head", "VisceraHead"),
    ("chimeral eye", "VisceraHead"),
    ("chitinous leg", "VisceraLeg"),
    ("coagulated essence", "VisceraLeg"),
    ("cobra tail", "VisceraLeg"),
    ("conjoined hound head", "VisceraHead"),
    ("constrictor's head", "VisceraHead"),
    ("construct's head", "VisceraHead"),
    ("corrupted carapace", "VisceraBody"),
    ("coven queen's crown", "VisceraHead"),
    ("crescent blade", "VisceraArm"),
    ("crustacean's claw", "VisceraArm"),
    ("cutthroat's head", "VisceraHead"),
    ("defaced bust", "VisceraHead"),
    ("desert queen's crown", "VisceraHead"),
    ("desert sword", "VisceraArm"),
    ("despot's fist", "VisceraArm"),
    ("dessicated head", "VisceraHead"),
    ("devourer's antenna", "VisceraArm"),
    ("diseased wing", "VisceraBody"),
    ("distended stomach", "VisceraBody"),
    ("drox's head", "VisceraHead"),
    ("eater of worlds' head", "VisceraHead"),
    ("elder's head", "VisceraHead"),
    ("elemental essence", "VisceraBody"),
    ("engorged eye", "VisceraHead"),
    ("enslaver's head", "VisceraHead"),
    ("eradicator's head", "VisceraHead"),
    ("flaming furnace", "VisceraBody"),
    ("flaming goat hoof", "VisceraLeg"),
    ("flaming ribbon", "VisceraArm"),
    ("flayed arm", "VisceraArm"),
    ("flayed visage", "VisceraHead"),
    ("flesh-fused lantern", "VisceraArm"),
    ("galvanic tentacle", "VisceraLeg"),
    ("gargantuan claws", "VisceraArm"),
    ("gelid fangs", "VisceraHead"),
    ("gemling torso", "VisceraBody"),
    ("general's head", "VisceraHead"),
    ("ghostly claw", "VisceraArm"),
    ("gladiator's heart", "VisceraBody"),
    ("goatman's horn", "VisceraHead"),
    ("golden ankh", "VisceraArm"),
    ("golemic stone", "VisceraBody"),
    ("hag's head", "VisceraHead"),
    ("hag's stomach", "VisceraBody"),
    ("hallowed descry", "VisceraBody"),
    ("heretical tome", "VisceraArm"),
    ("hollowed skull", "VisceraHead"),
    ("hydra's head", "VisceraHead"),
    ("incarnation of dread's head", "VisceraHead"),
    ("incarnation of fear's head", "VisceraHead"),
    ("incarnation of neglect's cube", "VisceraArm"),
    ("infected leg", "VisceraLeg"),
    ("infested torso", "VisceraBody"),
    ("inquisitor's claw", "VisceraArm"),
    ("inquisitor's head", "VisceraHead"),
    ("justicar's helm", "VisceraHead"),
    ("king crab's claw", "VisceraArm"),
    ("lion's claws", "VisceraArm"),
    ("lithic haunches", "VisceraLeg"),
    ("lunar bow", "VisceraArm"),
    ("mariner's tricorne", "VisceraHead"),
    ("maven's orrery", "VisceraBody"),
    ("minotaur's head", "VisceraHead"),
    ("molten core", "VisceraBody"),
    ("necromancer's mask", "VisceraHead"),
    ("nightmarish book of depravity", "VisceraArm"),
    ("nightmarish core of the unbreakable", "VisceraBody"),
    ("nightmarish head of uhtred", "VisceraHead"),
    ("nightmarish wings of catarina", "VisceraBody"),
    ("nightmarish wings of lycia", "VisceraBody"),
    ("noble's head", "VisceraHead"),
    ("ornate torso", "VisceraBody"),
    ("osseous scythe", "VisceraArm"),
    ("osseous talon", "VisceraArm"),
    ("overseer's whip", "VisceraArm"),
    ("phoenix's head", "VisceraHead"),
    ("pit fighter's helm", "VisceraHead"),
    ("poacher's leg", "VisceraLeg"),
    ("pocked arm", "VisceraArm"),
    ("pocked leg", "VisceraLeg"),
    ("primate foot", "VisceraLeg"),
    ("prosthetic leg", "VisceraLeg"),
    ("purifier's head", "VisceraHead"),
    ("ravenous skull", "VisceraHead"),
    ("resplendent sceptre", "VisceraArm"),
    ("scarecrow's pitchfork", "VisceraArm"),
    ("scholar's arm", "VisceraArm"),
    ("scholar's leg", "VisceraLeg"),
    ("scorched arm", "VisceraArm"),
    ("scorpion stinger", "VisceraBody"),
    ("scout's bow", "VisceraArm"),
    ("sea witch's tentacle", "VisceraLeg"),
    ("searing exarch's descry", "VisceraBody"),
    ("severed rhoa head", "VisceraHead"),
    ("severed scythe-hand", "VisceraArm"),
    ("severed stinger", "VisceraBody"),
    ("shaper's head", "VisceraHead"),
    ("siren's tentacle", "VisceraLeg"),
    ("sirus' head", "VisceraHead"),
    ("skeletal archer's arm", "VisceraArm"),
    ("skeletal beast leg", "VisceraLeg"),
    ("skeletal tail", "VisceraLeg"),
    ("skeletal warrior's leg", "VisceraLeg"),
    ("skeleton wheel", "VisceraLeg"),
    ("smouldering leg", "VisceraLeg"),
    ("smuggler's hand", "VisceraArm"),
    ("solar shield", "VisceraArm"),
    ("soldier's head", "VisceraHead"),
    ("spectral hood", "VisceraHead"),
    ("spider queen's head", "VisceraHead"),
    ("spiked carapace", "VisceraBody"),
    ("spined claws", "VisceraArm"),
    ("stag head", "VisceraHead"),
    ("statue leg", "VisceraLeg"),
    ("sun-bleached breastplate", "VisceraBody"),
    ("swordmaster's blade", "VisceraArm"),
    ("templar banner", "VisceraBody"),
    ("templar skull", "VisceraHead"),
    ("terrifying maw", "VisceraHead"),
    ("thaumaturge's head", "VisceraHead"),
    ("totemic visage", "VisceraHead"),
    ("ursine flesh", "VisceraBody"),
    ("vaal appendage", "VisceraArm"),
    ("venarius' scripture", "VisceraArm"),
    ("vendigo claws", "VisceraArm"),
    ("veritania's head", "VisceraHead"),
    ("voidbearer's leg", "VisceraLeg"),
    ("voltaic apparatus", "VisceraHead"),
    ("voltaic skull", "VisceraHead"),
    ("vulture's gut", "VisceraBody"),
    ("warden's arm", "VisceraArm"),
    ("witch's head", "VisceraHead"),
    ("wraith claws", "VisceraArm"),
];

/// Resolves the canonical GGG Wickerman slot (`VisceraHead`, `VisceraBody`, `VisceraArm`,
/// `VisceraLeg`) for any Viscera name (handling `Greater ` and `Lesser ` prefixes automatically).
pub fn viscera_slot_for_name(raw_name: &str) -> Option<&'static str> {
    let (base, _) = poe_core::item_helpers::split_viscera_trade_type(raw_name);
    let key = base.trim().to_ascii_lowercase();
    if let Ok(idx) = WICKERMAN_BASE_SLOTS.binary_search_by_key(&key.as_str(), |(k, _)| *k) {
        return Some(WICKERMAN_BASE_SLOTS[idx].1);
    }
    // Fallback if an unknown prefix (e.g. "Experimental ...") precedes a known base
    for (known, slot) in WICKERMAN_BASE_SLOTS {
        if key.ends_with(known) {
            return Some(slot);
        }
    }
    None
}

/// Canonical Wickerman Viscera equipment slot shared across API parsing, Trade queries, and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VisceraSlot {
    Head,
    Body,
    Arm,
    Leg,
}

impl VisceraSlot {
    pub fn from_slot_id(slot_id: &str) -> Option<Self> {
        if slot_id.eq_ignore_ascii_case("VisceraHead") {
            Some(Self::Head)
        } else if slot_id.eq_ignore_ascii_case("VisceraBody") {
            Some(Self::Body)
        } else if slot_id.eq_ignore_ascii_case("VisceraArm") {
            Some(Self::Arm)
        } else if slot_id.eq_ignore_ascii_case("VisceraLeg") {
            Some(Self::Leg)
        } else {
            None
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label.trim().to_ascii_lowercase().as_str() {
            "head" | "viscerahead" | "wickerman head" => Some(Self::Head),
            "torso" | "body" | "viscerabody" | "wickerman torso" => Some(Self::Body),
            "upper limb" | "arm" | "visceraarm" | "wickerman upper limb" => Some(Self::Arm),
            "lower limb" | "leg" | "visceraleg" | "wickerman lower limb" => Some(Self::Leg),
            _ => None,
        }
    }

    pub const fn slot_id(self) -> &'static str {
        match self {
            Self::Head => "VisceraHead",
            Self::Body => "VisceraBody",
            Self::Arm => "VisceraArm",
            Self::Leg => "VisceraLeg",
        }
    }

    pub const fn property_line(self) -> &'static str {
        match self {
            Self::Head => "Head",
            Self::Body => "Torso",
            Self::Arm => "Upper Limb",
            Self::Leg => "Lower Limb",
        }
    }

    pub const fn trade_category(self) -> &'static str {
        match self {
            Self::Head => "viscera.head",
            Self::Body => "viscera.body",
            Self::Arm => "viscera.arm",
            Self::Leg => "viscera.leg",
        }
    }

    pub const fn sort_order(self) -> u8 {
        match self {
            Self::Head => 0,
            Self::Body => 1,
            Self::Arm => 2,
            Self::Leg => 3,
        }
    }
}

/// Maps a canonical Viscera slot ID to its authentic in-game tooltip property line.
pub fn viscera_property_for_slot(slot_id: &str) -> &'static str {
    VisceraSlot::from_slot_id(slot_id)
        .map(VisceraSlot::property_line)
        .unwrap_or("Viscera")
}

/// Maps a slot label or PoE property line (`Head`, `Torso`, `Body`, `Upper Limb`, `Arm`,
/// `Lower Limb`, `Leg`) to its canonical GGG slot ID (`VisceraHead`..`VisceraLeg`).
pub fn canonical_viscera_slot(label: &str) -> Option<&'static str> {
    VisceraSlot::from_label(label).map(VisceraSlot::slot_id)
}

/// Searchable dropdown entry built from live `poe.ninja` `Viscera` price rows.
#[derive(Debug, Clone)]
pub struct VisceraCatalogMatch {
    pub name: String,
    pub variant: String,
    pub slot_id: &'static str,
    pub slot_label: &'static str,
    pub chaos: f64,
}

/// Searches `prices` (`category == "Viscera"`) across Viscera name, implicit mod variant, and
/// Wickerman slot (`Head`/`Body`/`Arm`/`Leg`). Returns top matches ordered by relevance and price.
pub fn search_viscera_catalog(
    prices: &PriceTable,
    query: &str,
    limit: usize,
) -> Vec<VisceraCatalogMatch> {
    let q = query.trim().to_ascii_lowercase();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(u8, f64, VisceraCatalogMatch)> = Vec::new();

    for rows in prices.by_name.values() {
        for e in rows {
            if e.category != "Viscera" || e.name.trim().is_empty() {
                continue;
            }
            let slot_id = viscera_slot_for_name(&e.name).unwrap_or("Viscera");
            let slot_label = poe_core::item_helpers::friendly_slot_label(slot_id);
            let name_l = e.name.to_ascii_lowercase();
            let var_l = e.variant.to_ascii_lowercase();
            let slot_l = slot_label.to_ascii_lowercase();
            let prop_l = viscera_property_for_slot(slot_id).to_ascii_lowercase();

            if !tokens.is_empty()
                && !tokens.iter().all(|tok| {
                    name_l.contains(tok)
                        || var_l.contains(tok)
                        || slot_l.contains(tok)
                        || prop_l.contains(tok)
                })
            {
                continue;
            }

            let rank = if q.is_empty() {
                2
            } else if name_l == q {
                0
            } else if name_l.starts_with(&q) {
                1
            } else if name_l.contains(&q) {
                2
            } else {
                3
            };

            scored.push((
                rank,
                e.chaos,
                VisceraCatalogMatch {
                    name: e.name.clone(),
                    variant: e.variant.clone(),
                    slot_id,
                    slot_label,
                    chaos: e.chaos,
                },
            ));
        }
    }

    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| a.2.name.cmp(&b.2.name))
            .then_with(|| a.2.variant.cmp(&b.2.variant))
    });
    scored.truncate(limit);
    scored.into_iter().map(|(_, _, m)| m).collect()
}

/// Deterministic 64-bit FNV-1a hash for stable manual/imported Viscera item IDs so re-pasting the
/// same item keeps its saved Trade price & Paid cost while replacing it triggers an upgrade event.
fn fnv1a_64(input: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn make_manual_viscera_id(slot_id: &str, name: &str, implicit_mods: &[String]) -> String {
    let mut sig = String::with_capacity(128);
    sig.push_str(&slot_id.to_ascii_lowercase());
    sig.push('|');
    sig.push_str(&name.trim().to_ascii_lowercase());
    for m in implicit_mods {
        sig.push('|');
        sig.push_str(&m.trim().to_ascii_lowercase());
    }
    format!("manual_visc:{slot_id}:{:016x}", fnv1a_64(&sig))
}

/// Constructs an equipped `CharacterItem` from a selected `poe.ninja` catalog entry.
pub fn build_viscera_from_catalog(
    entry: &VisceraCatalogMatch,
    icon: String,
) -> CharacterItem {
    let implicit_mods: Vec<String> = if entry.variant.trim().is_empty() {
        Vec::new()
    } else {
        entry
            .variant
            .split(" / ")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let id = make_manual_viscera_id(entry.slot_id, &entry.name, &implicit_mods);
    make_viscera_character_item(
        id,
        entry.slot_id.to_string(),
        entry.name.clone(),
        0,
        false,
        implicit_mods,
        Vec::new(),
        icon,
    )
}

#[allow(clippy::too_many_arguments)]
fn make_viscera_character_item(
    id: String,
    slot_id: String,
    name: String,
    ilvl: u16,
    corrupted: bool,
    implicit_mods: Vec<String>,
    mod_meta: Vec<ItemModMeta>,
    icon: String,
) -> CharacterItem {
    let prop = viscera_property_for_slot(&slot_id).to_string();
    CharacterItem {
        id,
        name: name.clone(),
        type_line: name.clone(),
        base_type: name,
        frame_type: 15,
        ilvl,
        w: 1,
        h: 1,
        x: 0,
        y: 0,
        inventory_id: slot_id,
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
        links: 0,
        socket_index: None,
        gem_colour: String::new(),
        is_support: false,
        is_abyss_jewel: false,
        gem_level: None,
        gem_quality: None,
        icon,
        tooltip: ItemTooltipData {
            properties: vec![prop],
            implicit_mods,
            mod_meta,
            descr_text: "Take this to the Wickerman in a town or hideout to attach it."
                .to_string(),
            ..Default::default()
        },
        socketed_items: Vec::new(),
    }
}

/// Cleans Path of Exile `Ctrl+Alt+C` inline roll range annotations such as `+6(5-7)` -> `+6`
/// while extracting `(roll_min, roll_max)` for Trade pricing bounds.
fn strip_advanced_roll_ranges(line: &str) -> (String, Option<(f64, f64)>) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut first_bounds: Option<(f64, f64)> = None;
    let mut i = 0usize;

    while i < len {
        if bytes[i] == b'('
            && i > 0
            && (bytes[i - 1].is_ascii_digit() || bytes[i - 1] == b'.')
        {
            if let Some(close_rel) = line[i + 1..].find(')') {
                let inner = &line[i + 1..i + 1 + close_rel];
                if let Some((a_s, b_s)) = inner.split_once('-') {
                    if let (Ok(a), Ok(b)) = (a_s.trim().parse::<f64>(), b_s.trim().parse::<f64>()) {
                        if first_bounds.is_none() {
                            first_bounds = Some((a.min(b), a.max(b)));
                        }
                        i = i + 1 + close_rel + 1;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    (out.trim().to_string(), first_bounds)
}

/// Returns true when raw pasted text looks like an in-game Path of Exile `Ctrl+C` Viscera copy.
pub fn looks_like_viscera_clipboard(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    if low.contains("item class: viscera") || low.contains("take this to the wickerman") {
        return true;
    }
    if trimmed.contains("--------") {
        for line in trimmed.lines().take(5) {
            if viscera_slot_for_name(line.trim()).is_some() {
                return true;
            }
        }
    }
    false
}

/// Parses an in-game Path of Exile `Ctrl+C` (or `Ctrl+Alt+C`) clipboard copy of a Viscera item.
pub fn parse_viscera_clipboard(raw: &str) -> Result<CharacterItem> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let sections: Vec<Vec<&str>> = normalized
        .split("--------")
        .map(|sec| {
            sec.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|lines| !lines.is_empty())
        .collect();

    if sections.is_empty() {
        bail!("Clipboard text is empty.");
    }

    let mut is_viscera_class = false;
    let mut name = String::new();
    for &line in &sections[0] {
        let low = line.to_ascii_lowercase();
        if let Some(cls) = low.strip_prefix("item class:") {
            if cls.trim() == "viscera" {
                is_viscera_class = true;
            } else {
                bail!("Clipboard item is not a Viscera (Item Class: {}).", cls.trim());
            }
            continue;
        }
        if low.starts_with("rarity:") {
            continue;
        }
        if name.is_empty() {
            name = line.to_string();
        }
    }

    if name.is_empty() {
        bail!("Could not find Viscera item name in pasted text.");
    }

    let mut slot_id: Option<&'static str> = None;
    let mut ilvl: u16 = 0;
    let mut corrupted = false;
    let mut implicit_mods: Vec<String> = Vec::new();
    let mut mod_meta: Vec<ItemModMeta> = Vec::new();

    for sec in sections.iter().skip(1) {
        if sec.len() == 1 {
            if let Some(s) = canonical_viscera_slot(sec[0]) {
                slot_id = Some(s);
                continue;
            }
        }
        for &line in sec {
            let low = line.to_ascii_lowercase();
            if let Some(rest) = low.strip_prefix("item level:") {
                if let Ok(v) = rest.trim().parse::<u16>() {
                    ilvl = v;
                }
                continue;
            }
            if low == "corrupted" {
                corrupted = true;
                continue;
            }
            if low.starts_with("take this to the wickerman")
                || low.starts_with("note:")
                || low.starts_with("unidentified")
                || low.starts_with('{')
                || (line.starts_with('(') && line.ends_with(')'))
            {
                continue;
            }
            if let Some(s) = canonical_viscera_slot(line) {
                if slot_id.is_none() {
                    slot_id = Some(s);
                    continue;
                }
            }
            let cleaned_line = line
                .strip_suffix(" (implicit)")
                .or_else(|| line.strip_suffix(" (mutated)"))
                .unwrap_or(line)
                .trim();
            let (clean, bounds) = strip_advanced_roll_ranges(cleaned_line);
            if !clean.is_empty() {
                if let Some((mn, mx)) = bounds {
                    mod_meta.push(ItemModMeta {
                        domain: "implicit".to_string(),
                        text: clean.clone(),
                        trade_hash: None,
                        roll_min: Some(mn),
                        roll_max: Some(mx),
                        tier: None,
                    });
                }
                implicit_mods.push(clean);
            }
        }
    }

    let resolved_slot = slot_id.or_else(|| viscera_slot_for_name(&name));
    if !is_viscera_class && resolved_slot.is_none() {
        bail!("Pasted text does not match a known Path of Exile Viscera item.");
    }
    let final_slot = resolved_slot.unwrap_or("Viscera");
    let id = make_manual_viscera_id(final_slot, &name, &implicit_mods);

    Ok(make_viscera_character_item(
        id,
        final_slot.to_string(),
        name,
        ilvl,
        corrupted,
        implicit_mods,
        mod_meta,
        String::new(),
    ))
}

/// Validates and converts a `pobb.in` share URL into its raw PoB export code URL
/// (`https://pobb.in/<id>/raw`). Strictly restricts host to `pobb.in` / `www.pobb.in`.
pub fn extract_pobb_in_raw_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let path = rest
        .strip_prefix("pobb.in/")
        .or_else(|| rest.strip_prefix("www.pobb.in/"))?;
    let id = path
        .split(['/', '?', '#'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)?;
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(format!("https://pobb.in/{id}/raw"))
}

/// Returns true when input looks like a raw base64+zlib Path of Building export code (`eNr...` / `eJz...`).
pub fn looks_like_pob_code(input: &str) -> bool {
    let t = input.trim();
    t.len() >= 48
        && !t.contains('\n')
        && !t.contains(' ')
        && (t.starts_with("eN") || t.starts_with("eJ"))
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'/' | b'='))
}

/// Zero-dependency URL-safe / standard Base64 decoder used for Path of Building export codes.
fn decode_base64_pob(raw: &str) -> Result<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_whitespace() || b == b'=' {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => bail!("Invalid base64 byte in PoB code"),
        };
        vals.push(v);
    }

    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0usize;
    while i + 1 < vals.len() {
        let a = vals[i];
        let b = vals[i + 1];
        out.push((a << 2) | (b >> 4));
        if i + 2 < vals.len() {
            let c = vals[i + 2];
            out.push((b << 4) | (c >> 2));
            if i + 3 < vals.len() {
                let d = vals[i + 3];
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Ok(out)
}

fn unescape_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle_dq = format!("{attr}=\"");
    if let Some(pos) = tag.find(&needle_dq) {
        let rest = &tag[pos + needle_dq.len()..];
        let end = rest.find('"')?;
        return Some(&rest[..end]);
    }
    let needle_sq = format!("{attr}='");
    if let Some(pos) = tag.find(&needle_sq) {
        let rest = &tag[pos + needle_sq.len()..];
        let end = rest.find('\'')?;
        return Some(&rest[..end]);
    }
    None
}

/// Strips PoB inline metadata braces at the start of mod lines (`{range:0.5}`, `{mutated}`,
/// `{tags:life}`, `{variant:1}`, `{crafted}`).
fn strip_pob_mod_braces(mut line: &str) -> &str {
    loop {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix('{') {
            if let Some(end) = rest.find('}') {
                line = &rest[end + 1..];
                continue;
            }
        }
        return t.trim();
    }
}

fn parse_pob_item_block(slot_id: &'static str, raw_body: &str) -> Option<CharacterItem> {
    let text = unescape_xml_entities(raw_body);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }

    let mut name = String::new();
    let mut ilvl: u16 = 0;
    let mut corrupted = false;
    let mut implicit_mods: Vec<String> = Vec::new();
    let mut implicits_idx: Option<(usize, usize)> = None;

    for (idx, &line) in lines.iter().enumerate() {
        let low = line.to_ascii_lowercase();
        if low.starts_with("rarity:") {
            continue;
        }
        if low.starts_with("unique id:")
            || low.starts_with("variant:")
            || low.starts_with("selected variant:")
            || low.starts_with("has alt variant:")
            || low.starts_with("league:")
            || low.starts_with("crafted:")
            || low.starts_with("prefix:")
            || low.starts_with("suffix:")
            || low.starts_with("quality:")
            || low.starts_with("sockets:")
            || low.starts_with("levelreq:")
        {
            continue;
        }
        if let Some(rest) = low.strip_prefix("item level:") {
            if let Ok(v) = rest.trim().parse::<u16>() {
                ilvl = v;
            }
            continue;
        }
        if let Some(rest) = low.strip_prefix("implicits:") {
            if let Ok(cnt) = rest.trim().parse::<usize>() {
                implicits_idx = Some((idx + 1, cnt));
            }
            continue;
        }
        if low == "corrupted" {
            corrupted = true;
            continue;
        }
        if name.is_empty() && implicits_idx.is_none() {
            name = line.to_string();
        }
    }

    if let Some((start, count)) = implicits_idx {
        for &line in lines.iter().skip(start).take(count) {
            let clean = strip_pob_mod_braces(line);
            if !clean.is_empty() && !clean.eq_ignore_ascii_case("corrupted") {
                implicit_mods.push(clean.to_string());
            }
        }
    }

    if name.is_empty() {
        return None;
    }
    let resolved_slot = if slot_id == "Viscera" {
        viscera_slot_for_name(&name).unwrap_or(slot_id)
    } else {
        slot_id
    };
    let id = make_manual_viscera_id(resolved_slot, &name, &implicit_mods);

    Some(make_viscera_character_item(
        id,
        resolved_slot.to_string(),
        name,
        ilvl,
        corrupted,
        implicit_mods,
        Vec::new(),
        String::new(),
    ))
}

/// Parses equipped Wickerman Viscera slots (`Head`, `Body`, `Arm`, `Leg`) directly from a decoded
/// Path of Building XML document.
pub fn parse_pob_viscera_from_xml(xml: &str) -> Result<Vec<CharacterItem>> {
    let items_start = xml
        .find("<Items")
        .ok_or_else(|| anyhow!("PoB XML does not contain an <Items> section."))?;
    let items_open_end = xml[items_start..]
        .find('>')
        .map(|o| items_start + o + 1)
        .ok_or_else(|| anyhow!("Malformed <Items> tag in PoB XML."))?;
    let items_open_tag = &xml[items_start..items_open_end];
    let active_set_id = xml_attr(items_open_tag, "activeItemSet").unwrap_or("1");
    let items_end = xml[items_open_end..]
        .find("</Items>")
        .map(|o| items_open_end + o)
        .unwrap_or(xml.len());
    let items_xml = &xml[items_open_end..items_end];

    // 1. Index all `<Item id="N">...</Item>` blocks inside `<Items>`
    let mut items_by_id: HashMap<String, String> = HashMap::new();
    let mut cur = 0usize;
    while let Some(rel) = items_xml[cur..].find("<Item ") {
        let tag_start = cur + rel;
        let Some(gt_rel) = items_xml[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + gt_rel + 1;
        let open_tag = &items_xml[tag_start..tag_end];
        if open_tag.ends_with("/>") {
            cur = tag_end;
            continue;
        }
        let Some(close_rel) = items_xml[tag_end..].find("</Item>") else {
            break;
        };
        let body = &items_xml[tag_end..tag_end + close_rel];
        if let Some(id) = xml_attr(open_tag, "id") {
            items_by_id.insert(id.to_string(), body.to_string());
        }
        cur = tag_end + close_rel + "</Item>".len();
    }

    // 2. Locate the active `<ItemSet id="...">` (or fall back to `<Items>` directly)
    let mut slot_scope = items_xml;
    let mut set_cur = 0usize;
    let mut first_set_body: Option<&str> = None;
    while let Some(rel) = items_xml[set_cur..].find("<ItemSet") {
        let s_start = set_cur + rel;
        let Some(gt_rel) = items_xml[s_start..].find('>') else {
            break;
        };
        let s_open_end = s_start + gt_rel + 1;
        let s_open = &items_xml[s_start..s_open_end];
        let Some(close_rel) = items_xml[s_open_end..].find("</ItemSet>") else {
            break;
        };
        let body = &items_xml[s_open_end..s_open_end + close_rel];
        if first_set_body.is_none() {
            first_set_body = Some(body);
        }
        if xml_attr(s_open, "id") == Some(active_set_id) {
            slot_scope = body;
            break;
        }
        set_cur = s_open_end + close_rel + "</ItemSet>".len();
    }
    if slot_scope.len() == items_xml.len() {
        if let Some(first) = first_set_body {
            slot_scope = first;
        }
    }

    // 3. Extract `<Slot name="Head|Body|Arm|Leg" itemId="N"/>`
    let mut out: Vec<CharacterItem> = Vec::new();
    let mut s_pos = 0usize;
    while let Some(rel) = slot_scope[s_pos..].find("<Slot ") {
        let tag_start = s_pos + rel;
        let Some(gt_rel) = slot_scope[tag_start..].find('>') else {
            break;
        };
        let tag = &slot_scope[tag_start..tag_start + gt_rel + 1];
        s_pos = tag_start + gt_rel + 1;

        let Some(slot_name) = xml_attr(tag, "name") else {
            continue;
        };
        let Some(canon_slot) = canonical_viscera_slot(slot_name) else {
            continue;
        };
        let Some(item_id) = xml_attr(tag, "itemId").filter(|id| !id.is_empty() && *id != "0")
        else {
            continue;
        };
        if let Some(body) = items_by_id.get(item_id) {
            if let Some(item) = parse_pob_item_block(canon_slot, body) {
                if !out
                    .iter()
                    .any(|x| x.inventory_id.eq_ignore_ascii_case(&item.inventory_id))
                {
                    out.push(item);
                }
            }
        }
    }

    out.sort_by_key(|i| crate::poe_api::viscera_slot_order(&i.inventory_id));
    Ok(out)
}

/// Decodes a raw Path of Building share code (base64 + zlib XML) and extracts equipped Wickerman Viscera.
pub fn parse_pob_viscera_from_code(raw_code: &str) -> Result<Vec<CharacterItem>> {
    let trimmed = raw_code.trim();
    if trimmed.is_empty() {
        bail!("PoB export code is empty.");
    }
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<PathOfBuilding") {
        return parse_pob_viscera_from_xml(trimmed);
    }
    let compressed = decode_base64_pob(trimmed).context("Failed to decode PoB base64 code")?;
    let mut dec = ZlibDecoder::new(compressed.as_slice()).take(8 * 1024 * 1024);
    let mut xml = String::new();
    dec.read_to_string(&mut xml)
        .context("Failed to decompress PoB zlib payload")?;
    parse_pob_viscera_from_xml(&xml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pricing::PriceEntry;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn resolves_all_wickerman_slots_and_clipboard_variants() {
        assert_eq!(
            viscera_slot_for_name("Greater Shaper's Head"),
            Some("VisceraHead")
        );
        assert_eq!(
            viscera_slot_for_name("Lesser Champion's Banner"),
            Some("VisceraBody")
        );
        assert_eq!(
            viscera_slot_for_name("Greater Scorched Arm"),
            Some("VisceraArm")
        );
        assert_eq!(
            viscera_slot_for_name("Lesser Pocked Leg"),
            Some("VisceraLeg")
        );

        let advanced_clip = "\
Item Class: Viscera
Greater Gladiator's Heart
--------
Torso
--------
Item Level: 69
--------
{ Implicit Modifier }
+6(5-7) to Maximum Rage
(Every Rage grants 1% more Attack Damage. Maximum Rage is 30.)
--------
Take this to the Wickerman in a town or hideout to attach it.
";
        let item = parse_viscera_clipboard(advanced_clip).unwrap();
        assert_eq!(item.name, "Greater Gladiator's Heart");
        assert_eq!(item.inventory_id, "VisceraBody");
        assert_eq!(item.frame_type, 15);
        assert_eq!(item.ilvl, 69);
        assert_eq!(item.tooltip.implicit_mods, vec!["+6 to Maximum Rage"]);
        assert_eq!(item.tooltip.mod_meta.len(), 1);
        assert_eq!(item.tooltip.mod_meta[0].roll_min, Some(5.0));
        assert_eq!(item.tooltip.mod_meta[0].roll_max, Some(7.0));
    }

    #[test]
    fn parses_pob_code_and_validates_pobb_in_urls() {
        assert_eq!(
            extract_pobb_in_raw_url("https://pobb.in/AbC123_-x"),
            Some("https://pobb.in/AbC123_-x/raw".to_string())
        );
        assert_eq!(
            extract_pobb_in_raw_url("pobb.in/AbC123_-x/raw"),
            Some("https://pobb.in/AbC123_-x/raw".to_string())
        );
        assert_eq!(extract_pobb_in_raw_url("https://evilpobb.in/AbC"), None);

        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding>
  <Items activeItemSet="2">
    <Item id="10">
Rarity: NORMAL
Greater Shaper&apos;s Head
Shaper&apos;s Head
Unique ID: abc123
Item Level: 85
Implicits: 1
{range:1}Utility Flasks gain 2 Charges every 3 seconds
    </Item>
    <Item id="11">
Rarity: NORMAL
Lesser Pocked Leg
Pocked Leg
Item Level: 72
Implicits: 1
20% increased Armour from Equipped Helmet and Gloves
    </Item>
    <ItemSet id="1">
      <Slot name="Head" itemId="0"/>
    </ItemSet>
    <ItemSet id="2">
      <Slot name="Leg" itemId="11"/>
      <Slot name="Head" itemId="10"/>
    </ItemSet>
  </Items>
</PathOfBuilding>"#;

        // Encode XML into genuine URL-safe base64 + zlib PoB share code
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(xml.as_bytes()).unwrap();
        let compressed = enc.finish().unwrap();
        const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut code = String::new();
        for chunk in compressed.chunks(3) {
            let b0 = chunk[0] as usize;
            let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
            code.push(B64[b0 >> 2] as char);
            code.push(B64[((b0 & 3) << 4) | (b1 >> 4)] as char);
            if chunk.len() > 1 {
                code.push(B64[((b1 & 15) << 2) | (b2 >> 6)] as char);
            }
            if chunk.len() > 2 {
                code.push(B64[b2 & 63] as char);
            }
        }
        assert!(looks_like_pob_code(&code));

        let parsed = parse_pob_viscera_from_code(&code).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].inventory_id, "VisceraHead");
        assert_eq!(parsed[0].name, "Greater Shaper's Head");
        assert_eq!(
            parsed[0].tooltip.implicit_mods,
            vec!["Utility Flasks gain 2 Charges every 3 seconds"]
        );
        assert_eq!(parsed[1].inventory_id, "VisceraLeg");
        assert_eq!(parsed[1].name, "Lesser Pocked Leg");
    }

    #[test]
    fn searches_viscera_catalog_by_name_mod_and_slot() {
        let mut prices = PriceTable::default();
        prices.by_name.insert(
            "greater shaper's head".into(),
            vec![PriceEntry {
                name: "Greater Shaper's Head".into(),
                category: "Viscera".into(),
                variant: "Utility Flasks gain # Charges every # seconds".into(),
                chaos: 950.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
        prices.by_name.insert(
            "greater scorched arm".into(),
            vec![PriceEntry {
                name: "Greater Scorched Arm".into(),
                category: "Viscera".into(),
                variant: "Ignites you inflict deal Damage #% Faster".into(),
                chaos: 320.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );

        let by_mod = search_viscera_catalog(&prices, "ignite arm", 10);
        assert_eq!(by_mod.len(), 1);
        assert_eq!(by_mod[0].name, "Greater Scorched Arm");
        assert_eq!(by_mod[0].slot_id, "VisceraArm");

        let by_name = search_viscera_catalog(&prices, "shaper", 10);
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].slot_id, "VisceraHead");
    }
}
