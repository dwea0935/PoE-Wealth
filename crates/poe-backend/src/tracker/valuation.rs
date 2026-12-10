//! Pure stash valuation, economy baselines, snapshot diffing, session rolling-hour math,
//! and price-spike quarantine / repair logic.

#[allow(unused_imports)]
use super::*;
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use crate::db::{PriceSpikeGuardRow, SnapshotFilteredSpike, WealthDb};
use crate::poe_api::NormalizedItem;
use crate::pricing::{PriceTable, PricedMatch};

pub(crate) fn auto_repair_historical_ceiling_spikes(
    g: &mut TrackerState,
    db: &WealthDb,
    stash_items: &[NormalizedItem],
) -> usize {
    if g.prices.total_entries == 0 {
        return 0;
    }
    let league = g.config.league.clone();
    let min_jump = g.divine_chaos().max(20.0) * SPIKE_MIN_STACK_DIVINES;

    let confirmed_names: HashSet<String> = g
        .price_spike_guards
        .values()
        .filter(|gr| gr.decision == "confirmed")
        .map(|gr| gr.item_name.trim().to_ascii_lowercase())
        .collect();

    let mut cards_by_name: HashMap<String, NormalizedItem> = HashMap::new();
    for it in stash_items {
        if it.frame_type == 6 {
            cards_by_name
                .entry(it.display_name.trim().to_ascii_lowercase())
                .or_insert_with(|| it.clone());
        }
    }
    let mut loaded_all_cards = false;
    let is_div_card_in_prices = |name_lc: &str, prices: &PriceTable| -> bool {
        prices.by_name.get(name_lc).is_some_and(|rows| {
            rows.iter()
                .any(|e| e.category.eq_ignore_ascii_case("DivinationCard"))
        })
    };
    let ensure_card_lookup = |name_lc: &str,
                              prices: &PriceTable,
                              cards: &mut HashMap<String, NormalizedItem>,
                              loaded_all: &mut bool| {
        if !cards.contains_key(name_lc) && !*loaded_all && is_div_card_in_prices(name_lc, prices) {
            *loaded_all = true;
            if let Ok(db_cards) = db.load_divination_card_samples(&league) {
                for (k, it) in db_cards {
                    cards.entry(k).or_insert(it);
                }
            }
        }
    };

    let mut repaired = 0usize;
    if let Ok(candidates) = db.find_historical_price_spike_candidates(&league, min_jump) {
        for (snap_id, name, _prev_u, curr_u) in candidates {
            let name_lc = name.trim().to_ascii_lowercase();
            if confirmed_names.contains(&name_lc) {
                continue;
            }
            ensure_card_lookup(&name_lc, &g.prices, &mut cards_by_name, &mut loaded_all_cards);
            let sample_card = cards_by_name.get(&name_lc);
            if let Some((max_sane, act_kind, act_reason)) = g
                .prices
                .deterministic_item_ceiling_details(&name, sample_card)
            {
                if curr_u > max_sane {
                    if let Ok(Some(_)) = db.revert_historical_price_spike(
                        &league,
                        snap_id,
                        &name,
                        Some(max_sane),
                        Some((act_kind, &act_reason)),
                    ) {
                        repaired += 1;
                    }
                }
            }
        }
    }

    // Also scrub any poisoned rolling baseline entry exceeding a deterministic vendor/card ceiling
    if let Ok(base_map) = db.load_snapshot_baseline(&league) {
        for bs in base_map.values() {
            if bs.unit_chaos <= 15.0 {
                continue;
            }
            let name_lc = bs.name.trim().to_ascii_lowercase();
            if confirmed_names.contains(&name_lc) {
                continue;
            }
            ensure_card_lookup(&name_lc, &g.prices, &mut cards_by_name, &mut loaded_all_cards);
            let sample_card = cards_by_name.get(&name_lc);
            if let Some(max_sane) = g
                .prices
                .deterministic_item_ceiling_chaos(&bs.name, sample_card)
            {
                if bs.unit_chaos > max_sane {
                    let clamped = sample_card
                        .and_then(|it| g.prices.price_item(it))
                        .map(|m| m.unit_chaos)
                        .unwrap_or(0.0);
                    if db
                        .clamp_poisoned_baseline_item(&league, &bs.name, max_sane, clamped)
                        .unwrap_or(false)
                    {
                        repaired += 1;
                    }
                }
            }
        }
    }

    if repaired > 0 {
        refresh_snapshots_state_from_db(g, db);
    }
    repaired
}


