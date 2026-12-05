use anyhow::{Context, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::pricing::PriceEntry;
use crate::tracker::NetWorthPoint;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalHistoryPoint {
    pub timestamp: DateTime<Utc>,
    pub chaos_value: f64,
    pub listing_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedGoal {
    pub id: i64,
    pub league: String,
    pub name: String,
    pub variant: String,
    pub raw_category: String,
    pub target_qty: u32,
    pub is_active_goal: bool,
    pub added_at: DateTime<Utc>,

    // Enriched item tooltip + historic price data from poe.ninja
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub flavour_text: String,
    pub listing_count: u32,
    pub history: Vec<GoalHistoryPoint>,
}

#[derive(Debug, Clone)]
pub struct GoalDetailsPayload {
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub flavour_text: String,
    pub listing_count: u32,
    pub history: Vec<GoalHistoryPoint>,
}

#[derive(Debug, Clone)]
pub struct GoalEtaEstimate {
    pub remaining_chaos: f64,
    pub progress_frac: f32,
    pub chaos_per_hour: Option<f64>,
    pub eta_hours: Option<f64>,
    pub basis_label: String,
}

/// Estimates how long it will take to reach `target_chaos` given your current budget,
/// using the latest SQLite net-worth snapshots (or active session farming rate as fallback).
pub fn estimate_goal_eta(
    target_chaos: f64,
    current_chaos: f64,
    snapshots: &[NetWorthPoint],
    session_chaos_per_hour: f64,
) -> GoalEtaEstimate {
    let target = target_chaos.max(1.0);
    let remaining = (target - current_chaos).max(0.0);
    let progress_frac = (current_chaos / target).clamp(0.0, 1.0) as f32;

    if remaining <= 0.5 {
        return GoalEtaEstimate {
            remaining_chaos: 0.0,
            progress_frac: 1.0,
            chaos_per_hour: None,
            eta_hours: Some(0.0),
            basis_label: "Budget covers target price".to_string(),
        };
    }

    // Use the latest up to 8 DB snapshots (finding a span >= 2 minutes for stable slope)
    let mut snapshot_rate: Option<(f64, usize)> = None;
    if snapshots.len() >= 2 {
        let window_start = snapshots.len().saturating_sub(8);
        let slice = &snapshots[window_start..];
        let newest = &slice[slice.len() - 1];
        // Pick the earliest point in this recent window that is at least 2 minutes older than newest
        if let Some((idx, oldest)) = slice
            .iter()
            .enumerate()
            .find(|(_, pt)| newest.timestamp.signed_duration_since(pt.timestamp).num_seconds() >= 120)
        {
            let secs = newest
                .timestamp
                .signed_duration_since(oldest.timestamp)
                .num_seconds() as f64;
            let hours = secs / 3600.0;
            let delta = newest.total_chaos - oldest.total_chaos;
            if hours > 0.0 && delta > 0.0 {
                let used_pts = slice.len() - idx;
                snapshot_rate = Some((delta / hours, used_pts));
            }
        }
    }

    if let Some((c_hr, pts)) = snapshot_rate {
        let eta_h = (remaining / c_hr).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(c_hr),
            eta_hours: Some(eta_h),
            basis_label: format!("Based on last {pts} DB snapshots"),
        };
    }

    if session_chaos_per_hour > 1.0 {
        let eta_h = (remaining / session_chaos_per_hour).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(session_chaos_per_hour),
            eta_hours: Some(eta_h),
            basis_label: "Based on current session runs".to_string(),
        };
    }

    GoalEtaEstimate {
        remaining_chaos: remaining,
        progress_frac,
        chaos_per_hour: None,
        eta_hours: None,
        basis_label: "Need 2+ spaced DB snapshots (or completed runs) for ETA".to_string(),
    }
}

pub fn format_eta_hours(hours: f64) -> String {
    if hours <= 0.01 {
        return "Ready now".to_string();
    }
    let total_mins = (hours * 60.0).round() as u64;
    if total_mins < 60 {
        return format!("~{}m", total_mins.max(1));
    }
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h < 48 {
        if m == 0 {
            format!("~{h}h")
        } else {
            format!("~{h}h {m}m")
        }
    } else {
        let d = h / 24;
        let rem_h = h % 24;
        format!("~{d}d {rem_h}h")
    }
}

