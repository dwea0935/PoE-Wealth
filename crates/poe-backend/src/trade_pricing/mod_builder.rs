//! Awakened PoE Trade modifier scoring, pseudo-stat synthesis, Unique roll-bound enrichment,
//! and auto-selection for equipped Gear, Gems, and Viscera.

use crate::poe_api::{strip_poe_markup, CharacterItem, ItemModMeta};

use super::character_estimator::{gem_canonical_name, gem_natural_max_level};
use super::extract_mod_numbers;
use super::is_voices_empty_passives_mod;
use super::models::{CheckableQueryMod, QueryModKind};
use super::stats_index::{normalize_trade_template, UniqueRollIndex};
use super::unique_rules::{
    floor_cluster_ilvl_bracket, influence_pseudo_id, is_expensive_anointment,
    is_local_weapon_dps_mod, is_lower_better_mod, is_pdps_important_weapon, is_timeless_seed_mod,
    is_unique_boilerplate_line, is_unique_continuation_fragment, is_universal_variant_mod,
    parse_property_numeric, parse_weapon_damage_avg, q20_scale_factor, shorten_mod_label,
    template_matches_fixed_stats, unique_fixed_stats,
};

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
            "#% increased elemental damage" => ele_dmg_base += v,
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
            range_min: Some(floor_v),
            exact_min: Some(exact_v),
            priority,
            ..CheckableQueryMod::default()
        });
        pseq += 1;
    };

    // Emit `+#% total Elemental Resistance` (always beats split Fire/Cold/Lightning on Rares)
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
        for idx in ele_res_idxs {
            if !mods[idx].raw_text.to_ascii_lowercase().contains("chaos") {
                mods[idx].priority = mods[idx].priority.min(34);
            }
        }
    }

    // Emit `+#% total to Chaos Resistance` (APT: unchecked if ONLY a single Crafted source)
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

    // Total Attributes (when combined from 2+ sources)
    for (sum, cnt, idxs, hash, label, short) in [
        (str_sum, str_count, str_idxs, "pseudo.pseudo_total_strength", "total to Strength", "Str"),
        (dex_sum, dex_count, dex_idxs, "pseudo.pseudo_total_dexterity", "total to Dexterity", "Dex"),
        (int_sum, int_count, int_idxs, "pseudo.pseudo_total_intelligence", "total to Intelligence", "Int"),
    ] {
        if sum >= 45.0 && cnt >= 2 {
            let v_i = sum.round() as i64;
            let prio = if sum >= 55.0 { 76 } else { 64 };
            push_pseudo(hash, format!("+{v_i} {label}"), format!("+{v_i} {short}"), sum, prio);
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
    for (has_elem, elem_sum, hash, name, short) in [
        (has_cold_dmg, cold_dmg_sum, "pseudo.pseudo_increased_cold_damage", "Cold", "Cold"),
        (has_fire_dmg, fire_dmg_sum, "pseudo.pseudo_increased_fire_damage", "Fire", "Fire"),
        (has_light_dmg, light_dmg_sum, "pseudo.pseudo_increased_lightning_damage", "Lightning", "Light"),
    ] {
        if has_elem && ele_dmg_base > 0.0 {
            let tot = elem_sum + ele_dmg_base;
            let v_i = tot.round() as i64;
            push_pseudo(
                hash,
                format!("{v_i}% increased {name} Damage (total)"),
                format!("{v_i}% {short} Dmg"),
                tot,
                85,
            );
        }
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
        let insert_pos = mods
            .iter()
            .position(|m| !m.kind.is_property_kind())
            .unwrap_or(mods.len());
        mods.splice(insert_pos..insert_pos, pseudos);
    }
}

/// Awakened PoE Trade's `percentRoll` (`-10%` of value for Rares / unbounded stats).
pub(super) fn awakened_percent_roll_floor(val: f64) -> f64 {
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
pub(super) fn awakened_percent_roll_delta_floor(val: f64, roll_min: f64, roll_max: f64) -> f64 {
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

pub(super) fn awakened_percent_roll_delta_ceil(val: f64, roll_min: f64, roll_max: f64) -> f64 {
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

#[derive(Default)]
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

impl ModScoreResult {
    fn non_numeric(priority: u8, template: String) -> Self {
        Self {
            priority,
            template,
            ..Self::default()
        }
    }

    fn min_bounded(
        priority: u8,
        val: Option<f64>,
        range_min: Option<f64>,
        exact_roll: bool,
        template: String,
    ) -> Self {
        Self {
            priority,
            rolled_value: val,
            range_min,
            exact_min: val,
            exact_roll,
            template,
            ..Self::default()
        }
    }
}

const LOCAL_ARMOUR_DEF_NEEDLES: &[&str] = &[
    "to maximum energy shield",
    "increased energy shield",
    "to armour",
    "increased armour",
    "to evasion rating",
    "increased evasion rating",
    "to ward",
    "increased ward",
    "increased armour and energy shield",
    "increased evasion and energy shield",
    "increased armour and evasion",
    "increased armour, evasion and energy shield",
];

const DAMAGE_MOD_NEEDLES: &[&str] = &[
    "increased cold damage",
    "increased fire damage",
    "increased lightning damage",
    "increased chaos damage",
    "increased physical damage",
    "increased elemental damage",
    "increased spell damage",
    "increased attack damage",
    "increased minion damage",
    "increased damage",
    "more damage",
];

const HIGH_VALUE_88_NEEDLES: &[&str] = &[
    "all maximum elemental resistances",
    "reservation efficiency",
    "additional curse",
    "additional projectile",
    "additional arrow",
    "effect of your flasks",
    "increased effect of flasks",
    "increased effect of non-curse auras",
    "trigger a socketed spell",
    "action speed",
    "chance to unnerve",
    "chance to intimidate",
];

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
    // MUST match exact seed number (`min = seed, max = seed`), NEVER loosened with `-10%`.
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

    // Forbidden Flame / Forbidden Flesh, resolved directly via exact literal pipe-ID
    if lower.starts_with("allocates ") && lower.contains("if you have the matching modifier") {
        return ModScoreResult::non_numeric(99, normalize_trade_template(clean));
    }

    // Impossible Escape, Thread of Hope ring size, The Dark Monarch, Conflux
    if is_unique
        && kind == QueryModKind::Explicit
        && ((lower.contains("in radius of ") && lower.contains("can be allocated"))
            || lower.starts_with("only affects passives in ")
            || (lower.starts_with("maximum number of ") && lower.ends_with(" is doubled"))
            || (lower.starts_with("you have ") && lower.contains(" conflux for ")))
    {
        return ModScoreResult::non_numeric(98, normalize_trade_template(clean));
    }

    // Amulet / Ring Anointment (`Allocates <Notable>` enchant, Awakened `pseudo/anointments.ts`)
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
                option_text: Some(opt.to_string()),
                template: "allocates #".to_string(),
                ..ModScoreResult::default()
            };
        }
    }

    // Non-Unique Cluster Jewel Notables & Enchants (Awakened `applyClusterJewelRules`)
    if !is_unique && is_cluster {
        if lower.starts_with("adds ") && lower.ends_with(" passive skills") {
            let n = extract_mod_numbers(clean).first().copied();
            let (r_min, r_max, e_min, e_max) = match n.map(|v| v.round() as i32) {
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
            return ModScoreResult::non_numeric(98, normalize_trade_template(clean));
        }
        if lower.starts_with("1 added passive skill is ") {
            return ModScoreResult::non_numeric(96, normalize_trade_template(clean));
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
                return ModScoreResult::non_numeric(92, template);
            }
            if used_enkindling && (lower.contains("increased effect") || lower.contains("increased duration")) {
                let is_max = val.is_some_and(|v| lower.contains("increased effect") && v >= 70.0);
                return ModScoreResult::min_bounded(
                    if is_max { 97 } else { 94 },
                    val,
                    val.map(awakened_percent_roll_floor),
                    is_max || val.is_some_and(|v| v >= 68.0),
                    template,
                );
            }
            // Instilling Orb enchants (`Used when...`): unchecked by default
            return ModScoreResult::min_bounded(30, val, val.map(awakened_percent_roll_floor), false, template);
        }

        if !is_unique && matches!(kind, QueryModKind::Explicit | QueryModKind::Crafted) {
            if is_lower_better_mod(&lower) {
                return ModScoreResult {
                    priority: 32,
                    rolled_value: val,
                    range_max: val.map(|v| (v * 1.10).ceil()),
                    exact_max: val,
                    template,
                    ..ModScoreResult::default()
                };
            }
            let is_top_flask_mod = lower.contains("increased effect")
                || lower.contains("during effect")
                || (lower.contains("gain ") && lower.contains("charge"))
                || lower.contains("charge recovery")
                || lower.contains("reduced charges used")
                || lower.contains("instant recovery")
                || lower.contains("immunity to ");
            let is_t1_effect = lower.contains("25% increased effect");
            let prio = if is_t1_effect {
                95
            } else if is_top_flask_mod {
                88
            } else {
                62
            };
            return ModScoreResult::min_bounded(
                prio,
                val,
                val.map(awakened_percent_roll_floor),
                is_t1_effect || val.is_some_and(|v| v <= 6.0 && (v - v.round()).abs() < 0.01),
                template,
            );
        }
    }

    let is_roll_affix = matches!(
        kind,
        QueryModKind::Explicit | QueryModKind::Crafted | QueryModKind::Fractured
    );
    let is_local_armour_def = !is_unique
        && has_total_defence_checked
        && is_roll_affix
        && LOCAL_ARMOUR_DEF_NEEDLES.iter().any(|n| lower.contains(n));
    let is_local_weapon_dps =
        !is_unique && has_weapon_dps_checked && is_roll_affix && is_local_weapon_dps_mod(&lower);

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
        || (lower.contains("inflict ") && lower.contains("exposure"))
        || HIGH_VALUE_88_NEEDLES.iter().any(|n| lower.contains(n))
    {
        88
    } else if lower.contains("suppress spell damage") {
        87
    } else if lower.contains("take ") && lower.contains("increased damage") {
        74
    } else if !is_local_weapon_dps && DAMAGE_MOD_NEEDLES.iter().any(|n| lower.contains(n)) {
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

pub(super) fn find_item_mod_meta<'a>(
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
/// to a Unique's modifiers using Awakened PoE Trade's exact Max-Roll and `percentRollDelta` rules.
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

        let is_fixed_bg = fixed_stats
            .is_some_and(|fs| template_matches_fixed_stats(&m.template, fs));
        if is_timeless_seed_mod(&lower) {
            m.is_timeless_seed = true;
            m.is_variant_mod = true;
            m.is_constant_unique_mod = false;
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

fn sort_candidate_mod_indices(indices: &mut [usize], mods: &[CheckableQueryMod]) {
    indices.sort_by(|&a, &b| {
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
}

fn run_auto_mod_selection(item: &CharacterItem, mods: &mut [CheckableQueryMod]) {
    let is_unique = matches!(item.frame_type, 3 | 9 | 10);
    let is_cluster = item.base_type.to_ascii_lowercase().contains("cluster jewel");
    let is_flask =
        item.inventory_id.eq_ignore_ascii_case("Flask") || item.base_type.to_ascii_lowercase().contains("flask");

    for m in mods.iter_mut() {
        if !m.kind.is_property_kind() {
            m.selected = false;
            m.auto_selected = false;
        }
    }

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

        if item.tooltip.is_foulborn {
            for m in mods.iter_mut() {
                if m.kind == QueryModKind::Explicit && !m.is_constant_unique_mod {
                    m.selected = true;
                    m.auto_selected = true;
                }
            }
            return;
        }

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

        if visible_explicits.len() <= 3 {
            for idx in visible_explicits {
                mods[idx].selected = true;
                mods[idx].auto_selected = true;
            }
            return;
        }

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
        sort_candidate_mod_indices(&mut remaining, mods);
        for idx in remaining.into_iter().take(3usize.saturating_sub(selected_count)) {
            mods[idx].selected = true;
            mods[idx].auto_selected = true;
        }
        return;
    }

    let mut candidate_indices: Vec<usize> = mods
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            !m.kind.is_property_kind() && m.kind != QueryModKind::Crafted && m.priority >= 70
        })
        .map(|(idx, _)| idx)
        .collect();
    sort_candidate_mod_indices(&mut candidate_indices, mods);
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
        mods.push(CheckableQueryMod::exact_property(
            format!("{}:links", item.id),
            QueryModKind::Links,
            format!("{}-Link Sockets", item.links),
            format!("{}L", item.links),
            item.links as f64,
            item.links == 6,
            if auto { 95 } else { 55 },
            auto,
        ));
    }

    // 2. Quality > 20%
    if let Some(qual) = parse_property_numeric(item, "quality:") {
        let q = qual.round();
        if q >= 21.0
            && !matches!(
                item.inventory_id.as_str(),
                "Amulet" | "Ring" | "Ring2" | "Ring3" | "Belt"
            )
        {
            let auto = is_flask || q >= 25.0;
            mods.push(CheckableQueryMod::exact_property(
                format!("{}:quality", item.id),
                QueryModKind::Quality,
                format!("Quality: +{}%", q as i64),
                format!("Q{}%", q as i64),
                q,
                q >= 30.0,
                if auto { 86 } else { 42 },
                auto,
            ));
        }
    }

    // 3. Q20 Armour Defences (`AR` / `EV` / `ES` / `Ward` / `Block`)
    if !is_unique && is_armour_slot {
        let q20 = q20_scale_factor(item, false);
        let raw_es = parse_property_numeric(item, "energy shield:");
        let raw_ar = parse_property_numeric(item, "armour:");
        let raw_ev = parse_property_numeric(item, "evasion rating:");
        let raw_ward = parse_property_numeric(item, "ward:");
        let raw_block = parse_property_numeric(item, "chance to block:");
        let is_single_attr_armour =
            [raw_es, raw_ar, raw_ev, raw_ward].iter().filter(|v| v.is_some()).count() == 1;
        let is_chest_or_shield =
            item.inventory_id == "BodyArmour" || item.inventory_id.starts_with("Offhand");

        let es_thresh = match (is_chest_or_shield, is_single_attr_armour) {
            (true, true) => 320.0,
            (true, false) => 400.0,
            (false, true) => 160.0,
            (false, false) => 180.0,
        };
        let ar_ev_thresh = if is_single_attr_armour && !is_chest_or_shield { 650.0 } else { 850.0 };
        let ward_thresh = if is_single_attr_armour { 200.0 } else { 260.0 };

        for (raw_opt, suffix, kind, full_lbl, short_lbl, thresh, hi_prio, lo_prio) in [
            (raw_es, "def_es", QueryModKind::DefenceEs, "Energy Shield (Q20)", "ES", es_thresh, 92, 40),
            (raw_ar, "def_ar", QueryModKind::DefenceArmour, "Armour (Q20)", "AR", ar_ev_thresh, 88, 38),
            (raw_ev, "def_ev", QueryModKind::DefenceEvasion, "Evasion Rating (Q20)", "EV", ar_ev_thresh, 88, 38),
            (raw_ward, "def_ward", QueryModKind::DefenceWard, "Ward (Q20)", "Ward", ward_thresh, 88, 38),
        ] {
            if let Some(raw) = raw_opt {
                let val = (raw * q20).round();
                let auto = val >= thresh;
                has_total_defence_checked |= auto;
                mods.push(CheckableQueryMod::numeric_property(
                    format!("{}:{suffix}", item.id),
                    kind,
                    format!("{full_lbl}: {}", val as i64),
                    format!("{short_lbl} {}", val as i64),
                    val,
                    awakened_percent_roll_floor(val),
                    if auto { hi_prio } else { lo_prio },
                    auto,
                ));
            }
        }
        if let Some(blk) = raw_block {
            let b = blk.round();
            if b >= 20.0 {
                mods.push(CheckableQueryMod::numeric_property(
                    format!("{}:def_block", item.id),
                    QueryModKind::DefenceBlock,
                    format!("Chance to Block: {}%", b as i64),
                    format!("Block {}%", b as i64),
                    b,
                    awakened_percent_roll_floor(b),
                    40,
                    false,
                ));
            }
        }
    }

    // 3b. Q20 Weapon DPS / pDPS / eDPS / APS / Crit
    if !is_unique && is_weapon_slot {
        if let Some(aps) = parse_property_numeric(item, "attacks per second:") {
            let q20_w = q20_scale_factor(item, true);
            let phys_avg_q20 = parse_weapon_damage_avg(item, "physical damage:") * q20_w;
            let ele_avg = parse_weapon_damage_avg(item, "elemental damage:");
            let chaos_avg = parse_weapon_damage_avg(item, "chaos damage:");
            let pdps = (phys_avg_q20 * aps).round();
            let edps = (ele_avg * aps).round();
            let total_dps = ((phys_avg_q20 + ele_avg + chaos_avg) * aps).round();

            if total_dps >= 220.0 {
                let edps_dom = total_dps > 0.0 && (edps / total_dps) >= 0.67;
                let pdps_dom = total_dps > 0.0 && (pdps / total_dps) >= 0.67;
                let pdps_auto = pdps_dom && is_pdps_important_weapon(item);
                let edps_auto = edps_dom;
                let total_auto = !pdps_auto && !edps_auto && edps > 0.0 && pdps > 0.0;

                if edps > 0.0 && pdps > 0.0 {
                    has_weapon_dps_checked |= total_auto;
                    mods.push(CheckableQueryMod::numeric_property(
                        format!("{}:wpn_dps", item.id),
                        QueryModKind::WeaponTotalDps,
                        format!("Total DPS (Q20): {}", total_dps as i64),
                        format!("DPS {}", total_dps as i64),
                        total_dps,
                        awakened_percent_roll_floor(total_dps),
                        if total_auto { 93 } else { 42 },
                        total_auto,
                    ));
                }
                if edps > 0.0 && edps_dom {
                    has_weapon_dps_checked = true;
                    mods.push(CheckableQueryMod::numeric_property(
                        format!("{}:wpn_edps", item.id),
                        QueryModKind::WeaponEleDps,
                        format!("Elemental DPS: {}", edps as i64),
                        format!("eDPS {}", edps as i64),
                        edps,
                        awakened_percent_roll_floor(edps),
                        94,
                        edps_auto,
                    ));
                }
                if pdps > 0.0 && pdps_dom {
                    has_weapon_dps_checked |= pdps_auto;
                    mods.push(CheckableQueryMod::numeric_property(
                        format!("{}:wpn_pdps", item.id),
                        QueryModKind::WeaponPhysDps,
                        format!("Physical DPS (Q20): {}", pdps as i64),
                        format!("pDPS {}", pdps as i64),
                        pdps,
                        awakened_percent_roll_floor(pdps),
                        if pdps_auto { 94 } else { 44 },
                        pdps_auto,
                    ));
                }
                let aps_r = (aps * 100.0).round() / 100.0;
                mods.push(CheckableQueryMod::numeric_property(
                    format!("{}:wpn_aps", item.id),
                    QueryModKind::WeaponAps,
                    format!("Attacks per Second: {aps_r:.2}"),
                    format!("APS {aps_r:.2}"),
                    aps_r,
                    ((aps_r * 0.90) * 100.0).floor() / 100.0,
                    40,
                    false,
                ));
                if let Some(crit) = parse_property_numeric(item, "critical strike chance:") {
                    let crit_r = (crit * 100.0).round() / 100.0;
                    mods.push(CheckableQueryMod::numeric_property(
                        format!("{}:wpn_crit", item.id),
                        QueryModKind::WeaponCrit,
                        format!("Critical Strike Chance: {crit_r:.2}%"),
                        format!("Crit {crit_r:.1}%"),
                        crit_r,
                        ((crit_r * 0.90) * 10.0).floor() / 10.0,
                        40,
                        false,
                    ));
                }
            }
        }
    }

    // 3c. Cluster Jewel Item Level Brackets (`[1, 50, 68, 75, 84]`)
    if !is_unique && is_cluster && item.ilvl >= 50 {
        let bracket = floor_cluster_ilvl_bracket(item.ilvl);
        let notable_cnt = item
            .tooltip
            .explicit_mods
            .iter()
            .filter(|m| strip_poe_markup(m).to_ascii_lowercase().starts_with("1 added passive skill is "))
            .count();
        let auto = bracket >= 84 && notable_cnt < 2;
        mods.push(CheckableQueryMod::exact_property(
            format!("{}:ilvl", item.id),
            QueryModKind::ItemLevel,
            format!("Item Level: {bracket}+"),
            format!("ilvl {bracket}+"),
            bracket as f64,
            bracket >= 84,
            if auto { 95 } else { 42 },
            auto,
        ));
    }

    // 3d. Conqueror / Shaper / Elder Influences on non-Unique gear
    if !is_unique && !item.influences.is_empty() && item.influences.len() <= 2 {
        let auto = item.influences.len() == 2;
        for (i_idx, inf) in item.influences.iter().enumerate() {
            if let Some((label, hash)) = influence_pseudo_id(inf) {
                let lower = label.to_ascii_lowercase();
                mods.push(CheckableQueryMod {
                    id: format!("{}:infl{i_idx}", item.id),
                    kind: QueryModKind::Influence,
                    raw_text: label.to_string(),
                    short_label: label.replace("Has ", "").replace(" Influence", ""),
                    template: lower.clone(),
                    exact_lower: lower,
                    trade_hash: Some(hash.to_string()),
                    priority: if auto { 88 } else { 42 },
                    selected: auto,
                    auto_selected: auto,
                    ..CheckableQueryMod::default()
                });
            }
        }
    }

    // 4. Collect all item modifiers in authentic tooltip section order (skipping Flask base `utility_mods`)
    let mut seq = 0usize;
    let mut push_group = |kind: QueryModKind, lines: &[String]| {
        for raw in lines {
            let clean = strip_poe_markup(raw);
            if clean.is_empty() {
                continue;
            }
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
            let clean_l = clean.to_ascii_lowercase();
            if !is_unique
                && is_cluster
                && clean_l.contains("added passive skills are jewel sockets")
            {
                continue;
            }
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

            if !is_unique && kind == QueryModKind::Explicit && priority >= 50 {
                match mod_tier {
                    Some(1) => priority = priority.saturating_add(10).min(96),
                    Some(2) => priority = priority.saturating_add(6).min(94),
                    _ => {}
                }
            }
            if is_magic_jewel && (item.corrupted || item.mirrored) && scored.rolled_value.is_some() {
                exact_roll = true;
            }
            if !is_unique && (is_t1_fractured || is_magic_jewel) {
                if let (Some(v), Some(mn), Some(mx)) = (scored.rolled_value, roll_min, roll_max) {
                    if mx > mn + 1e-6 {
                        let perf = if is_lower_better_mod(&clean_l) {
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
                ..CheckableQueryMod::default()
            });
            seq += 1;
        }
    };

    push_group(QueryModKind::Enchant, &item.tooltip.enchant_mods);
    push_group(QueryModKind::Implicit, &item.tooltip.implicit_mods);
    push_group(QueryModKind::Fractured, &item.tooltip.fractured_mods);
    push_group(QueryModKind::Explicit, &item.tooltip.explicit_mods);
    push_group(QueryModKind::Crafted, &item.tooltip.crafted_mods);

    // 5. Pseudo synthesis for non-Unique gear, roll enrichment for Uniques, and auto-selection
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
    let mut lvl_mod = CheckableQueryMod::exact_property(
        format!("{}:gem_level", gem.id),
        QueryModKind::GemLevel,
        format!("Gem Level: {lvl}"),
        format!("Lv {lvl}"),
        lvl as f64,
        lvl > max_lvl,
        if lvl_auto { 96 } else { 45 },
        lvl_auto,
    );
    lvl_mod.roll_min = Some(1.0);
    lvl_mod.roll_max = Some((max_lvl + 1) as f64);
    mods.push(lvl_mod);

    if qual > 0 {
        let qual_auto = max_lvl == 1
            || qual >= 20
            || (max_lvl == 20 && !is_transfigured && qual >= 16);
        let mut qual_mod = CheckableQueryMod::exact_property(
            format!("{}:quality", gem.id),
            QueryModKind::Quality,
            format!("Quality: +{qual}%"),
            format!("Q{qual}%"),
            qual as f64,
            qual >= 23,
            if qual_auto { 92 } else { 40 },
            qual_auto,
        );
        qual_mod.roll_min = Some(0.0);
        qual_mod.roll_max = Some(23.0);
        mods.push(qual_mod);
    }

    mods
}

/// Builds checkable Trade query rows for an equipped Viscera piece.
pub fn build_checkable_mods_for_viscera(item: &CharacterItem) -> Vec<CheckableQueryMod> {
    let mut mods: Vec<CheckableQueryMod> = Vec::new();
    let mut seq = 0usize;

    let mut push_viscera_mod = |kind: QueryModKind, raw_line: &str| {
        let clean = strip_poe_markup(raw_line);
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
                            (None, Some(awakened_percent_roll_delta_ceil(v, mn, mx)), None, Some(v), perfect)
                        } else {
                            let perfect = v >= mx - 1e-6;
                            (Some(awakened_percent_roll_delta_floor(v, mn, mx)), None, Some(v), None, perfect)
                        }
                    } else if lower_better {
                        (None, Some(v), None, Some(v), false)
                    } else {
                        (Some(v), None, Some(v), None, false)
                    }
                } else if lower_better {
                    (None, Some((v * 1.10).ceil()), None, Some(v), false)
                } else {
                    (Some(awakened_percent_roll_floor(v)), None, Some(v), None, false)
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
            is_variant_mod: is_implicit,
            range_min,
            range_max,
            exact_min,
            exact_max,
            exact_roll,
            priority: if is_implicit { 95 } else { 80 },
            selected: is_implicit,
            auto_selected: is_implicit,
            ..CheckableQueryMod::default()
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
        let mut ilvl_mod = CheckableQueryMod::exact_property(
            format!("{}:ilvl", item.id),
            QueryModKind::ItemLevel,
            format!("Item Level: {}", item.ilvl),
            format!("iLvl {}", item.ilvl),
            ilvl,
            false,
            30,
            false,
        );
        ilvl_mod.roll_min = Some(1.0);
        ilvl_mod.roll_max = Some(100.0);
        mods.push(ilvl_mod);
    }

    mods
}