pub(super) fn detect_active_session_anchor(
    snapshots: &[EconomySnapshot],
    now: DateTime<Utc>,
) -> (DateTime<Utc>, f64) {
    let Some(last) = snapshots.last() else {
        return (now, 0.0);
    };
    if now.signed_duration_since(last.timestamp).num_minutes() > 120 {
        return (now, last.total_chaos);
    }
    let mut anchor_idx = snapshots.len() - 1;
    while anchor_idx > 0 {
        let gap_mins = snapshots[anchor_idx]
            .timestamp
            .signed_duration_since(snapshots[anchor_idx - 1].timestamp)
            .num_minutes();
        if gap_mins <= 120 {
            anchor_idx -= 1;
        } else {
            break;
        }
    }
    (
        snapshots[anchor_idx].timestamp,
        snapshots[anchor_idx].total_chaos,
    )
}

pub(super) fn snapshot_physical_flow_chaos(snap: &EconomySnapshot, prev_total_chaos: f64) -> f64 {
    if !snap.deltas.is_empty() && snap.deltas.len() < 120 {
        snap.deltas.iter().map(|d| d.total_chaos).sum()
    } else if snap.deltas.is_empty() && !snap.price_deltas.is_empty() {
        0.0
    } else {
        let price_shift: f64 = snap.price_deltas.iter().map(|p| p.total_chaos).sum();
        (snap.total_chaos - prev_total_chaos) - price_shift
    }
}

pub(super) fn accumulate_rolling_hour_interval(
    window_start: DateTime<Utc>,
    a: DateTime<Utc>,
    b: DateTime<Utc>,
    flow_gain: f64,
) -> f64 {
    if b <= window_start {
        return 0.0;
    }
    let dur_secs = b.signed_duration_since(a).num_seconds();
    let weight = if dur_secs <= 0 {
        1.0
    } else {
        let overlap_start = a.max(window_start);
        let overlap_secs = b.signed_duration_since(overlap_start).num_seconds().max(0) as f64;
        (overlap_secs / (dur_secs as f64)).clamp(0.0, 1.0)
    };
    weight * flow_gain
}

pub(super) fn recompute_session_from_snapshots(g: &mut TrackerState) {
    g.net_worth_history = Arc::new(
        g.snapshots
            .iter()
            .map(EconomySnapshot::to_net_worth_point)
            .collect(),
    );

    let in_session: Vec<&EconomySnapshot> = g
        .snapshots
        .iter()
        .filter(|s| s.timestamp >= g.session_started_at)
        .collect();
    if in_session.is_empty() {
        g.session_profit_chaos = 0.0;
        g.session_elapsed_secs = 0;
        g.hourly_rate_chaos = 0.0;
        return;
    }

    let first = in_session[0];
    let last = *in_session.last().unwrap();
    let has_prior_snapshot = g
        .snapshots
        .iter()
        .any(|s| s.timestamp < g.session_started_at);

    let anchored_to_first = if first.timestamp == g.session_started_at {
        g.session_baseline_chaos = first.total_chaos;
        true
    } else if has_prior_snapshot {
        false
    } else {
        // Original baseline snapshot was deleted (no earlier snapshot exists): re-anchor cleanly
        // to the earliest surviving session snapshot so Session & div/hr update live.
        g.session_started_at = first.timestamp;
        g.session_baseline_chaos = first.total_chaos;
        true
    };

    if anchored_to_first && in_session.len() < 2 {
        g.session_profit_chaos = 0.0;
        g.session_elapsed_secs = 0;
        g.hourly_rate_chaos = 0.0;
        return;
    }

    if anchored_to_first {
        g.session_profit_chaos = last.total_chaos - first.total_chaos;
        g.session_elapsed_secs = last
            .timestamp
            .signed_duration_since(first.timestamp)
            .num_seconds()
            .max(1) as u64;
    } else {
        g.session_profit_chaos = last.total_chaos - g.session_baseline_chaos;
        g.session_elapsed_secs = last
            .timestamp
            .signed_duration_since(g.session_started_at)
            .num_seconds()
            .max(1) as u64;
    }

    // Trailing 60-minute normalized `Item Flow` window (`[last - 60m, last]`):
    // - Sub-hour sessions normalize over a full 1.0-hour unit (preventing +20 div/hr spikes on 3m gaps).
    // - Multi-hour sessions slide smoothly over the trailing 60 minutes, linearly weighting straddling intervals.
    // - Market repricings (`price_deltas`) are excluded so `poe.ninja` swings never inflate farming speed.
    let window_start = (last.timestamp - chrono::Duration::seconds(3600)).max(g.session_started_at);
    let mut window_chaos = 0.0;
    if !anchored_to_first {
        let first_gain = snapshot_physical_flow_chaos(first, g.session_baseline_chaos);
        window_chaos += accumulate_rolling_hour_interval(
            window_start,
            g.session_started_at,
            first.timestamp,
            first_gain,
        );
    }
    for pair in in_session.windows(2) {
        let prev = pair[0];
        let curr = pair[1];
        let gain = snapshot_physical_flow_chaos(curr, prev.total_chaos);
        window_chaos +=
            accumulate_rolling_hour_interval(window_start, prev.timestamp, curr.timestamp, gain);
    }
    g.hourly_rate_chaos = window_chaos.max(0.0);
}

