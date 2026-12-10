//! GGG Trade API stat dictionary (`TradeStatsIndex`) and `poe.ninja` Unique roll range index (`UniqueRollIndex`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::config::unique_rolls_cache_path;
use crate::poe_api::strip_poe_markup;
use crate::pricing::normalize_poe_mod_template;

use super::is_voices_empty_passives_mod;
use super::models::CheckableQueryMod;
use super::UNIQUE_ROLLS_CACHE_TTL_HOURS;

/// Official Unique roll range for one modifier template, cached from `poe.ninja`'s Unique overviews.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniqueModRange {
    pub template: String,
    pub min: f64,
    pub max: f64,
    pub is_constant: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct CachedUniqueRollsFile {
    pub(super) fetched_at: DateTime<Utc>,
    pub(super) by_name: HashMap<String, Vec<UniqueModRange>>,
}

/// Fast lookup index of Unique item `(min, max)` roll bounds (fallback when GGG character-window
/// JSON omits `mods[].magnitudes`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UniqueRollIndex {
    pub by_name: HashMap<String, Vec<UniqueModRange>>,
}

impl UniqueRollIndex {
    pub fn load_cached_sync() -> Self {
        let path = unique_rolls_cache_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(parsed) = serde_json::from_str::<CachedUniqueRollsFile>(&raw) else {
            return Self::default();
        };
        Self {
            by_name: parsed.by_name,
        }
    }

    pub fn is_cache_fresh() -> bool {
        let path = unique_rolls_cache_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return false;
        };
        let Ok(parsed) = serde_json::from_str::<CachedUniqueRollsFile>(&raw) else {
            return false;
        };
        let age_h = Utc::now()
            .signed_duration_since(parsed.fetched_at)
            .num_hours();
        age_h <= UNIQUE_ROLLS_CACHE_TTL_HOURS && !parsed.by_name.is_empty()
    }

    pub fn lookup(&self, unique_name: &str, template: &str) -> Option<&UniqueModRange> {
        let list = self.by_name.get(&unique_name.trim().to_ascii_lowercase())?;
        let alt = template
            .strip_prefix('+')
            .map(str::to_string)
            .unwrap_or_else(|| format!("+{template}"));
        // Prefer a variable range entry if `poe.ninja` contains both legacy/variant entries
        let mut best_const: Option<&UniqueModRange> = None;
        for entry in list {
            if entry.template == template || entry.template == alt {
                if !entry.is_constant {
                    return Some(entry);
                }
                best_const = Some(entry);
            }
        }
        best_const
    }
}

/// Parses a `poe.ninja` unique modifier range string like `"(40-140)% increased Cold Damage"` or
/// `"+(1-4) to Level of all Cold Spell Skill Gems"` into a `UniqueModRange`.
pub fn parse_unique_mod_range(raw: &str) -> Option<UniqueModRange> {
    let clean = strip_poe_markup(raw);
    if clean.is_empty() {
        return None;
    }
    let lower = clean.to_ascii_lowercase();
    let template = normalize_trade_template(&clean);
    if template.is_empty() {
        return None;
    }

    // Extract first `(min-max)` range inside parentheses (supporting signed floats like `(-10--5)` or `(40-140)`)
    let mut ranges: Vec<(f64, f64)> = Vec::new();
    let mut rest = clean.as_str();
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let inner = after[..close].trim();
        if let Some((a, b)) = parse_parenthesized_range(inner) {
            ranges.push((a.min(b), a.max(b)));
        }
        rest = &after[close + 1..];
    }

    if !ranges.is_empty() {
        let (min, max) = if ranges.len() == 1 {
            ranges[0]
        } else {
            // `Adds (X-Y) to (Z-W) Damage`: average bounds
            let lo = ranges.iter().map(|r| r.0).sum::<f64>() / ranges.len() as f64;
            let hi = ranges.iter().map(|r| r.1).sum::<f64>() / ranges.len() as f64;
            (lo, hi)
        };
        return Some(UniqueModRange {
            template,
            min,
            max,
            is_constant: (max - min).abs() < 1e-6,
        });
    }

    // Never mark variable-variant mods (Forbidden Flame/Flesh, Watcher's Eye, Voices, Mageblood) as constant
    if lower.starts_with("allocates ")
        || lower.contains("while affected by ")
        || lower.contains("passives in radius of ")
        || lower.starts_with("1 added passive skill is ")
        || is_voices_empty_passives_mod(&lower)
        || lower.contains("magic utility flasks constantly apply")
    {
        return None;
    }

    Some(UniqueModRange {
        template,
        min: 0.0,
        max: 0.0,
        is_constant: true,
    })
}

