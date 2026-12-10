//! Path of Exile 1 goal details hydration (`poe.ninja` stash/exchange + `poedb.tw` tooltip enrichment).

use anyhow::{Context, Result};
use chrono::{Duration as ChronoDuration, Utc};
use poe_core::models::goal::{
    canonical_item_class, is_exchange_category, GoalDetailsPayload, GoalHistoryPoint,
    GOAL_TOOLTIP_REV,
};
use crate::http_util::normalize_poecdn_url;
use crate::json_ext::JsonObjExt;
use crate::pricing::PriceEntry;

use super::poedb::{
    adapt_flask_count_mods, apply_category_enrichment, dedup_preserve_order,
    fetch_poedb_site_tooltip_by_slug, poedb_candidate_slugs, PoedbSite,
};
use super::{build_history_from_sparkline, guess_item_class, parse_ninja_exchange_pair_history};

/// Fetches rich item details (icon, properties, enchant/implicit/explicit/mutated mods,
/// gem description, flavour text, usage description, and full league price history)
/// from `poe.ninja` + `poedb.tw` across all 42 trackable Path of Exile item categories.
pub async fn fetch_goal_item_details_with_client(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
    fallback_entry: Option<&PriceEntry>,
    divine_chaos: f64,
) -> Result<GoalDetailsPayload> {
    let mut payload = if is_exchange_category(raw_category) {
        fetch_exchange_details(client, league, name, raw_category, divine_chaos)
            .await
            .ok()
    } else {
        fetch_stash_item_details(client, league, name, variant, raw_category)
            .await
            .ok()
    }
    .unwrap_or_else(|| GoalDetailsPayload {
        icon: String::new(),
        base_type: String::new(),
        level_required: None,
        item_class: guess_item_class(raw_category),
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count: 0,
        last_unit_chaos: fallback_entry.map(|e| e.chaos).unwrap_or(0.0),
        history: Vec::new(),
    });

    // Ensure fallback live unit price is populated
    if payload.last_unit_chaos <= 0.0 {
        if let Some(entry) = fallback_entry {
            payload.last_unit_chaos = entry.chaos;
        }
    }

    let is_foulborn = name.to_ascii_lowercase().starts_with("foulborn ");

    // Enrich from PoEDB whenever mods/description/flavour/icon/properties/sec_descr are missing
    let skip_poedb = matches!(raw_category, "ClusterJewel" | "ValdoMap")
        || (raw_category == "Viscera"
            && !payload.implicit_mods.is_empty()
            && !payload.icon.is_empty());
    let needs_poedb = !skip_poedb
        && ((payload.implicit_mods.is_empty()
            && payload.explicit_mods.is_empty()
            && payload.mutated_mods.is_empty())
            || (is_foulborn && payload.mutated_mods.is_empty())
            || (matches!(raw_category, "SkillGem" | "ImbuedGem") && payload.sec_descr.is_empty())
            || (payload.flavour_text.is_empty() && payload.description.is_empty())
            || payload.icon.is_empty()
            || payload.properties.is_empty());

    if needs_poedb {
        let slugs = poedb_candidate_slugs(name, &payload.base_type, raw_category);
        for slug in slugs {
            if let Ok(enr) = fetch_poedb_site_tooltip_by_slug(
                client,
                PoedbSite::Poe1,
                &slug,
                raw_category,
                is_foulborn,
                variant,
            )
            .await
            {
                if payload.icon.is_empty() && !enr.icon.is_empty() {
                    payload.icon = enr.icon;
                }
                if payload.base_type.is_empty()
                    && !enr.base_type.is_empty()
                    && !enr.base_type.eq_ignore_ascii_case(name)
                {
                    payload.base_type = enr.base_type;
                }
                if payload.level_required.is_none() {
                    payload.level_required = enr.level_required;
                }
                if payload.properties.is_empty() && !enr.properties.is_empty() {
                    payload.properties = enr.properties;
                } else if !enr.properties.is_empty()
                    && matches!(
                        raw_category,
                        "SkillGem" | "ImbuedGem" | "ForbiddenJewel" | "Flask"
                    )
                {
                    let has_gem_lvl = payload.properties.iter().any(|x| x.starts_with("Level:"));
                    for p in enr.properties {
                        if has_gem_lvl && p.starts_with("Level:") {
                            continue;
                        }
                        if !payload
                            .properties
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(&p))
                        {
                            payload.properties.push(p);
                        }
                    }
                }
                if payload.sec_descr.is_empty() && !enr.sec_descr.is_empty() {
                    payload.sec_descr = enr.sec_descr;
                }
                if payload.implicit_mods.is_empty() && !enr.implicit_mods.is_empty() {
                    payload.implicit_mods = enr.implicit_mods;
                }
                if payload.explicit_mods.is_empty() && !enr.explicit_mods.is_empty() {
                    payload.explicit_mods = enr.explicit_mods;
                }
                if is_foulborn && payload.mutated_mods.is_empty() && !enr.mutated_mods.is_empty() {
                    for rep in &enr.foulborn_replaced_mods {
                        let rep_low = rep.to_ascii_lowercase();
                        payload
                            .explicit_mods
                            .retain(|m| m.to_ascii_lowercase() != rep_low);
                    }
                    payload.mutated_mods = enr.mutated_mods;
                }
                if enr.corrupted {
                    payload.corrupted = true;
                }
                if payload.flavour_text.is_empty() && !enr.flavour_text.is_empty() {
                    payload.flavour_text = enr.flavour_text;
                }
                if payload.description.is_empty() && !enr.description.is_empty() {
                    payload.description = enr.description;
                }
                break;
            }
        }
    }

    // Apply category-specific synthesis, variant adaptation, and deduplication
    apply_category_enrichment(&mut payload, name, variant, raw_category);
    adapt_flask_count_mods(&mut payload.explicit_mods, variant);
    adapt_flask_count_mods(&mut payload.mutated_mods, variant);
    dedup_preserve_order(&mut payload.properties);
    dedup_preserve_order(&mut payload.enchant_mods);
    dedup_preserve_order(&mut payload.implicit_mods);
    dedup_preserve_order(&mut payload.explicit_mods);
    dedup_preserve_order(&mut payload.mutated_mods);
    payload.tooltip_rev = GOAL_TOOLTIP_REV;

    // Reconstruct 7-day history from poe.ninja's sparkline if detail history was empty
    if payload.history.is_empty() {
        if let Some(entry) = fallback_entry {
            payload.history = build_history_from_sparkline(entry.chaos, &entry.sparkline);
        }
    }

    Ok(payload)
}

