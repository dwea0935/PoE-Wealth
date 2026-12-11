//! Path of Exile 2 goal details hydration (`poe.ninja/poe2`, `poe2scout`, `poe2db.tw`),
//! plus GGG Trade 2 live pricing for custom PoE 2 Mageblood Legacy affix combinations.

use anyhow::Result;
use chrono::{DateTime, Utc};
use std::time::Duration;

use poe_core::models::goal::{
    canonical_item_class, GoalDetailsPayload, GoalHistoryPoint, GOAL_TOOLTIP_REV,
};
use crate::http_util::{trade_get_text, trade_post_json};
use crate::json_ext::JsonObjExt;

use super::poedb::{clean_mod_line, fetch_poedb_site_tooltip_by_slug, poedb_slug, PoedbSite};
use super::{build_history_from_sparkline, parse_ninja_exchange_pair_history};

/// Parses daily historic price series from `poe.ninja/poe2/api/economy/exchange/current/details`,
/// converting rates into Exalted Orbs (PoE 2's base trade denomination).
pub fn parse_poe2_exchange_details_history(body: &str, divine_exalted: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(pairs) = root.arr_field("pairs") else {
        return Vec::new();
    };
    let div_ex = divine_exalted.max(1.0);
    let has_hist = |p: &&serde_json::Value| p.arr_field("history").is_some_and(|a| !a.is_empty());

    let chosen = pairs
        .iter()
        .find(|p| p.str_field("id").is_some_and(|s| s.eq_ignore_ascii_case("divine")) && has_hist(p))
        .or_else(|| {
            pairs
                .iter()
                .find(|p| p.str_field("id").is_some_and(|s| s.eq_ignore_ascii_case("exalted")) && has_hist(p))
        })
        .or_else(|| pairs.iter().find(has_hist));

    let Some(pair_obj) = chosen else {
        return Vec::new();
    };
    let pair_id = pair_obj.str_or("id", "divine");
    let multiplier = if pair_id.eq_ignore_ascii_case("exalted") { 1.0 } else { div_ex };
    let Some(hist_arr) = pair_obj.arr_field("history") else {
        return Vec::new();
    };
    parse_ninja_exchange_pair_history(hist_arr, multiplier, true)
}