pub(super) fn fallback_raw_category(item: &NormalizedItem) -> &'static str {
    match item.frame_type {
        6 => "Div Card",
        3 => "Unique",
        4 => "Skill Gem",
        5 => "Currency",
        _ => "Item",
    }
}

/// Collects all active filtered / clamped / quarantined API price anomalies on currently held
/// stash items (`>= 1 Divine` total avoided inflation) so the saved snapshot preserves a transparent
/// audit trail under `Snapshots -> Price Changes -> Filtered Spikes`.
pub(crate) fn collect_snapshot_filtered_spikes<T: std::borrow::Borrow<NormalizedItem>>(
    raw_stash_items: &[T],
    prices: &PriceTable,
    guards: &HashMap<String, PriceSpikeGuardRow>,
    divine_chaos: f64,
) -> Vec<SnapshotFilteredSpike> {
    struct AggRow {
        label: String,
        category: String,
        qty: u32,
        applied_unit: f64,
        raw_api_unit: Option<f64>,
        action_kind: &'static str,
        reason: String,
        icon: String,
    }

    let min_avoided = divine_chaos.max(20.0);
    let mut map: HashMap<String, AggRow> = HashMap::new();

    for raw_item in raw_stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let Some(m) = prices.price_item(item) else {
            continue;
        };
        let (key, label) = raw_baseline_identity_and_label(item);

        // 1. Deterministic 3:1 vendor or Divination Card turn-in clamp
        let mut hit: Option<(f64, f64, &'static str, String)> = prices
            .inspect_item_clamp(item, m.unit_chaos)
            .map(|(raw_c, kind, note)| (raw_c, m.unit_chaos, kind, note));

        // 2. Quarantined (`pending`) or user-clamped (`rejected`) spike guard
        if hit.is_none() {
            if let Some(gr) = guards.get(&key) {
                if (gr.decision == "pending" || gr.decision == "rejected")
                    && m.unit_chaos > gr.safe_unit_chaos + 1.0
                {
                    let (kind, note) = if gr.decision == "pending" {
                        (
                            "quarantined",
                            "Held at historic price pending 7-day graph confirmation".to_string(),
                        )
                    } else {
                        (
                            "rejected",
                            "Excluded speculative API spike (kept historic price)".to_string(),
                        )
                    };
                    hit = Some((m.unit_chaos, gr.safe_unit_chaos.max(0.0), kind, note));
                }
            }
        }

        if let Some((raw_u, safe_u, kind, reason)) = hit {
            if guards
                .get(&key)
                .is_some_and(|gr| gr.decision == "confirmed" && gr.safe_unit_chaos >= raw_u * 0.9)
            {
                continue;
            }
            map.entry(key)
                .and_modify(|e| {
                    e.qty = e.qty.saturating_add(item.stack_size);
                    if e.icon.is_empty() && !item.icon.is_empty() {
                        e.icon = item.icon.clone();
                    }
                })
                .or_insert_with(|| AggRow {
                    label,
                    category: m.category,
                    qty: item.stack_size,
                    applied_unit: safe_u,
                    raw_api_unit: Some(raw_u),
                    action_kind: kind,
                    reason,
                    icon: item.icon.clone(),
                });
        }
    }

    let mut out: Vec<SnapshotFilteredSpike> = map
        .into_values()
        .filter_map(|r| {
            let raw_u = r.raw_api_unit?;
            let avoided = (raw_u - r.applied_unit).max(0.0) * (r.qty as f64);
            if avoided < min_avoided {
                return None;
            }
            Some(SnapshotFilteredSpike {
                name: r.label,
                category: r.category,
                quantity: r.qty,
                raw_unit_chaos: raw_u,
                safe_unit_chaos: r.applied_unit,
                avoided_chaos: avoided,
                action_kind: r.action_kind.to_string(),
                reason: r.reason,
                icon: r.icon,
            })
        })
        .collect();
    out.sort_by(|a, b| b.avoided_chaos.total_cmp(&a.avoided_chaos));
    out
}

pub(super) fn is_legacy_baseline(map: &HashMap<String, BaselineStack>) -> bool {
    !map.is_empty() && map.keys().any(|k| !k.starts_with("v2|"))
}