async fn fetch_stash_item_details(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
) -> Result<GoalDetailsPayload> {
    let overview_url = format!(
        "https://poe.ninja/poe1/api/economy/stash/current/item/overview?league={}&type={}",
        urlencoding::encode(league.trim()),
        urlencoding::encode(raw_category.trim()),
    );
    let root: serde_json::Value = client
        .get(&overview_url)
        .send()
        .await?
        .json()
        .await
        .context("Failed parsing poe.ninja item overview")?;

    let lines = root
        .get("lines")
        .and_then(|v| v.as_array())
        .context("No lines in item overview")?;

    let var_lower = variant.trim().to_ascii_lowercase();
    let matched = lines
        .iter()
        .find(|l| {
            let n = l.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !n.eq_ignore_ascii_case(name) {
                return false;
            }
            if var_lower.is_empty() {
                return true;
            }
            let v = l
                .get("variant")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let b = l
                .get("baseType")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let combined = if v.is_empty() {
                b.clone()
            } else if b.is_empty() {
                v.clone()
            } else {
                format!("{v}, {b}")
            };
            v == var_lower
                || combined == var_lower
                || b == var_lower
                || (!v.is_empty() && var_lower.starts_with(&v))
        })
        .or_else(|| {
            lines.iter().find(|l| {
                l.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
        })
        .context("Item not found in poe.ninja overview")?;

    let mut history = Vec::new();
    let mut detail_line: Option<serde_json::Value> = None;

    if let Some(details_id) = matched.get("detailsId").and_then(|v| v.as_str()) {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/stash/current/item/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
                if let Some(ln) = det.get("line") {
                    detail_line = Some(ln.clone());
                }
                let now = Utc::now();
                if let Some(arr) = det.get("history").and_then(|v| v.as_array()) {
                    for pt in arr {
                        let val = pt.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let days_ago = pt.get("daysAgo").and_then(|v| v.as_i64()).unwrap_or(0);
                        let cnt = pt.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        if val.is_finite() && val > 0.0 {
                            history.push(GoalHistoryPoint {
                                timestamp: now - ChronoDuration::days(days_ago),
                                chaos_value: val,
                                listing_count: cnt,
                            });
                        }
                    }
                    history.sort_by_key(|p| p.timestamp);
                }
            }
        }
    }

    // `poe.ninja` puts implicitModifiers & explicitModifiers inside `details.line`!
    let src = detail_line.as_ref().unwrap_or(matched);

    let icon = src
        .get("icon")
        .or_else(|| matched.get("icon"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let base_type = src
        .get("baseType")
        .or_else(|| matched.get("baseType"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let level_required = src
        .get("levelRequired")
        .or_else(|| matched.get("levelRequired"))
        .and_then(|v| v.as_u64())
        .filter(|&lv| lv > 0)
        .map(|lv| lv as u32);
    let raw_reported = src
        .get("itemClass")
        .or_else(|| matched.get("itemClass"))
        .and_then(|v| v.as_u64())
        .map(|c| c.min(255) as u8);
    let item_class = canonical_item_class(raw_category, raw_reported);
    let mut enchant_mods = extract_mod_texts(
        src.get("enchantModifiers")
            .or_else(|| matched.get("enchantModifiers")),
    );
    let mut implicit_mods = extract_mod_texts(
        src.get("implicitModifiers")
            .or_else(|| matched.get("implicitModifiers")),
    );
    let mut explicit_mods = extract_mod_texts(
        src.get("explicitModifiers")
            .or_else(|| matched.get("explicitModifiers")),
    );
    let mut mutated_mods = extract_mod_texts(
        src.get("mutatedModifiers")
            .or_else(|| matched.get("mutatedModifiers")),
    );
    let mut flavour_text = src
        .get("flavourText")
        .or_else(|| matched.get("flavourText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace('\r', "")
        .trim()
        .to_string();

    // When `poe.ninja` omits modifier arrays on rare / low-listing variants (e.g. `5 Flasks`
    // Mageblood or `5 Flasks` Foulborn Mageblood), inherit canonical mods from the highest-listing
    // sibling line with the same item name in the same overview payload!
    if implicit_mods.is_empty() && explicit_mods.is_empty() && mutated_mods.is_empty() {
        let var_head = variant
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let best_sibling = lines
            .iter()
            .filter(|l| {
                l.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
                    && (!extract_mod_texts(l.get("implicitModifiers")).is_empty()
                        || !extract_mod_texts(l.get("explicitModifiers")).is_empty()
                        || !extract_mod_texts(l.get("mutatedModifiers")).is_empty())
            })
            .max_by_key(|l| {
                let lv = l
                    .get("variant")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let var_bonus = u64::from(!var_head.is_empty() && lv == var_head) * 1_000_000;
                let mut_bonus = u64::from(!extract_mod_texts(l.get("mutatedModifiers")).is_empty())
                    * 100_000;
                let listings = l
                    .get("listingCount")
                    .or_else(|| l.get("count"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                var_bonus + mut_bonus + listings
            });
        if let Some(sib) = best_sibling {
            if enchant_mods.is_empty() {
                enchant_mods = extract_mod_texts(sib.get("enchantModifiers"));
            }
            implicit_mods = extract_mod_texts(sib.get("implicitModifiers"));
            explicit_mods = extract_mod_texts(sib.get("explicitModifiers"));
            mutated_mods = extract_mod_texts(sib.get("mutatedModifiers"));
            if flavour_text.is_empty() {
                flavour_text = sib
                    .get("flavourText")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .replace('\r', "")
                    .trim()
                    .to_string();
            }
        }
    }

    let listing_count = src
        .get("listingCount")
        .or_else(|| src.get("count"))
        .or_else(|| matched.get("listingCount"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let last_unit_chaos = src
        .get("chaosValue")
        .or_else(|| matched.get("chaosValue"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let mut properties = Vec::new();
    if let Some(it_type) = src
        .get("itemType")
        .or_else(|| matched.get("itemType"))
        .and_then(|v| v.as_str())
    {
        if !it_type.is_empty() && !it_type.eq_ignore_ascii_case(&base_type) {
            properties.push(it_type.to_string());
        }
    }
    if let Some(meta) = src.get("metadata").or_else(|| matched.get("metadata")) {
        let base_cls = meta.get("baseClass").and_then(|v| v.as_str()).unwrap_or("");
        let asc = meta.get("ascendancy").and_then(|v| v.as_str()).unwrap_or("");
        if !base_cls.is_empty() && !asc.is_empty() {
            properties.push(format!("Class: {base_cls} ({asc})"));
        } else if !asc.is_empty() {
            properties.push(format!("Ascendancy: {asc}"));
        }
    }
    if let Some(gl) = src
        .get("gemLevel")
        .or_else(|| matched.get("gemLevel"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
    {
        let gq = src
            .get("gemQuality")
            .or_else(|| matched.get("gemQuality"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if gq > 0 {
            properties.push(format!("Level: {gl}"));
            properties.push(format!("Quality: +{gq}%"));
        } else {
            properties.push(format!("Level: {gl}"));
        }
    }
    if let Some(mt) = src
        .get("mapTier")
        .or_else(|| matched.get("mapTier"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
    {
        properties.push(format!("Map Tier: {mt}"));
    }
    if let Some(lk) = src
        .get("links")
        .or_else(|| matched.get("links"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n >= 5)
    {
        properties.push(format!("{lk}-Link"));
    }
    let corrupted = src
        .get("corrupted")
        .or_else(|| matched.get("corrupted"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || (matches!(raw_category, "SkillGem" | "ImbuedGem")
            && variant.trim().ends_with('c')
            && variant.trim().chars().any(|c| c.is_ascii_digit()));

    Ok(GoalDetailsPayload {
        icon,
        base_type,
        level_required,
        item_class,
        properties,
        enchant_mods,
        implicit_mods,
        explicit_mods,
        mutated_mods,
        sec_descr: String::new(),
        corrupted,
        flavour_text,
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count,
        last_unit_chaos,
        history,
    })
}

async fn fetch_exchange_details(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    raw_category: &str,
    divine_chaos: f64,
) -> Result<GoalDetailsPayload> {
    let ov_url = format!(
        "https://poe.ninja/poe1/api/economy/exchange/current/overview?league={}&type={}",
        urlencoding::encode(league.trim()),
        urlencoding::encode(raw_category.trim()),
    );
    let root: serde_json::Value = client.get(&ov_url).send().await?.json().await?;
    let items = root
        .get("items")
        .and_then(|v| v.as_array())
        .context("No items in exchange overview")?;

    let item = items
        .iter()
        .find(|i| {
            i.get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .context("Item not found in exchange overview")?;

    let icon = normalize_poecdn_url(item.str_or("image", ""));
    let details_id = item.str_or("detailsId", "");

    let mut history = Vec::new();
    let mut listing_count = 0u32;
    let mut last_unit_chaos = 0.0f64;
    if !details_id.is_empty() {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/exchange/current/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
                if let Some(pairs) = det.arr_field("pairs") {
                    let chosen = pairs
                        .iter()
                        .filter(|p| matches!(p.str_field("id"), Some("chaos" | "divine")))
                        .max_by(|a, b| {
                            let va = a.f64_field("volumePrimaryValue").unwrap_or(0.0);
                            let vb = b.f64_field("volumePrimaryValue").unwrap_or(0.0);
                            let ha = a.arr_field("history").map(|x| x.len()).unwrap_or(0);
                            let hb = b.arr_field("history").map(|x| x.len()).unwrap_or(0);
                            va.total_cmp(&vb).then_with(|| ha.cmp(&hb))
                        })
                        .or_else(|| pairs.first());
                    if let Some(pair) = chosen {
                        let is_div = pair.str_field("id") == Some("divine");
                        let mult = if is_div { divine_chaos.max(1.0) } else { 1.0 };
                        listing_count = pair
                            .f64_field("volumePrimaryValue")
                            .unwrap_or(0.0)
                            .round() as u32;
                        if let Some(arr) = pair.arr_field("history") {
                            history = parse_ninja_exchange_pair_history(arr, mult, false);
                            if let Some(last) = history.last() {
                                last_unit_chaos = last.chaos_value;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(GoalDetailsPayload {
        icon,
        item_class: guess_item_class(raw_category),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count,
        last_unit_chaos,
        history,
        ..GoalDetailsPayload::default()
    })
}


fn extract_mod_texts(val: Option<&serde_json::Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let text = m
                        .get("text")
                        .and_then(|t| t.as_str())
                        .or_else(|| m.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())?;
                    // Filter gilded-fossil / corruption noise optional mods, keeping real roll mods
                    let is_opt = m
                        .get("optional")
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false);
                    if is_opt
                        && (text.eq_ignore_ascii_case("Item sells for much more to vendors")
                            || text.starts_with("Allocates "))
                    {
                        return None;
                    }
                    Some(text)
                })
                .collect()
        })
        .unwrap_or_default()
}