fn parse_parenthesized_range(inner: &str) -> Option<(f64, f64)> {
    // Find separator `-` / `–` / `—` AFTER the first number (ignoring leading minus sign)
    let bytes = inner.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    if bytes[i] == b'-' || bytes[i] == b'+' {
        i += 1;
    }
    let num1_start = 0;
    let mut saw1 = false;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
        saw1 = true;
        i += 1;
    }
    if !saw1 {
        return None;
    }
    let a = inner[num1_start..i].parse::<f64>().ok()?;
    let tail = inner[i..].trim_start();
    let after_dash = tail
        .strip_prefix('-')
        .or_else(|| tail.strip_prefix('\u{2013}'))
        .or_else(|| tail.strip_prefix('\u{2014}'))?
        .trim();
    let b = after_dash.parse::<f64>().ok()?;
    Some((a, b))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct CachedStatsFile {
    pub(super) fetched_at: DateTime<Utc>,
    pub(super) groups: Vec<TradeStatGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct TradeStatGroup {
    pub(super) id: String,
    #[serde(default)]
    pub(super) entries: Vec<TradeStatEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct TradeStatEntry {
    pub(super) id: String,
    pub(super) text: String,
    #[serde(default, rename = "type")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) option: Option<TradeStatOptionList>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct TradeStatOptionList {
    #[serde(default)]
    options: Vec<TradeStatOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct TradeStatOption {
    id: serde_json::Value,
    text: String,
}

#[derive(Debug, Clone)]
struct IndexedStat {
    id: String,
    group: String,
    is_local: bool,
    options: Vec<(String, serde_json::Value)>,
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedTradeStatId {
    pub(super) stat_id: String,
    pub(super) option_id: Option<serde_json::Value>,
    /// True when matched via Awakened-style `reduced <-> increased` / `less <-> more` negation,
    /// requiring sign inversion + min/max swap in the Trade JSON filter.
    pub(super) negated: bool,
}

/// Fast in-memory lookup index built from GGG's `/api/trade/data/stats` table.
/// Stores each `IndexedStat` (including option lists) exactly once in `stats` and maps all 4
/// lookup tables (`by_exact`, `by_template`, `by_exact_first`, `by_template_first`) to compact
/// `u32` handles, eliminating 2-4x RAM duplication (~40-80 MB saved).
#[derive(Debug, Clone, Default)]
pub struct TradeStatsIndex {
    stats: Vec<IndexedStat>,
    by_exact: HashMap<String, Vec<u32>>,
    by_template: HashMap<String, Vec<u32>>,
    /// First-line fallbacks for multi-line GGG Trade stats (e.g. `Impossible Escape`,
    /// `Bound By Destiny`, `The Dark Monarch`, multi-line Flask immunity lines) when item
    /// tooltip lines were split on `\n`.
    by_exact_first: HashMap<String, Vec<u32>>,
    by_template_first: HashMap<String, Vec<u32>>,
}

impl TradeStatsIndex {
    pub(super) fn from_groups(groups: Vec<TradeStatGroup>) -> Self {
        let mut stats: Vec<IndexedStat> = Vec::new();
        let mut by_exact: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_template: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_exact_first: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_template_first: HashMap<String, Vec<u32>> = HashMap::new();
        for group in groups {
            if !matches!(
                group.id.as_str(),
                "explicit" | "implicit" | "enchant" | "fractured" | "crafted" | "pseudo"
            ) {
                continue;
            }
            for entry in group.entries {
                let raw_t = entry.text.trim();
                if raw_t.is_empty() {
                    continue;
                }
                let is_local = raw_t.to_ascii_lowercase().contains("(local)");
                let clean_t = raw_t
                    .replace(" (Local)", "")
                    .replace(" (local)", "")
                    .replace(" (Hidden)", "");
                let exact_l = clean_t
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_ascii_lowercase();
                let norm = normalize_trade_template(&clean_t);
                let options = entry
                    .option
                    .map(|ol| {
                        ol.options
                            .into_iter()
                            .map(|o| (o.text.trim().to_ascii_lowercase(), o.id))
                            .collect()
                    })
                    .unwrap_or_default();
                let idx = stats.len() as u32;
                stats.push(IndexedStat {
                    id: entry.id,
                    group: group.id.clone(),
                    is_local,
                    options,
                });
                if let Some(first_raw) = clean_t.split('\n').next() {
                    if clean_t.contains('\n') {
                        let first_exact = first_raw
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .to_ascii_lowercase();
                        let first_norm = normalize_trade_template(first_raw);
                        if !first_exact.is_empty() {
                            by_exact_first.entry(first_exact).or_default().push(idx);
                        }
                        if !first_norm.is_empty() {
                            by_template_first.entry(first_norm).or_default().push(idx);
                        }
                    }
                }
                by_exact.entry(exact_l).or_default().push(idx);
                by_template.entry(norm).or_default().push(idx);
            }
        }
        Self {
            stats,
            by_exact,
            by_template,
            by_exact_first,
            by_template_first,
        }
    }

    /// Resolves a checkable mod into `(stat_id, optional option_id, negated)`.
    pub(super) fn resolve(&self, m: &CheckableQueryMod, prefer_local: bool) -> Option<ResolvedTradeStatId> {
        let want_group = m.kind.domain_str()?;

        if let Some(ref direct_hash) = m.trade_hash {
            if !direct_hash.is_empty() {
                let negated = self.is_direct_hash_negated(direct_hash, &m.raw_text);
                return Some(ResolvedTradeStatId {
                    stat_id: direct_hash.clone(),
                    option_id: None,
                    negated,
                });
            }
        }

        let pick_best = |candidates: &[u32],
                         want_group: &str,
                         prefer_local: bool|
         -> Option<&IndexedStat> {
            let pick = |prefer_group: &str| -> Option<&IndexedStat> {
                candidates
                    .iter()
                    .filter_map(|&idx| self.stats.get(idx as usize))
                    .filter(|c| c.group == prefer_group)
                    .min_by_key(|c| usize::from(c.is_local != prefer_local))
            };
            pick(want_group)
                .or_else(|| {
                    if want_group == "crafted" {
                        pick("explicit")
                    } else {
                        None
                    }
                })
                .or_else(|| pick("explicit"))
                .or_else(|| pick("implicit"))
                .or_else(|| pick("enchant"))
                .or_else(|| candidates.first().and_then(|&idx| self.stats.get(idx as usize)))
        };

        // 1. Exact literal match first (NEVER require `stat.options` for exact literal entries!)
        let lookup_exact = |key: &str| -> Option<&[u32]> {
            self.by_exact
                .get(key)
                .or_else(|| self.by_exact_first.get(key))
                .map(Vec::as_slice)
        };
        if let Some(cands) = lookup_exact(&m.exact_lower).or_else(|| {
            m.exact_lower
                .strip_prefix("passives in radius ")
                .and_then(|rest| lookup_exact(&format!("passive skills in radius {rest}")))
        }) {
            if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                return Some(ResolvedTradeStatId {
                    stat_id: stat.id.clone(),
                    option_id: None,
                    negated: false,
                });
            }
        }

        fn lookup_template_in<'a>(
            map: &'a HashMap<String, Vec<u32>>,
            tmpl: &str,
        ) -> Option<&'a [u32]> {
            map.get(tmpl)
                .or_else(|| {
                    if let Some(stripped) = tmpl.strip_prefix('+') {
                        map.get(stripped)
                    } else {
                        map.get(&format!("+{tmpl}"))
                    }
                })
                .map(Vec::as_slice)
        }
        let lookup_template = |tmpl: &str| -> Option<&[u32]> {
            lookup_template_in(&self.by_template, tmpl)
                .or_else(|| lookup_template_in(&self.by_template_first, tmpl))
                .or_else(|| {
                    tmpl.strip_prefix("passives in radius ").and_then(|rest| {
                        let aliased = format!("passive skills in radius {rest}");
                        lookup_template_in(&self.by_template, &aliased)
                            .or_else(|| lookup_template_in(&self.by_template_first, &aliased))
                    })
                })
        };

        // 2. `#`-normalized template lookup (with optional option-table resolution for Amulet Anoints)
        if let Some(cands) = lookup_template(&m.template) {
            if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                if let Some(ref opt_txt) = m.option_text {
                    let opt_l = opt_txt.trim().to_ascii_lowercase();
                    if let Some((_, opt_id)) = stat.options.iter().find(|(t, _)| *t == opt_l) {
                        return Some(ResolvedTradeStatId {
                            stat_id: stat.id.clone(),
                            option_id: Some(opt_id.clone()),
                            negated: false,
                        });
                    }
                } else {
                    return Some(ResolvedTradeStatId {
                        stat_id: stat.id.clone(),
                        option_id: None,
                        negated: false,
                    });
                }
            }
        }

        // 3. Awakened-style negated template fallback (`reduced <-> increased`, `less <-> more`)
        if m.option_text.is_none() {
            for flipped in flip_polarity_templates(&m.template) {
                if let Some(cands) = lookup_template(&flipped) {
                    if let Some(stat) = pick_best(cands, want_group, prefer_local) {
                        return Some(ResolvedTradeStatId {
                            stat_id: stat.id.clone(),
                            option_id: None,
                            negated: true,
                        });
                    }
                }
            }
        }

        None
    }

    fn is_direct_hash_negated(&self, hash: &str, raw_text: &str) -> bool {
        let raw_l = raw_text.to_ascii_lowercase();
        if !(raw_l.contains(" reduced ") || raw_l.contains(" less ")) {
            return false;
        }
        let tmpl = normalize_trade_template(raw_text);
        let has_hash = |key: &str| {
            self.by_template.get(key).is_some_and(|v| {
                v.iter()
                    .filter_map(|&idx| self.stats.get(idx as usize))
                    .any(|s| s.id == hash)
            })
        };
        if has_hash(&tmpl) {
            return false;
        }
        for flipped in flip_polarity_templates(&tmpl) {
            if has_hash(&flipped) {
                return true;
            }
        }
        false
    }
}

fn flip_polarity_templates(tmpl: &str) -> Vec<String> {
    let mut out = Vec::new();
    let pairs = [
        (" reduced ", " increased "),
        (" increased ", " reduced "),
        (" less ", " more "),
        (" more ", " less "),
    ];
    for (from, to) in pairs {
        if tmpl.contains(from) {
            out.push(tmpl.replacen(from, to, 1));
        }
    }
    out
}

/// Normalizes a mod string or GGG Trade template into a canonical `#`-placeholder lookup key.
pub fn normalize_trade_template(raw: &str) -> String {
    let clean = strip_poe_markup(raw);
    let tpl = normalize_poe_mod_template(&clean);
    if tpl == "adds # small passive skill which grants nothing" {
        "adds # small passive skills which grant nothing".to_string()
    } else {
        tpl
    }
}