pub(super) fn raw_baseline_identity_and_label(item: &NormalizedItem) -> (String, String) {
    let name_lower = item.display_name.to_ascii_lowercase();
    let mut key = format!("v2|{name_lower}|ft{}", item.frame_type);
    let mut label = item.display_name.clone();

    if item.frame_type == 4 {
        let lvl = item.gem_level.unwrap_or(1);
        let qual = item.gem_quality.unwrap_or(0);
        let corr = if item.corrupted { "c" } else { "" };
        key.push_str(&format!("|{lvl}/{qual}{corr}"));
        if let Some(imp) = item.tooltip.implicit_mods.first() {
            if !imp.trim().is_empty() {
                key.push_str(&format!("|{}", imp.trim().to_ascii_lowercase()));
            }
        }
        if lvl > 1 || qual > 0 || item.corrupted {
            label = format!("{} ({lvl}/{qual}{corr})", item.display_name);
        }
    } else if matches!(item.frame_type, 3 | 9 | 10) {
        let link_tag = if item.links >= 6 {
            "6l"
        } else if item.links == 5 {
            "5l"
        } else {
            "0l"
        };
        let flasks = item.flask_count_hint.unwrap_or(0);
        let voices =
            crate::trade_pricing::extract_voices_passive_count(&item.tooltip.explicit_mods)
                .unwrap_or(0);
        key.push_str(&format!(
            "|{}|{link_tag}|f{flasks}|v{voices}",
            item.base_type.to_ascii_lowercase()
        ));
    } else if item.frame_type == 15 {
        if let Some(imp) = item.tooltip.implicit_mods.first() {
            key.push('|');
            key.push_str(&crate::pricing::normalize_poe_mod_template(imp));
        }
    } else if item.is_map() {
        key.push_str(&format!(
            "|t{}|{}",
            item.map_tier.unwrap_or(0),
            item.map_hint.as_deref().unwrap_or("").to_ascii_lowercase()
        ));
    }

    (key, label)
}

/// Builds a price-independent canonical economy baseline directly from raw SQLite `stash_items`
/// across the checked tabs (never filtered by `min_item_chaos` or transient `poe.ninja` delistings),
/// discriminated by physical item variant dimensions (gem level/quality/corrupted, unique links/flasks/
/// Voices passives/base, map tier/influence, Viscera implicit).
#[cfg(test)]
pub fn build_raw_economy_baseline(
    raw_stash_items: &[NormalizedItem],
    prices: &PriceTable,
) -> HashMap<String, BaselineStack> {
    build_raw_economy_baseline_guarded(raw_stash_items, prices, &HashMap::new())
}

/// Guard-aware economy baseline builder: substitutes `guard.safe_unit_chaos` whenever an item
/// is quarantined (`pending`) or user-clamped (`rejected`), ensuring neither `Item Flow` (`Divine/hr`)
/// nor `Price Changes` nor `snapshot_baseline_items` ever records an unconfirmed spike.
pub fn build_raw_economy_baseline_guarded<T: std::borrow::Borrow<NormalizedItem>>(
    raw_stash_items: &[T],
    prices: &PriceTable,
    guards: &HashMap<String, PriceSpikeGuardRow>,
) -> HashMap<String, BaselineStack> {
    let mut map: HashMap<String, BaselineStack> = HashMap::new();
    for raw_item in raw_stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let (key, label) = raw_baseline_identity_and_label(item);
        let (category, mut unit_chaos) = match prices.price_item(item) {
            Some(m) => (m.category, m.unit_chaos),
            None => (fallback_raw_category(item).to_string(), 0.0),
        };
        if let Some(gr) = guards.get(&key) {
            if gr.decision == "pending" || gr.decision == "rejected" {
                unit_chaos = gr.safe_unit_chaos.max(0.0);
            } else if gr.decision == "confirmed"
                && gr.safe_unit_chaos > unit_chaos
                && prices.inspect_item_clamp(item, unit_chaos).is_some()
            {
                unit_chaos = gr.safe_unit_chaos;
            }
        }
        map.entry(key)
            .and_modify(|e| {
                e.quantity = e.quantity.saturating_add(item.stack_size);
                if e.icon.is_empty() && !item.icon.is_empty() {
                    e.icon = item.icon.clone();
                }
                if unit_chaos > 0.0 || e.unit_chaos > unit_chaos {
                    e.unit_chaos = unit_chaos;
                    e.category = category.clone();
                }
            })
            .or_insert_with(|| BaselineStack {
                name: label,
                category,
                quantity: item.stack_size,
                unit_chaos,
                icon: item.icon.clone(),
            });
    }
    map
}

/// Aggregates canonical full-economy stacks (excluding temporary Backpack items to prevent
/// stash-to-bag transfer double-counting) into a compact `(name|category) -> BaselineStack` map.
#[cfg(test)]
pub fn build_economy_baseline(items: &[PricedItemRow]) -> HashMap<String, BaselineStack> {
    let mut map: HashMap<String, BaselineStack> = HashMap::new();
    for row in items {
        if row.source_tab == "Backpack" {
            continue;
        }
        let key = format!("{}|{}", row.name.to_ascii_lowercase(), row.category);
        map.entry(key)
            .and_modify(|e| {
                e.quantity = e.quantity.saturating_add(row.quantity);
                if e.icon.is_empty() && !row.icon.is_empty() {
                    e.icon = row.icon.clone();
                }
                if row.unit_chaos > 0.0 {
                    e.unit_chaos = row.unit_chaos;
                }
            })
            .or_insert_with(|| BaselineStack {
                name: row.name.clone(),
                category: row.category.clone(),
                quantity: row.quantity,
                unit_chaos: row.unit_chaos,
                icon: row.icon.clone(),
            });
    }
    map
}

