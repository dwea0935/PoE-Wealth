//! Declarative Awakened PoE Trade item rules: Unique fixed stats, weapon/armour property helpers,
//! expensive oil anointments, and Trade API slot/category mapping.

use crate::poe_api::{strip_poe_markup, CharacterItem};

use super::extract_mod_numbers;
use super::is_voices_empty_passives_mod;

/// Returns true when a lower numeric roll is strictly BETTER for this modifier
/// (e.g. Voices passive count, Flask `reduced Duration` / `increased Charges used`, downside stats).
pub(super) fn is_lower_better_mod(lower: &str) -> bool {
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
pub(super) fn is_always_corrupted_unique(name: &str) -> bool {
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
pub(super) fn unique_fixed_stats(unique_name: &str) -> Option<&'static [&'static str]> {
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

pub(super) fn template_matches_fixed_stats(template: &str, fixed_list: &[&str]) -> bool {
    let stripped = template.strip_prefix('+').unwrap_or(template);
    fixed_list.iter().any(|&f| {
        let f_stripped = f.strip_prefix('+').unwrap_or(f);
        template == f || stripped == f_stripped
    })
}

/// Returns true for all Timeless Jewel & Historic Abyss Eye Jewel seed modifiers
/// (`StatBetter.NotComparable` in Awakened PoE Trade -> ALWAYS auto-checked with exact `min = max = seed`).
pub(super) fn is_timeless_seed_mod(lower: &str) -> bool {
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
pub(super) fn is_unique_continuation_fragment(lower: &str) -> bool {
    lower == "without being connected to your tree"
        || lower == "passage"
        || lower == "it and your class' starting location"
        || lower == "cannot have minions other than animated weapons"
}

pub(super) fn is_unique_boilerplate_line(lower: &str) -> bool {
    lower == "historic"
        || lower.starts_with("limited to:")
        || lower.starts_with("passives in radius are conquered by ")
        || lower.starts_with("passives affected are conquered by ")
        || lower == "corrupted"
        || is_unique_continuation_fragment(lower)
}

/// Universal Awakened PoE Trade `FilterTag.Variant` / `NotComparable` / option explicit stats
/// that uniquely identify a Unique item's rolled variant even on Uniques without a `fixedStats` entry.
pub(super) fn is_universal_variant_mod(lower: &str) -> bool {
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

pub(super) fn shorten_mod_label(raw: &str) -> String {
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

pub(super) fn parse_property_numeric(item: &CharacterItem, prefix_lower: &str) -> Option<f64> {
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
pub(super) fn parse_weapon_damage_avg(item: &CharacterItem, prefix_lower: &str) -> f64 {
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
pub(super) fn q20_scale_factor(item: &CharacterItem, for_weapon: bool) -> f64 {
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
pub(super) fn is_pdps_important_weapon(item: &CharacterItem) -> bool {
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
pub(super) fn is_local_weapon_dps_mod(lower: &str) -> bool {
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
pub(super) fn floor_cluster_ilvl_bracket(ilvl: u16) -> u16 {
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
pub(super) fn influence_pseudo_id(raw_inf: &str) -> Option<(&'static str, &'static str)> {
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

pub(super) fn is_expensive_anointment(notable: &str) -> bool {
    let key = notable.trim().to_ascii_lowercase();
    EXPENSIVE_ANOINTMENTS.binary_search(&key.as_str()).is_ok()
}

/// Returns true when a character item is a league-mechanic Viscera piece (`frame_type == 15`
/// or equipped in `VisceraHead`/`VisceraBody`/`VisceraArm`/`VisceraLeg`).
pub fn is_viscera_item(item: &CharacterItem) -> bool {
    item.frame_type == 15 || crate::poe_api::is_viscera_inventory_slot(&item.inventory_id)
}

struct WeaponCategoryRule {
    needles: &'static [&'static str],
    one_handed: &'static str,
    two_handed: Option<&'static str>,
}

const WEAPON_CATEGORY_RULES: &[WeaponCategoryRule] = &[
    WeaponCategoryRule { needles: &["wand"], one_handed: "weapon.wand", two_handed: None },
    WeaponCategoryRule { needles: &["warstaff", "quarterstaff"], one_handed: "weapon.warstaff", two_handed: None },
    WeaponCategoryRule { needles: &["staff"], one_handed: "weapon.staff", two_handed: None },
    WeaponCategoryRule { needles: &["bow"], one_handed: "weapon.bow", two_handed: None },
    WeaponCategoryRule { needles: &["claw"], one_handed: "weapon.claw", two_handed: None },
    WeaponCategoryRule { needles: &["rune dagger"], one_handed: "weapon.runedagger", two_handed: None },
    WeaponCategoryRule { needles: &["dagger"], one_handed: "weapon.dagger", two_handed: None },
    WeaponCategoryRule { needles: &["sceptre"], one_handed: "weapon.sceptre", two_handed: None },
    WeaponCategoryRule { needles: &["axe"], one_handed: "weapon.oneaxe", two_handed: Some("weapon.twoaxe") },
    WeaponCategoryRule { needles: &["sword", "rapier", "foil"], one_handed: "weapon.onesword", two_handed: Some("weapon.twosword") },
    WeaponCategoryRule { needles: &["mace", "maul", "hammer"], one_handed: "weapon.onemace", two_handed: Some("weapon.twomace") },
];

/// Maps an equipped item slot / base type to GGG Trade API `type_filters.category.option`
/// so Rare items can search across the entire slot category (`armour.helmet`, `accessory.ring`, etc.)
/// rather than locking to one overly specific base type unless the user checks `Exact Base`.
pub fn trade_category_for_item(item: &CharacterItem) -> Option<&'static str> {
    if is_viscera_item(item) {
        if let Some(slot) = crate::viscera::VisceraSlot::from_slot_id(&item.inventory_id) {
            return Some(slot.trade_category());
        }
        for prop_line in &item.tooltip.properties {
            if let Some(slot) = crate::viscera::VisceraSlot::from_label(prop_line) {
                return Some(slot.trade_category());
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
            let is_two_hand = item.w >= 2 && item.h >= 4;
            for rule in WEAPON_CATEGORY_RULES {
                if rule.needles.iter().any(|n| base_l.contains(n)) {
                    return Some(if is_two_hand {
                        rule.two_handed.unwrap_or(rule.one_handed)
                    } else {
                        rule.one_handed
                    });
                }
            }
            Some("weapon")
        }
        _ => None,
    }
}
