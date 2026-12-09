//! Character gear, gem, and Viscera baseline estimation (`poe.ninja` lookups, sorting,
//! cost-basis restoration, and Trade currency conversion / robust median).

use std::collections::HashMap;

use crate::poe_api::{extract_mageblood_flask_count, CharacterGearSnapshot, CharacterItem};
use crate::pricing::{PriceEntry, PriceTable};

use super::friendly_slot_label;
use super::mod_builder::{
    build_checkable_mods_for_gem, build_checkable_mods_for_item, build_checkable_mods_for_viscera,
};
use super::models::{CharacterItemEstimate, UniqueEstimateSource};
use super::stats_index::UniqueRollIndex;
use super::unique_rules::{is_always_corrupted_unique, is_viscera_item};

fn is_ninja_nobrainer_unique(item: &CharacterItem, ninja_variant: Option<&str>) -> bool {
    if item.tooltip.is_foulborn {
        return false;
    }
    let name_l = item.name.to_ascii_lowercase();
    if (name_l == "mageblood" || name_l == "voices") && ninja_variant.is_some() {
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

fn format_ninja_note(prefix: &str, variant: Option<&str>) -> String {
    match variant {
        Some(v) => format!("{prefix} ({v})"),
        None => format!("{prefix} baseline"),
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
            let base_l = item.base_type.to_ascii_lowercase();
            let is_cluster = base_l.contains("cluster jewel");
            let is_flask =
                item.inventory_id.eq_ignore_ascii_case("Flask") || base_l.contains("flask");
            let (ninja_chaos, ninja_variant) = lookup_character_unique_in_ninja(item, prices);
            let nobrainer = is_unique && is_ninja_nobrainer_unique(item, ninja_variant.as_deref());
            let mods = build_checkable_mods_for_item(item, roll_index);

            let include_non_corrupted = if is_always_corrupted_unique(&item.name) {
                false
            } else if !item.corrupted {
                true
            } else {
                is_unique
            };

            let match_base_type = is_unique
                || is_cluster
                || is_flask
                || base_l.contains("tincture")
                || item.inventory_id.eq_ignore_ascii_case("Trinket")
                || base_l.contains("trinket");

            let (source, note) = if nobrainer {
                (
                    UniqueEstimateSource::PoeNinja,
                    format_ninja_note("poe.ninja", ninja_variant.as_deref()),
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
                is_ninja_nobrainer: nobrainer,
                source,
                note,
                ..CharacterItemEstimate::default()
            }
        })
        .collect()
}

/// Canonical display & lookup name for a Skill Gem.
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

pub(super) fn gem_is_imbued(gem: &CharacterItem) -> bool {
    !crate::poe_api::collect_imbued_gem_lines(&gem.tooltip).is_empty()
}

/// Awakened PoE Trade `createGemFilters` (`create-item-filters.ts:465-520`) max natural gem level.
pub(super) fn gem_natural_max_level(name: &str) -> u8 {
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

    let imbued_lines = crate::poe_api::collect_imbued_gem_lines(&gem.tooltip);
    if let Some(best) = crate::pricing::match_imbued_gem_entry(candidates, &imbued_lines) {
        return (
            Some(best.chaos),
            Some(format!("Imbued: {}", best.variant)),
            false,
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
        let lbl = (!p.variant.is_empty()).then(|| p.variant.clone());
        (Some(p.chaos), lbl, is_exact)
    } else {
        (None, None, false)
    }
}

/// Sorts equipped Gem estimates: Active gems first, then Support gems, most expensive to cheapest.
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

/// Builds the complete list of active equipped Skill Gems (`frame_type == 4`).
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
            let nobrainer = ninja_chaos.is_some() && is_exact && !imbued;
            let (source, note) = if ninja_chaos.is_some() {
                (
                    UniqueEstimateSource::PoeNinja,
                    format_ninja_note("poe.ninja", ninja_variant.as_deref()),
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
                corrupted: sock.corrupted,
                mods,
                include_non_corrupted: !sock.corrupted,
                match_base_type: true,
                ninja_chaos,
                ninja_variant,
                is_ninja_nobrainer: nobrainer,
                source,
                note,
                is_gem: true,
                is_support_gem: is_support,
                gem_level: sock.gem_level,
                gem_quality: sock.gem_quality,
                gem_imbued: imbued,
                ..CharacterItemEstimate::default()
            });
        }
    }
    sort_gem_estimates(&mut out);
    out
}

/// Instant `poe.ninja` `Viscera` pricing lookup for an equipped Viscera piece.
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

/// Builds the complete list of equipped Viscera priced via `poe.ninja` with checkable rolled implicits.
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
                frame_type: if item.frame_type == 0 { 15 } else { item.frame_type },
                ilvl: item.ilvl,
                icon: item.icon.clone(),
                corrupted: item.corrupted,
                mods,
                include_non_corrupted: false,
                match_base_type: true,
                ninja_chaos,
                ninja_variant,
                source,
                note,
                is_viscera: true,
                ..CharacterItemEstimate::default()
            }
        })
        .collect()
}

/// Applies persisted SQLite cost-basis records, saved user checkbox/option preferences, and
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