/// Computes exact signed per-item economy deltas (`curr - prev`) across the full stash:
/// - Positive quantities: gained/farmed/bought items since the previous snapshot.
/// - Negative quantities: spent/consumed/sold items since the previous snapshot.
///
/// Capped to top 120 largest changes by absolute Chaos value so SQLite stays compact.
pub fn diff_economy_snapshots(
    prev: &HashMap<String, BaselineStack>,
    curr: &HashMap<String, BaselineStack>,
    min_item_chaos: f64,
) -> Vec<SnapshotItemDelta> {
    let mut all_keys: HashSet<&str> = HashSet::new();
    for k in prev.keys() {
        all_keys.insert(k.as_str());
    }
    for k in curr.keys() {
        all_keys.insert(k.as_str());
    }

    let threshold = min_item_chaos.max(0.1);
    let mut deltas = Vec::new();
    for key in all_keys {
        let p = prev.get(key);
        let c = curr.get(key);
        let pq = p.map(|x| x.quantity).unwrap_or(0) as i64;
        let cq = c.map(|x| x.quantity).unwrap_or(0) as i64;
        let dq = cq - pq;
        if dq == 0 {
            continue;
        }
        let (name, category, unit_chaos, icon) = match (c, p) {
            (Some(cs), Some(ps)) => (
                cs.name.clone(),
                cs.category.clone(),
                if cs.unit_chaos > 0.0 {
                    cs.unit_chaos
                } else {
                    ps.unit_chaos
                },
                if !cs.icon.is_empty() {
                    cs.icon.clone()
                } else {
                    ps.icon.clone()
                },
            ),
            (Some(cs), None) => (
                cs.name.clone(),
                cs.category.clone(),
                cs.unit_chaos,
                cs.icon.clone(),
            ),
            (None, Some(ps)) => (
                ps.name.clone(),
                ps.category.clone(),
                ps.unit_chaos,
                ps.icon.clone(),
            ),
            (None, None) => continue,
        };
        let total_chaos = unit_chaos * (dq as f64);
        if total_chaos.abs() < threshold {
            continue;
        }
        deltas.push(SnapshotItemDelta {
            name,
            category,
            quantity: dq.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            unit_chaos,
            total_chaos,
            icon,
        });
    }

    deltas.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
    });
    deltas.truncate(120);
    deltas
}

/// Computes exact per-item market price shifts on held stacks (`q0 * (p1 - p0)`) so
/// `Item Flow + Price Changes` reconciles cleanly against total snapshot net worth delta.
pub fn diff_economy_price_changes(
    prev: &HashMap<String, BaselineStack>,
    curr: &HashMap<String, BaselineStack>,
    min_item_chaos: f64,
) -> Vec<SnapshotPriceDelta> {
    let threshold = min_item_chaos.max(0.5);
    let mut shifts = Vec::new();
    for (key, p) in prev {
        if p.quantity == 0 {
            continue;
        }
        let Some(c) = curr.get(key) else {
            continue;
        };
        let unit_diff = c.unit_chaos - p.unit_chaos;
        if !unit_diff.is_finite() || unit_diff.abs() < 0.01 {
            continue;
        }
        let total_chaos = unit_diff * (p.quantity as f64);
        if !total_chaos.is_finite() || total_chaos.abs() < threshold {
            continue;
        }
        shifts.push(SnapshotPriceDelta {
            name: c.name.clone(),
            category: if !c.category.is_empty() {
                c.category.clone()
            } else {
                p.category.clone()
            },
            quantity: p.quantity,
            prev_unit_chaos: p.unit_chaos,
            curr_unit_chaos: c.unit_chaos,
            total_chaos,
            icon: if !c.icon.is_empty() {
                c.icon.clone()
            } else {
                p.icon.clone()
            },
        });
    }
    shifts.sort_by(|a, b| match (a.total_chaos >= 0.0, b.total_chaos >= 0.0) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => b.total_chaos.total_cmp(&a.total_chaos),
        (false, false) => a.total_chaos.total_cmp(&b.total_chaos),
    });
    shifts.truncate(120);
    shifts
}