/// Parses `api.poe2scout.com/poe2/Leagues/{league}/Items/{itemId}/DailyStatsHistory` JSON
/// into chronologically sorted `GoalHistoryPoint` entries scaled to the active league's Exalted rate.
pub fn parse_poe2scout_daily_stats_history(body: &str, price_scale: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(rows) = root.get("DailyStats").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let scale = if price_scale.is_finite() && price_scale > 0.0 {
        price_scale
    } else {
        1.0
    };
    let mut pts: Vec<GoalHistoryPoint> = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(day_s) = row.get("Time").and_then(|v| v.as_str()) else {
            continue;
        };
        let ts = if let Ok(nd) = chrono::NaiveDate::parse_from_str(day_s.trim(), "%Y-%m-%d") {
            let Some(ndt) = nd.and_hms_opt(0, 0, 0) else {
                continue;
            };
            DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc)
        } else if let Ok(dt) = DateTime::parse_from_rfc3339(day_s.trim()) {
            dt.with_timezone(&Utc)
        } else {
            continue;
        };
        let Some(price) = row
            .get("Close")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < crate::poe2_pricing::MAX_SANE_POE2_EXALTED_PRICE)
            .or_else(|| {
                row.get("Average")
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite() && *v > 0.0 && *v < crate::poe2_pricing::MAX_SANE_POE2_EXALTED_PRICE)
            })
        else {
            continue;
        };
        let vol = row
            .get("Volume")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        pts.push(GoalHistoryPoint {
            timestamp: ts,
            chaos_value: price * scale,
            listing_count: vol,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

/// Parses `api.poe2scout.com/poe2/Leagues/{league}/Items/{itemId}/History` JSON fallback
/// into chronologically sorted `GoalHistoryPoint` entries scaled to the active league's Exalted rate.
pub fn parse_poe2scout_item_history(body: &str, price_scale: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(rows) = root.get("PriceHistory").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let scale = if price_scale.is_finite() && price_scale > 0.0 {
        price_scale
    } else {
        1.0
    };
    let mut pts: Vec<GoalHistoryPoint> = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(ts_s) = row.get("Time").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(dt) = DateTime::parse_from_rfc3339(ts_s.trim()) else {
            continue;
        };
        let Some(price) = row
            .get("Price")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < crate::poe2_pricing::MAX_SANE_POE2_EXALTED_PRICE)
        else {
            continue;
        };
        let qty = row
            .get("Quantity")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        pts.push(GoalHistoryPoint {
            timestamp: dt.with_timezone(&Utc),
            chaos_value: price * scale,
            listing_count: qty,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

/// Official Path of Exile 2 `Mage's Legacy` affix definition for `Mageblood` (`Utility Belt`),
/// backed by GGG Trade 2 stat filter `explicit.stat_264262054|1..14`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poe2MagesLegacy {
    pub name: &'static str,
    pub stat_id: &'static str,
    pub short_effect: &'static str,
    pub full_effect: &'static str,
}

pub const POE2_MAGES_LEGACIES: &[Poe2MagesLegacy] = &[
    Poe2MagesLegacy {
        name: "Amethyst",
        stat_id: "explicit.stat_264262054|1",
        short_effect: "+45% Chaos Res",
        full_effect: "+45% to Chaos Resistance",
    },
    Poe2MagesLegacy {
        name: "Basalt",
        stat_id: "explicit.stat_264262054|2",
        short_effect: "150% inc. Armour",
        full_effect: "150% increased Armour",
    },
    Poe2MagesLegacy {
        name: "Bismuth",
        stat_id: "explicit.stat_264262054|3",
        short_effect: "+45% All Ele Res",
        full_effect: "+45% to all Elemental Resistances",
    },
    Poe2MagesLegacy {
        name: "Diamond",
        stat_id: "explicit.stat_264262054|4",
        short_effect: "75% inc. Crit Chance",
        full_effect: "75% increased Critical Hit Chance",
    },
    Poe2MagesLegacy {
        name: "Gold",
        stat_id: "explicit.stat_264262054|5",
        short_effect: "45% inc. Rarity",
        full_effect: "45% increased Rarity of Items found",
    },
    Poe2MagesLegacy {
        name: "Granite",
        stat_id: "explicit.stat_264262054|6",
        short_effect: "+2000 Armour",
        full_effect: "+2000 to Armour",
    },
    Poe2MagesLegacy {
        name: "Jade",
        stat_id: "explicit.stat_264262054|7",
        short_effect: "+2000 Evasion",
        full_effect: "+2000 to Evasion Rating",
    },
    Poe2MagesLegacy {
        name: "Quicksilver",
        stat_id: "explicit.stat_264262054|8",
        short_effect: "30% inc. Move Speed",
        full_effect: "30% increased Movement Speed",
    },
    Poe2MagesLegacy {
        name: "Ruby",
        stat_id: "explicit.stat_264262054|9",
        short_effect: "+60% Fire & +5% Max Fire Res",
        full_effect: "+60% to Fire Resistance and +5% to Maximum Fire Resistance",
    },
    Poe2MagesLegacy {
        name: "Sapphire",
        stat_id: "explicit.stat_264262054|10",
        short_effect: "+60% Cold & +5% Max Cold Res",
        full_effect: "+60% to Cold Resistance and +5% to Maximum Cold Resistance",
    },
    Poe2MagesLegacy {
        name: "Silver",
        stat_id: "explicit.stat_264262054|11",
        short_effect: "30% inc. Skill Speed",
        full_effect: "30% increased Skill Speed",
    },
    Poe2MagesLegacy {
        name: "Stibnite",
        stat_id: "explicit.stat_264262054|12",
        short_effect: "150% inc. Evasion",
        full_effect: "150% increased Evasion Rating",
    },
    Poe2MagesLegacy {
        name: "Sulphur",
        stat_id: "explicit.stat_264262054|13",
        short_effect: "60% inc. Damage, Consecrated Ground",
        full_effect: "60% increased Damage and Consecrated Ground (2.5m)",
    },
    Poe2MagesLegacy {
        name: "Topaz",
        stat_id: "explicit.stat_264262054|14",
        short_effect: "+60% Light & +5% Max Light Res",
        full_effect: "+60% to Lightning Resistance and +5% to Maximum Lightning Resistance",
    },
];

pub fn is_poe2_mageblood_goal(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("Mageblood")
}

pub fn lookup_poe2_mages_legacy(name: &str) -> Option<&'static Poe2MagesLegacy> {
    let cleaned = name
        .trim()
        .strip_prefix("Legacy of ")
        .or_else(|| name.trim().strip_prefix("legacy of "))
        .unwrap_or(name.trim())
        .trim();
    POE2_MAGES_LEGACIES
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(cleaned))
}

/// Parses a persisted PoE 2 `Mageblood` variant (e.g. `"2x Quicksilver, Silver, Gold"`) into
/// 4 ordered affix slots.
pub fn parse_poe2_mageblood_slots(variant: &str) -> [Option<&'static str>; 4] {
    let mut slots: [Option<&'static str>; 4] = [None; 4];
    let mut idx = 0usize;
    for part in variant.split(',') {
        let p = part.trim();
        if p.is_empty() || idx >= 4 {
            continue;
        }
        let (count, name_part) = if let Some((num_s, rest)) = p.split_once('x').or_else(|| p.split_once('X')) {
            if let Ok(n) = num_s.trim().parse::<usize>() {
                (n.clamp(1, 4), rest.trim())
            } else {
                (1, p)
            }
        } else {
            (1, p)
        };
        if let Some(leg) = lookup_poe2_mages_legacy(name_part) {
            for _ in 0..count {
                if idx < 4 {
                    slots[idx] = Some(leg.name);
                    idx += 1;
                }
            }
        }
    }
    slots
}

/// Aggregates selected PoE 2 `Mageblood` slots into `(legacy, count)` pairs sorted by descending
/// count then alphabetically by Legacy name.
pub fn poe2_mageblood_legacy_counts(
    slots: &[Option<&str>; 4],
) -> Vec<(&'static Poe2MagesLegacy, u32)> {
    let mut counts: Vec<(&'static Poe2MagesLegacy, u32)> = Vec::new();
    for slot in slots.iter().flatten() {
        if let Some(leg) = lookup_poe2_mages_legacy(slot) {
            if let Some((_, c)) = counts.iter_mut().find(|(l, _)| l.name == leg.name) {
                *c += 1;
            } else {
                counts.push((leg, 1));
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(b.0.name)));
    counts
}

/// Counts total duplicate `Mage's Legacy` stacks across the 4 slots (e.g. `2x Quicksilver, 2x Silver`
/// has `2` duplicates; `4x Quicksilver` has `3` duplicates).
pub fn poe2_mageblood_duplicate_count(slots: &[Option<&str>; 4]) -> u32 {
    poe2_mageblood_legacy_counts(slots)
        .into_iter()
        .map(|(_, c)| c.saturating_sub(1))
        .sum()
}

/// Formats 4 PoE 2 `Mageblood` slots into a canonical variant string (empty if all slots are `Any`).
pub fn format_poe2_mageblood_variant(slots: &[Option<&str>; 4]) -> String {
    let counts = poe2_mageblood_legacy_counts(slots);
    counts
        .into_iter()
        .map(|(leg, c)| {
            if c > 1 {
                format!("{c}x {}", leg.name)
            } else {
                leg.name.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Builds the official GGG Trade 2 search payload for a PoE 2 `Mageblood` matching `slots`.
pub fn build_poe2_mageblood_trade_query(slots: &[Option<&str>; 4]) -> serde_json::Value {
    let counts = poe2_mageblood_legacy_counts(slots);
    let filters: Vec<serde_json::Value> = counts
        .into_iter()
        .map(|(leg, c)| {
            serde_json::json!({
                "id": leg.stat_id,
                "value": { "min": c }
            })
        })
        .collect();
    let stats = if filters.is_empty() {
        Vec::new()
    } else {
        vec![serde_json::json!({
            "type": "and",
            "filters": filters
        })]
    };
    serde_json::json!({
        "query": {
            "status": { "option": "securable" },
            "name": "Mageblood",
            "type": "Utility Belt",
            "stats": stats
        },
        "sort": { "price": "asc" }
    })
}

fn poe2_trade2_price_to_exalted(
    amount: f64,
    currency: &str,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Option<f64> {
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    match currency.trim().to_ascii_lowercase().as_str() {
        "exalted" | "exalted-orb" => Some(amount),
        "divine" | "divine-orb" if divine_exalted > 0.0 => Some(amount * divine_exalted),
        "chaos" | "chaos-orb" if divine_exalted > 0.0 && divine_chaos > 0.0 => {
            Some(amount * (divine_exalted / divine_chaos))
        }
        "mirror" | "mirror-of-kalandra" if divine_exalted > 0.0 && mirror_divine > 0.0 => {
            Some(amount * mirror_divine * divine_exalted)
        }
        _ => None,
    }
}

/// Parses a GGG Trade 2 `/api/trade2/fetch/...` payload into a price-fixer-resistant market price
/// in Exalted Orbs (median of lowest listings, skipping the single lowest outlier when 4+ exist).
pub fn parse_poe2_trade2_fetch_exalted(
    body: &str,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Option<f64> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let rows = root.get("result").and_then(|v| v.as_array())?;
    let mut prices: Vec<f64> = rows
        .iter()
        .filter_map(|row| {
            let p = row.get("listing")?.get("price")?;
            let amount = p.get("amount")?.as_f64()?;
            let cur = p.get("currency")?.as_str()?;
            poe2_trade2_price_to_exalted(amount, cur, divine_exalted, divine_chaos, mirror_divine)
        })
        .collect();
    if prices.is_empty() {
        return None;
    }
    prices.sort_by(|a, b| a.total_cmp(b));
    let slice = if prices.len() >= 4 {
        &prices[1..prices.len().min(6)]
    } else {
        &prices[..]
    };
    let mid = slice.len() / 2;
    let est = if slice.len().is_multiple_of(2) {
        (slice[mid - 1] + slice[mid]) * 0.5
    } else {
        slice[mid]
    };
    (est.is_finite() && est > 0.0).then_some(est)
}

/// Queries GGG's public Trade 2 search & fetch API for live PoE 2 `Mageblood` listings matching
/// `slots` in `trade_league`, paced through the shared GGG Trade Search & Fetch rate limiters.
/// Returns `(estimated_exalted_price, total_live_listings)`.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_poe2_trade2_mageblood_price(
    client: &reqwest::Client,
    trade_search_limiter: &crate::rate_limit::GggRateLimiter,
    trade_fetch_limiter: &crate::rate_limit::GggRateLimiter,
    trade_league: &str,
    slots: &[Option<&str>; 4],
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Result<(f64, u32)> {
    let lg = trade_league.trim();
    let enc_lg = urlencoding::encode(if lg.is_empty() { "Standard" } else { lg });
    let search_url = format!("https://www.pathofexile.com/api/trade2/search/poe2/{enc_lg}");
    let body = build_poe2_mageblood_trade_query(slots);
    let search_val: serde_json::Value = trade_post_json(
        client,
        trade_search_limiter,
        &search_url,
        &body,
        Duration::from_secs(12),
        None,
        "Trade 2 search",
    )
    .await?;
    let total = search_val.u64_field("total").unwrap_or(0).min(u32::MAX as u64) as u32;
    let qid = search_val.str_or("id", "");
    let ids: Vec<&str> = search_val
        .arr_field("result")
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).take(8).collect())
        .unwrap_or_default();
    if total == 0 || ids.is_empty() || qid.is_empty() {
        return Ok((0.0, total));
    }
    let fetch_url = format!(
        "https://www.pathofexile.com/api/trade2/fetch/{}?query={}&realm=poe2",
        ids.join(","),
        urlencoding::encode(qid)
    );
    let ftext = trade_get_text(
        client,
        trade_fetch_limiter,
        &fetch_url,
        Duration::from_secs(12),
        None,
        "Trade 2 fetch",
    )
    .await?;
    let est_ex = parse_poe2_trade2_fetch_exalted(&ftext, divine_exalted, divine_chaos, mirror_divine)
        .unwrap_or(0.0);
    Ok((est_ex, total))
}

fn collapse_repeated_mod_lines(mods: &mut Vec<String>) {
    let mut order: Vec<(String, u32)> = Vec::with_capacity(mods.len());
    for raw in mods.drain(..) {
        let cleaned = clean_mod_line(&raw);
        if cleaned.is_empty() {
            continue;
        }
        if let Some((_, cnt)) = order
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(&cleaned))
        {
            *cnt += 1;
        } else {
            order.push((cleaned, 1));
        }
    }
    for (line, cnt) in order {
        if cnt == 1 {
            mods.push(line);
        } else {
            let formatted = match line.to_ascii_lowercase().as_str() {
                "random desecrated prefix" => format!("Rolls {cnt} Random Desecrated Prefixes"),
                "random desecrated suffix" => format!("Rolls {cnt} Random Desecrated Suffixes"),
                "lich's desecrated prefix" => format!("Rolls {cnt} Lich's Desecrated Prefixes"),
                "lich's desecrated suffix" => format!("Rolls {cnt} Lich's Desecrated Suffixes"),
                _ => format!("{cnt}x {line}"),
            };
            mods.push(formatted);
        }
    }
}

/// Cleans and normalizes PoE 2 unique item modifiers from `poe2db.tw` so no unique displays
/// repeated raw placeholders (e.g. 4x `Legacy of Mage's Legacy` or 2x `[Custom Desecrated prefix]`),
/// leaked datamined stat strings, or empty bodies (e.g. `Megalomaniac`).
pub fn normalize_poe2_unique_mods(
    name: &str,
    variant: &str,
    implicit_mods: &mut Vec<String>,
    explicit_mods: &mut Vec<String>,
) {
    collapse_repeated_mod_lines(implicit_mods);

    if is_poe2_mageblood_goal(name) {
        explicit_mods.retain(|m| {
            let low = m.trim().to_ascii_lowercase();
            !low.contains("legacy of mage's legacy") && !low.starts_with("legacy of ")
        });
        collapse_repeated_mod_lines(explicit_mods);

        let slots = parse_poe2_mageblood_slots(variant);
        let counts = poe2_mageblood_legacy_counts(&slots);
        let mut prefix_lines: Vec<String> = Vec::new();
        if counts.is_empty() {
            prefix_lines.push("Rolls 4 Random Mage's Legacies (duplicates stack)".to_string());
        } else {
            for (leg, cnt) in counts {
                if cnt > 1 {
                    prefix_lines.push(format!(
                        "{cnt}x Legacy of {} ({})",
                        leg.name, leg.short_effect
                    ));
                } else {
                    prefix_lines.push(format!("Legacy of {} ({})", leg.name, leg.short_effect));
                }
            }
        }
        let has_dup_mod = explicit_mods
            .iter()
            .any(|m| m.to_ascii_lowercase().contains("increased effect per duplicate"));
        if !has_dup_mod {
            explicit_mods.push(
                "All Mage's Legacies have (25-50)% increased effect per duplicate Mage's Legacy you have"
                    .to_string(),
            );
        }
        prefix_lines.extend(std::mem::take(explicit_mods));
        *explicit_mods = prefix_lines;
        return;
    }

    collapse_repeated_mod_lines(explicit_mods);

    if name.trim().eq_ignore_ascii_case("Megalomaniac") && explicit_mods.is_empty() {
        explicit_mods.push("Allocates 2 Random Notable Passive Skills".to_string());
    }
}

/// Fetches PoE 2 goal details concurrently from `poe2scout` (for Uniques) or `poe.ninja/poe2`
/// (for exchange items), GGG Trade 2 (for custom PoE 2 `Mageblood` affix combinations),
/// plus `poe2db.tw` (authentic PoE 2 item properties, mods, and flavour text).
#[allow(clippy::too_many_arguments)]
pub async fn fetch_poe2_goal_item_details_with_client(
    client: &reqwest::Client,
    trade_search_limiter: &crate::rate_limit::GggRateLimiter,
    trade_fetch_limiter: &crate::rate_limit::GggRateLimiter,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
    api_type: &str,
    details_id: &str,
    scout_league: &str,
    scout_item_id: Option<u64>,
    scout_exalted_scale: f64,
    fallback_base_type: &str,
    fallback_listing_count: u32,
    fallback_exalted: f64,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
    fallback_icon: &str,
    fallback_sparkline: &[f32],
) -> GoalDetailsPayload {
    let history_fut = async {
        if let Some(item_id) = scout_item_id {
            if !scout_league.trim().is_empty() {
                let enc_lg = urlencoding::encode(scout_league.trim());
                let daily_url = format!(
                    "{}/poe2/Leagues/{enc_lg}/Items/{item_id}/DailyStatsHistory?dayCount=90",
                    poe_core::league::POE2SCOUT_API_BASE
                );
                if let Ok(resp) = client
                    .get(&daily_url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            let pts = parse_poe2scout_daily_stats_history(&text, scout_exalted_scale);
                            if !pts.is_empty() {
                                return pts;
                            }
                        }
                    }
                }
                let hist_url = format!(
                    "{}/poe2/Leagues/{enc_lg}/Items/{item_id}/History?logCount=90&referenceCurrency=exalted",
                    poe_core::league::POE2SCOUT_API_BASE
                );
                if let Ok(resp) = client
                    .get(&hist_url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            let pts = parse_poe2scout_item_history(&text, scout_exalted_scale);
                            if !pts.is_empty() {
                                return pts;
                            }
                        }
                    }
                }
            }
            return Vec::new();
        }
        if api_type.trim().is_empty() || details_id.trim().is_empty() {
            return Vec::new();
        }
        let url = format!(
            "https://poe.ninja/poe2/api/economy/exchange/current/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(api_type.trim()),
            urlencoding::encode(details_id.trim()),
        );
        let Ok(resp) = client
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(text) = resp.text().await else {
            return Vec::new();
        };
        parse_poe2_exchange_details_history(&text, divine_exalted)
    };

    let poe2db_fut = async {
        let slug = poedb_slug(name);
        let mut candidates = vec![slug.clone()];
        if name.contains('\'') || name.contains('\u{2019}') {
            let alt_apos = name.trim().replace(' ', "_");
            if !alt_apos.is_empty() && !candidates.contains(&alt_apos) {
                candidates.push(alt_apos);
            }
        }
        if let Some(paren) = name.find('(') {
            let alt = poedb_slug(name[..paren].trim());
            if !alt.is_empty() && !candidates.contains(&alt) {
                candidates.push(alt);
            }
        }
        for cand in candidates {
            if let Ok(parsed) =
                fetch_poedb_site_tooltip_by_slug(client, PoedbSite::Poe2, &cand, raw_category, false, "").await
            {
                return Some(parsed);
            }
        }
        None
    };

    let mb_slots = is_poe2_mageblood_goal(name).then(|| parse_poe2_mageblood_slots(variant));
    let is_custom_mageblood = mb_slots
        .as_ref()
        .is_some_and(|s| s.iter().any(|x| x.is_some()));

    let trade2_fut = async {
        if let Some(slots) = mb_slots.filter(|s| s.iter().any(|x| x.is_some())) {
            fetch_poe2_trade2_mageblood_price(
                client,
                trade_search_limiter,
                trade_fetch_limiter,
                league,
                &slots,
                divine_exalted,
                divine_chaos,
                mirror_divine,
            )
            .await
            .ok()
        } else {
            None
        }
    };

    let (mut history, tooltip_opt, trade2_opt) = tokio::join!(history_fut, poe2db_fut, trade2_fut);
    if history.is_empty() && fallback_exalted > 0.0 && !fallback_sparkline.is_empty() {
        history = build_history_from_sparkline(fallback_exalted, fallback_sparkline);
    }

    let (last_unit, listing_count) = if is_custom_mageblood {
        if let Some((trade_ex, trade_total)) = trade2_opt {
            let unit = if trade_ex > 0.0 {
                trade_ex
            } else {
                fallback_exalted
            };
            (unit, trade_total)
        } else {
            (fallback_exalted, fallback_listing_count)
        }
    } else {
        let unit = if fallback_exalted > 0.0 {
            fallback_exalted
        } else {
            history
                .last()
                .map(|p| p.chaos_value)
                .filter(|&v| v > 0.0)
                .unwrap_or(0.0)
        };
        let count = if fallback_listing_count > 0 {
            fallback_listing_count
        } else {
            history
                .last()
                .map(|p| p.listing_count)
                .unwrap_or(0)
        };
        (unit, count)
    };

    let mut payload = GoalDetailsPayload {
        icon: fallback_icon.to_string(),
        base_type: fallback_base_type.to_string(),
        item_class: canonical_item_class(raw_category, None),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count,
        last_unit_chaos: last_unit,
        history,
        ..GoalDetailsPayload::default()
    };

    if let Some(tip) = tooltip_opt {
        if payload.icon.trim().is_empty() && !tip.icon.trim().is_empty() {
            payload.icon = tip.icon;
        }
        if !tip.base_type.trim().is_empty() {
            payload.base_type = tip.base_type;
        }
        payload.level_required = tip.level_required;
        payload.properties = tip.properties;
        payload.implicit_mods = tip.implicit_mods;
        payload.explicit_mods = tip.explicit_mods;
        payload.mutated_mods = tip.mutated_mods;
        payload.sec_descr = tip.sec_descr;
        payload.corrupted = tip.corrupted;
        payload.flavour_text = tip.flavour_text;
        payload.description = tip.description;
    }

    normalize_poe2_unique_mods(
        name,
        variant,
        &mut payload.implicit_mods,
        &mut payload.explicit_mods,
    );

    payload
}