fn is_exchange_category(raw_cat: &str) -> bool {
    matches!(
        raw_cat,
        "Currency"
            | "Fragment"
            | "DivinationCard"
            | "Essence"
            | "Fossil"
            | "Resonator"
            | "Scarab"
            | "Oil"
            | "DeliriumOrb"
            | "Tattoo"
            | "Omen"
            | "Artifact"
            | "KalguuranRune"
            | "Runegraft"
            | "AllflameEmber"
            | "EnshroudingCrystal"
            | "DjinnCoin"
            | "Ducat"
    )
}

/// Fetches rich item details (icon, implicit/explicit mods, flavour text, full league price history)
/// from `poe.ninja`'s official stash or exchange detail endpoints, with sparkline fallback.
pub async fn fetch_goal_item_details(
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
    fallback_entry: Option<&PriceEntry>,
    divine_chaos: f64,
) -> Result<GoalDetailsPayload> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("poe-wealth/0.1.0")
        .build()?;

    let mut payload = if is_exchange_category(raw_category) {
        fetch_exchange_details(&client, league, name, raw_category, divine_chaos)
            .await
            .ok()
    } else {
        fetch_stash_item_details(&client, league, name, variant, raw_category)
            .await
            .ok()
    }
    .unwrap_or_else(|| GoalDetailsPayload {
        icon: String::new(),
        base_type: raw_category.to_string(),
        level_required: None,
        item_class: guess_item_class(raw_category),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        flavour_text: String::new(),
        listing_count: 0,
        history: Vec::new(),
    });

    // If the detail history is empty, reconstruct 7-day history directly from poe.ninja's sparkline!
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

    let matched = lines
        .iter()
        .find(|l| {
            let n = l.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let v = l.get("variant").and_then(|v| v.as_str()).unwrap_or("");
            n.eq_ignore_ascii_case(name)
                && (variant.is_empty() || v.eq_ignore_ascii_case(variant))
        })
        .or_else(|| {
            lines.iter().find(|l| {
                l.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
        })
        .context("Item not found in poe.ninja overview")?;

    let icon = matched
        .get("icon")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let base_type = matched
        .get("baseType")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let level_required = matched
        .get("levelRequired")
        .and_then(|v| v.as_u64())
        .filter(|&lv| lv > 0)
        .map(|lv| lv as u32);
    let item_class = matched
        .get("itemClass")
        .and_then(|v| v.as_u64())
        .map(|c| c.min(255) as u8)
        .unwrap_or_else(|| guess_item_class(raw_category));
    let implicit_mods = extract_mod_texts(matched.get("implicitModifiers"));
    let explicit_mods = extract_mod_texts(matched.get("explicitModifiers"));
    let flavour_text = matched
        .get("flavourText")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace('\r', "")
        .trim()
        .to_string();
    let listing_count = matched
        .get("listingCount")
        .or_else(|| matched.get("count"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;

    let mut history = Vec::new();
    if let Some(details_id) = matched.get("detailsId").and_then(|v| v.as_str()) {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/stash/current/item/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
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

    Ok(GoalDetailsPayload {
        icon,
        base_type,
        level_required,
        item_class,
        implicit_mods,
        explicit_mods,
        flavour_text,
        listing_count,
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

    let raw_img = item.get("image").and_then(|v| v.as_str()).unwrap_or("");
    let icon = if raw_img.starts_with('/') {
        format!("https://web.poecdn.com{raw_img}")
    } else {
        raw_img.to_string()
    };
    let cat_label = item
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or(raw_category)
        .to_string();
    let details_id = item.get("detailsId").and_then(|v| v.as_str()).unwrap_or("");

    let mut history = Vec::new();
    let mut listing_count = 0u32;
    if !details_id.is_empty() {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/exchange/current/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
                if let Some(pairs) = det.get("pairs").and_then(|v| v.as_array()) {
                    // Prefer the `chaos` pair; otherwise convert `divine` pair using live divine rate
                    let chosen = pairs
                        .iter()
                        .find(|p| p.get("id").and_then(|v| v.as_str()) == Some("chaos"))
                        .or_else(|| {
                            pairs
                                .iter()
                                .find(|p| p.get("id").and_then(|v| v.as_str()) == Some("divine"))
                        })
                        .or_else(|| pairs.first());
                    if let Some(pair) = chosen {
                        let is_div = pair.get("id").and_then(|v| v.as_str()) == Some("divine");
                        let mult = if is_div { divine_chaos.max(20.0) } else { 1.0 };
                        listing_count = pair
                            .get("volumePrimaryValue")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                            .round() as u32;
                        if let Some(arr) = pair.get("history").and_then(|v| v.as_array()) {
                            for pt in arr {
                                let ts_s = pt.get("timestamp").and_then(|v| v.as_str()).unwrap_or("");
                                let rate = pt.get("rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                if let Ok(dt) = DateTime::parse_from_rfc3339(ts_s) {
                                    if rate.is_finite() && rate > 0.0 {
                                        history.push(GoalHistoryPoint {
                                            timestamp: dt.with_timezone(&Utc),
                                            chaos_value: rate * mult,
                                            listing_count: 0,
                                        });
                                    }
                                }
                            }
                            history.sort_by_key(|p| p.timestamp);
                        }
                    }
                }
            }
        }
    }

    Ok(GoalDetailsPayload {
        icon,
        base_type: cat_label,
        level_required: None,
        item_class: guess_item_class(raw_category),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        flavour_text: String::new(),
        listing_count,
        history,
    })
}

fn extract_mod_texts(val: Option<&serde_json::Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    m.get("text")
                        .and_then(|t| t.as_str())
                        .or_else(|| m.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn guess_item_class(raw_cat: &str) -> u8 {
    if raw_cat.starts_with("Unique") || raw_cat == "ForbiddenJewel" {
        3
    } else if raw_cat == "SkillGem" || raw_cat == "ImbuedGem" {
        4
    } else if raw_cat == "DivinationCard" {
        6
    } else {
        5
    }
}

pub fn build_history_from_sparkline(current_chaos: f64, sparkline: &[f32]) -> Vec<GoalHistoryPoint> {
    if sparkline.is_empty() || current_chaos <= 0.0 {
        return Vec::new();
    }
    let last_pct = sparkline.last().copied().unwrap_or(0.0) as f64;
    let base_chaos = current_chaos / (1.0 + last_pct / 100.0).max(0.05);
    let now = Utc::now();
    let n = sparkline.len();
    sparkline
        .iter()
        .enumerate()
        .map(|(i, &pct)| {
            let days_ago = (n - 1 - i) as i64;
            GoalHistoryPoint {
                timestamp: now - ChronoDuration::days(days_ago),
                chaos_value: (base_chaos * (1.0 + pct as f64 / 100.0)).max(0.1),
                listing_count: 0,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_farming_eta_from_recent_db_snapshots() {
        let now = Utc::now();
        let snaps = vec![
            NetWorthPoint {
                timestamp: now - ChronoDuration::minutes(120),
                total_chaos: 10_000.0,
                divine_chaos: 190.0,
                stash_chaos: 10_000.0,
                backpack_chaos: 0.0,
                item_count: 10,
            },
            NetWorthPoint {
                timestamp: now,
                total_chaos: 14_000.0,
                divine_chaos: 190.0,
                stash_chaos: 14_000.0,
                backpack_chaos: 0.0,
                item_count: 15,
            },
        ];
        // Rate = +4000c over 2h = 2000 c/hr. Remaining = 20000 - 14000 = 6000c => 3.0 hours!
        let est = estimate_goal_eta(20_000.0, 14_000.0, &snaps, 0.0);
        assert!((est.chaos_per_hour.unwrap() - 2000.0).abs() < 1.0);
        assert!((est.eta_hours.unwrap() - 3.0).abs() < 0.05);
        assert_eq!(format_eta_hours(est.eta_hours.unwrap()), "~3h");
        assert!((est.progress_frac - 0.7).abs() < 0.01);
    }
}