pub(super) fn compute_item_variant_label(item: &NormalizedItem, matched: &PricedMatch) -> String {
    if item.frame_type == 4 {
        let lvl = item.gem_level.unwrap_or(1);
        let qual = item.gem_quality.unwrap_or(0);
        let corr = if item.corrupted { "c" } else { "" };
        if let Some(ref imbued) = matched.variant_hint {
            if !imbued.is_empty() {
                return format!("{lvl}/{qual}{corr} ({imbued})");
            }
        }
        return format!("{lvl}/{qual}{corr}");
    }
    if item.frame_type == 15 || matched.category == "Viscera" {
        if !item.tooltip.implicit_mods.is_empty() {
            return item.tooltip.implicit_mods.join(" / ");
        }
        if let Some(ref hint) = matched.variant_hint {
            return hint.clone();
        }
        return String::new();
    }
    if matches!(item.frame_type, 3 | 9) {
        if let Some(flasks) = item.flask_count_hint {
            return format!("{flasks} Flasks");
        }
        if item.links >= 5 {
            return format!("{}L", item.links);
        }
    }
    String::new()
}

const SPIKE_MIN_STACK_DIVINES: f64 = 2.0;
const SPIKE_HISTORIC_MULTIPLIER: f64 = 8.0;
const SPIKE_SPARSE_GRAPH_MAX_DAYS: usize = 2;
const SPIKE_MATURE_LEAGUE_MIN_DAYS: usize = 4;

