//! Goal tracking, farming ETA projection, `poe.ninja`/`poe2scout`/`poedb.tw`/`poe2db.tw`
//! tooltip & price-history hydration, and PoE 2 Trade 2 Mageblood pricing.

mod poe1_goals;
mod poe2_goals;
mod poedb;

#[cfg(test)]
mod tests;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use crate::json_ext::JsonObjExt;
use poe_core::models::snapshot::NetWorthPoint;

pub use crate::notifications::send_goal_reached_notification;
pub use poe_core::models::goal::*;
pub use poe1_goals::fetch_goal_item_details_with_client;
pub use poe2_goals::{
    build_poe2_mageblood_trade_query, fetch_poe2_goal_item_details_with_client,
    fetch_poe2_trade2_mageblood_price, format_poe2_mageblood_variant, is_poe2_mageblood_goal,
    lookup_poe2_mages_legacy, normalize_poe2_unique_mods, parse_poe2_exchange_details_history,
    parse_poe2_mageblood_slots, parse_poe2_trade2_fetch_exalted,
    parse_poe2scout_daily_stats_history, parse_poe2scout_item_history,
    poe2_mageblood_duplicate_count, poe2_mageblood_legacy_counts, Poe2MagesLegacy,
    POE2_MAGES_LEGACIES,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtaBasis {
    Affordable,
    SessionRate,
    SnapshotRate { count: usize },
    NoRecentGain,
    NeedSnapshots,
}

pub struct GoalEtaEstimate {
    pub remaining_chaos: f64,
    pub progress_frac: f32,
    pub chaos_per_hour: Option<f64>,
    pub eta_hours: Option<f64>,
    pub basis: EtaBasis,
    pub basis_label: String,
}

/// Estimates how long it will take to reach `target_chaos` given your current budget,
/// preferring the active session's normalized 1-hour `Item Flow` rate and falling back to
/// a normalized trailing 60-minute window over recent SQLite snapshots (never extrapolating
/// short sub-hour snapshot gaps into unrealistic spikes).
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
            basis: EtaBasis::Affordable,
            basis_label: "Budget covers target price".to_string(),
        };
    }

    if session_chaos_per_hour > 1.0 {
        let eta_h = (remaining / session_chaos_per_hour).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(session_chaos_per_hour),
            eta_hours: Some(eta_h),
            basis: EtaBasis::SessionRate,
            basis_label: "Based on normalized 1h farming rate".to_string(),
        };
    }

    // Fallback: normalized trailing 60-minute window across recent DB snapshots (`[newest - 60m, newest]`
    // with a 1.0-hour minimum denominator so short 2-5m snapshot intervals never spike).
    let mut snapshot_rate: Option<(f64, usize)> = None;
    if snapshots.len() >= 2 {
        let newest = &snapshots[snapshots.len() - 1];
        let window_start = newest.timestamp - ChronoDuration::seconds(3600);
        let mut window_chaos = 0.0;
        let mut used_intervals = 0usize;
        for pair in snapshots.windows(2) {
            let prev = &pair[0];
            let curr = &pair[1];
            if curr.timestamp <= window_start {
                continue;
            }
            let dur_secs = curr
                .timestamp
                .signed_duration_since(prev.timestamp)
                .num_seconds();
            let weight = if dur_secs <= 0 {
                1.0
            } else {
                let overlap_start = prev.timestamp.max(window_start);
                let overlap_secs = curr
                    .timestamp
                    .signed_duration_since(overlap_start)
                    .num_seconds()
                    .max(0) as f64;
                (overlap_secs / (dur_secs as f64)).clamp(0.0, 1.0)
            };
            window_chaos += weight * (curr.total_chaos - prev.total_chaos);
            used_intervals += 1;
        }
        if used_intervals > 0 && window_chaos > 1.0 {
            snapshot_rate = Some((window_chaos, used_intervals + 1));
        }
    }

    if let Some((c_hr, pts)) = snapshot_rate {
        let eta_h = (remaining / c_hr).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(c_hr),
            eta_hours: Some(eta_h),
            basis: EtaBasis::SnapshotRate { count: pts },
            basis_label: format!("Based on normalized 1h ({pts} DB snapshots)"),
        };
    }

    if snapshots.len() >= 2 {
        GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: None,
            eta_hours: None,
            basis: EtaBasis::NoRecentGain,
            basis_label: "No positive currency gain in the last hour".to_string(),
        }
    } else {
        GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: None,
            eta_hours: None,
            basis: EtaBasis::NeedSnapshots,
            basis_label: "Need 2+ positive snapshots in the last hour".to_string(),
        }
    }
}

pub fn format_eta_hours(hours: f64) -> String {
    if hours <= 0.01 {
        return "Can buy now".to_string();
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


/// Parses a `poe.ninja` exchange `history` array (`[{ timestamp, rate, volumePrimaryValue? }]`)
/// into chronologically sorted `GoalHistoryPoint` entries scaled by `rate_mult`.
pub(super) fn parse_ninja_exchange_pair_history(
    hist_arr: &[serde_json::Value],
    rate_mult: f64,
    include_volume: bool,
) -> Vec<GoalHistoryPoint> {
    let mut pts = Vec::with_capacity(hist_arr.len());
    for row in hist_arr {
        let Some(ts_s) = row.str_field("timestamp") else {
            continue;
        };
        let Ok(ts) = DateTime::parse_from_rfc3339(ts_s) else {
            continue;
        };
        let Some(rate) = row.f64_field("rate").filter(|v| v.is_finite() && *v > 0.0) else {
            continue;
        };
        let listing_count = if include_volume {
            row.f64_field("volumePrimaryValue")
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0)
                .round()
                .clamp(0.0, u32::MAX as f64) as u32
        } else {
            0
        };
        pts.push(GoalHistoryPoint {
            timestamp: ts.with_timezone(&Utc),
            chaos_value: rate * rate_mult,
            listing_count,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

pub(super) fn guess_item_class(raw_cat: &str) -> u8 {
    canonical_item_class(raw_cat, None)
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