/// Evaluates all currently held stash items against historic safe unit baselines and 7-day
/// `poe.ninja` graph liquidity, quarantining sudden spikes (`>= 2 Divines` stack jump AND
/// (`>= 8x` historic unit price OR `<= 2` active 7d graph days in a mature league)) until confirmed.
pub(super) fn sync_price_spike_guards_for_stash<T: std::borrow::Borrow<NormalizedItem>>(
    g: &mut TrackerState,
    stash_items: &[T],
    prev_baseline: Option<&HashMap<String, BaselineStack>>,
) -> Vec<PriceSpikeGuardRow> {
    if g.prices.total_entries == 0 {
        return Vec::new();
    }
    let div_rate = g.divine_chaos().max(1.0);
    let min_jump_chaos = SPIKE_MIN_STACK_DIVINES * div_rate;
    let league_horizon = g.prices.league_graph_horizon();

    struct StashAgg {
        display_name: String,
        variant_label: String,
        icon: String,
        qty: u32,
        matched: PricedMatch,
        clamp_hit: Option<(f64, &'static str, String)>,
    }

    let mut by_key: HashMap<String, StashAgg> = HashMap::new();
    for raw_item in stash_items {
        let item = raw_item.borrow();
        if item.source_tab == "Backpack"
            || item.stack_size == 0
            || crate::poe_api::is_ignored_scroll_item(item)
        {
            continue;
        }
        let nm_lc = item.display_name.trim().to_ascii_lowercase();
        if nm_lc == "chaos orb" || nm_lc == "divine orb" {
            continue;
        }
        let Some(m) = g.prices.price_item(item) else {
            continue;
        }
        ;
        if !m.unit_chaos.is_finite() || m.unit_chaos <= 0.0 {
            continue;
        }
        let clamp_hit = g.prices.inspect_item_clamp(item, m.unit_chaos);
        let (key, _) = raw_baseline_identity_and_label(item);
        let variant_label = compute_item_variant_label(item, &m);
        by_key
            .entry(key)
            .and_modify(|e| {
                e.qty = e.qty.saturating_add(item.stack_size);
                if e.icon.is_empty() && !item.icon.is_empty() {
                    e.icon = item.icon.clone();
                }
                if e.clamp_hit.is_none() && clamp_hit.is_some() {
                    e.clamp_hit = clamp_hit.clone();
                }
            })
            .or_insert_with(|| StashAgg {
                display_name: item.display_name.clone(),
                variant_label,
                icon: item.icon.clone(),
                qty: item.stack_size,
                matched: m,
                clamp_hit,
            });
    }

    let now = Utc::now();
    let mut dirty_rows: Vec<PriceSpikeGuardRow> = Vec::new();
    let mut pending_list: Vec<PendingPriceSpike> = Vec::new();
    let mut badge_map: HashMap<String, ItemSpikeBadge> = HashMap::new();

    for (item_key, agg) in by_key {
        let clamped_spike = agg.clamp_hit.as_ref().and_then(|(raw_c, _kind, note)| {
            let avoided = (*raw_c - agg.matched.unit_chaos).max(0.0) * (agg.qty as f64);
            (avoided >= div_rate.max(20.0)).then_some((*raw_c, agg.matched.unit_chaos, note.clone()))
        });
        let live_c = clamped_spike
            .as_ref()
            .map(|(raw_c, _, _)| *raw_c)
            .unwrap_or(agg.matched.unit_chaos);
        let active_days = if !agg.matched.graph_slots.is_empty() {
            agg.matched
                .graph_slots
                .iter()
                .filter(|s| s.is_some())
                .count()
        } else {
            agg.matched.sparkline.len()
        };
        let is_sparse_graph = league_horizon >= SPIKE_MATURE_LEAGUE_MIN_DAYS
            && active_days <= SPIKE_SPARSE_GRAPH_MAX_DAYS;

        let existing = g.price_spike_guards.get(&item_key);
        let historic_safe_c = if let Some((_, safe_cap_c, _)) = clamped_spike {
            safe_cap_c.max(0.0)
        } else if let Some(gr) = existing {
            gr.safe_unit_chaos.max(0.0)
        } else if let Some(pb) = prev_baseline.and_then(|b| b.get(&item_key)) {
            if is_sparse_graph && pb.unit_chaos * (agg.qty as f64) >= min_jump_chaos {
                0.0
            } else {
                pb.unit_chaos.max(0.0)
            }
        } else if is_sparse_graph {
            0.0
        } else if let Some(pct) = agg
            .matched
            .change_7d_pct
            .filter(|&p| p >= (SPIKE_HISTORIC_MULTIPLIER - 1.0) * 100.0)
        {
            (live_c / (1.0 + pct / 100.0)).max(0.01)
        } else {
            live_c
        };

        let stack_jump = (live_c - historic_safe_c).max(0.0) * (agg.qty as f64);
        let is_8x_jump = if historic_safe_c > 0.0 {
            live_c >= historic_safe_c * SPIKE_HISTORIC_MULTIPLIER
        } else {
            live_c > 0.0
        };
        let triggers_spike = clamped_spike.is_some()
            || (stack_jump >= min_jump_chaos && (is_8x_jump || is_sparse_graph));

        let prev_decision = existing.map(|r| r.decision.as_str()).unwrap_or("none");
        let prev_decided_c = existing.map(|r| r.decided_chaos).unwrap_or(0.0);

        let (new_safe_c, new_decision, new_decided_c) = if !triggers_spike {
            (live_c, "none", 0.0)
        } else if prev_decision == "confirmed"
            && prev_decided_c > 0.0
            && live_c < prev_decided_c * SPIKE_HISTORIC_MULTIPLIER
        {
            (live_c, "confirmed", prev_decided_c.max(live_c))
        } else if prev_decision == "rejected" {
            badge_map.insert(
                spike_badge_lookup_key(
                    &agg.display_name,
                    &agg.matched.category,
                    &agg.variant_label,
                ),
                ItemSpikeBadge {
                    item_key: item_key.clone(),
                    is_pending: false,
                    historic_unit_chaos: historic_safe_c,
                    spiked_unit_chaos: live_c,
                    stack_jump_chaos: stack_jump,
                },
            );
            (historic_safe_c, "rejected", live_c)
        } else {
            let reason_summary = if let Some((_, _, ref cap_note)) = clamped_spike {
                cap_note.clone()
            } else if is_sparse_graph && historic_safe_c <= 0.0 {
                format!("Low liquidity ({active_days}/7 days traded on poe.ninja)")
            } else if is_sparse_graph && is_8x_jump {
                format!(
                    "{:.0}× jump + low liquidity ({active_days}/7 days traded)",
                    live_c / historic_safe_c.max(0.01)
                )
            } else if is_8x_jump {
                format!(
                    "{:.1}× jump over historic price",
                    live_c / historic_safe_c.max(0.01)
                )
            } else {
                format!("Low liquidity ({active_days}/7 days traded on poe.ninja)")
            };
            let slots = if !agg.matched.graph_slots.is_empty() {
                agg.matched.graph_slots.clone()
            } else {
                agg.matched.sparkline.iter().copied().map(Some).collect()
            };
            pending_list.push(PendingPriceSpike {
                item_key: item_key.clone(),
                name: agg.display_name.clone(),
                variant_label: agg.variant_label.clone(),
                category: agg.matched.category.clone(),
                icon: agg.icon.clone(),
                quantity: agg.qty,
                historic_unit_chaos: historic_safe_c,
                spiked_unit_chaos: live_c,
                stack_jump_chaos: stack_jump,
                graph_slots: slots,
                change_7d_pct: agg.matched.change_7d_pct,
                active_trade_days: active_days,
                reason_summary,
            });
            badge_map.insert(
                spike_badge_lookup_key(
                    &agg.display_name,
                    &agg.matched.category,
                    &agg.variant_label,
                ),
                ItemSpikeBadge {
                    item_key: item_key.clone(),
                    is_pending: true,
                    historic_unit_chaos: historic_safe_c,
                    spiked_unit_chaos: live_c,
                    stack_jump_chaos: stack_jump,
                },
            );
            (historic_safe_c, "pending", live_c)
        };

        let changed = match existing {
            Some(gr) => {
                (gr.safe_unit_chaos - new_safe_c).abs() > 1e-4
                    || gr.decision != new_decision
                    || (gr.decided_chaos - new_decided_c).abs() > 1e-4
            }
            None => true,
        };
        if changed {
            dirty_rows.push(PriceSpikeGuardRow {
                item_key,
                item_name: agg.display_name,
                category: agg.matched.category,
                safe_unit_chaos: new_safe_c,
                decision: new_decision.to_string(),
                decided_chaos: new_decided_c,
                updated_at: now,
            });
        }
    }

    if !dirty_rows.is_empty() {
        let guards_map = Arc::make_mut(&mut g.price_spike_guards);
        for row in &dirty_rows {
            guards_map.insert(row.item_key.clone(), row.clone());
        }
    }

    pending_list.sort_by(|a, b| {
        b.stack_jump_chaos
            .total_cmp(&a.stack_jump_chaos)
            .then_with(|| a.name.cmp(&b.name))
    });
    g.pending_price_spikes = Arc::new(pending_list);
    g.active_spike_badges = Arc::new(badge_map);
    dirty_rows
}

pub(super) fn recompute_valuation<T: std::borrow::Borrow<NormalizedItem>>(
    g: &mut TrackerState,
    stash_items: &[T],
) {
    let min_c = g.config.min_item_chaos.max(0.0);

    let mut grouped: HashMap<(String, String, String, String, String), PricedItemRow> =
        HashMap::new();
    let mut stash_chaos = 0.0f64;
    let mut cat_totals: HashMap<String, f64> = HashMap::new();

    for raw_item in stash_items {
        let item = raw_item.borrow();
        if crate::poe_api::is_ignored_scroll_item(item) {
            continue;
        }
        let Some(m) = g.prices.price_item(item) else {
            continue;
        };
        let (item_key, _) = raw_baseline_identity_and_label(item);
        let (effective_unit_chaos, is_guarded_spike) = match g.price_spike_guards.get(&item_key) {
            Some(gr) if gr.decision == "pending" || gr.decision == "rejected" => {
                (gr.safe_unit_chaos.max(0.0), true)
            }
            Some(gr)
                if gr.decision == "confirmed"
                    && gr.safe_unit_chaos > m.unit_chaos
                    && g.prices.inspect_item_clamp(item, m.unit_chaos).is_some() =>
            {
                (gr.safe_unit_chaos, false)
            }
            _ => (m.unit_chaos, false),
        };
        let row_chaos = effective_unit_chaos * (item.stack_size as f64);
        // Keep quarantined / clamped rows visible in the Stash table even when their historic floor
        // is `0.0c` (< `min_item_chaos`) so their `SPIKE ?` / `CLAMPED` badge remains accessible!
        if row_chaos < min_c && !is_guarded_spike {
            continue;
        }
        stash_chaos += row_chaos;
        if row_chaos > 0.0 {
            *cat_totals.entry(m.category.clone()).or_insert(0.0) += row_chaos;
        }

        let variant_label = compute_item_variant_label(item, &m);
        let key = (
            item.display_name.clone(),
            item.source_tab.clone(),
            item.tab_id.clone(),
            m.category.clone(),
            variant_label.clone(),
        );
        let entry = grouped.entry(key).or_insert_with(|| PricedItemRow {
            name: item.display_name.clone(),
            base_type: item.base_type.clone(),
            category: m.category.clone(),
            source_tab: item.source_tab.clone(),
            tab_id: item.tab_id.clone(),
            quantity: 0,
            unit_chaos: effective_unit_chaos,
            total_chaos: 0.0,
            change_7d_pct: m.change_7d_pct,
            sparkline: m.sparkline,
            frame_type: item.frame_type,
            links: item.links,
            ilvl: item.ilvl,
            corrupted: item.corrupted,
            identified: item.identified,
            gem_level: item.gem_level,
            gem_quality: item.gem_quality,
            map_tier: item.map_tier,
            map_hint: item.map_hint.clone(),
            variant_label,
            icon: item.icon.clone(),
            tooltip: item.tooltip.clone(),
        });
        if entry.icon.is_empty() && !item.icon.is_empty() {
            entry.icon = item.icon.clone();
        }
        if entry.tooltip.is_empty() && !item.tooltip.is_empty() {
            entry.tooltip = item.tooltip.clone();
        }
        entry.quantity = entry.quantity.saturating_add(item.stack_size);
        entry.total_chaos += row_chaos;
    }

    let mut rows: Vec<PricedItemRow> = grouped.into_values().collect();
    rows.sort_by(|a, b| b.total_chaos.total_cmp(&a.total_chaos));

    let mut cats: Vec<(String, f64)> = cat_totals.into_iter().collect();
    cats.sort_by(|a, b| b.1.total_cmp(&a.1));

    g.stash_chaos = stash_chaos;
    g.backpack_chaos = 0.0;
    g.total_chaos = stash_chaos;
    g.character_item_count = 0;
    g.items = Arc::new(rows);
    g.items_gen = g.items_gen.wrapping_add(1);
    g.category_totals = Arc::new(cats);
}

