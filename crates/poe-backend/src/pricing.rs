use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::config::price_cache_path;
use crate::poe_api::NormalizedItem;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceEntry {
    pub name: String,
    pub category: String,
    pub variant: String,
    pub chaos: f64,
    /// Last 7-day percentage change from `poe.ninja`'s `graph` sparkline if available.
    pub change_7d_pct: Option<f64>,
    /// 7-day relative trend points from `poe.ninja` (`graph` array) for sparkline rendering.
    #[serde(default)]
    pub sparkline: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceTable {
    #[serde(default)]
    pub schema_v: u8,
    pub league: String,
    pub fetched_at: DateTime<Utc>,
    pub divine_chaos: f64,
    /// Indexed by lowercased item name -> all matching rows (variants / categories).
    pub by_name: HashMap<String, Vec<PriceEntry>>,
    /// Official icon URLs for currencies (lowercased name -> `https://web.poecdn.com/...`).
    #[serde(default)]
    pub currency_icons: HashMap<String, String>,
    /// Exact 7-day `Option<f32>` graph slots (`None` = zero-volume day on `poe.ninja`,
    /// `Some(pct)` = relative % point) keyed by `"{category}\x1f{lower_name}\x1f{variant}"`.
    #[serde(default)]
    pub graph_slots: HashMap<String, Vec<Option<f32>>>,
    /// Audit map of items automatically clamped by 3:1 Essence / Blight Oil vendor ladders:
    /// `lowercased_name -> (raw_api_chaos, reason)`.
    #[serde(default)]
    pub vendor_clamps: HashMap<String, (f64, String)>,
    /// HTTP `ETag` returned by `poewealth.cc/api/economy/v1/poe1/prices/{slug}` for 0-byte `304` revalidation.
    #[serde(default)]
    pub etag: Option<String>,
    pub total_entries: usize,
    /// Precomputed sorted currency names so UI dropdowns never re-scan 60k entries per frame.
    #[serde(skip)]
    pub cached_currency_names: Vec<String>,
    /// Precomputed `league_graph_horizon()` (`Some(h)` once finalized/loaded) so ceiling & pricing
    /// checks run in O(1) instead of rescanning ~60k rows per item.
    #[serde(skip)]
    pub cached_graph_horizon: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct PricedMatch {
    pub unit_chaos: f64,
    pub category: String,
    pub change_7d_pct: Option<f64>,
    pub sparkline: Vec<f32>,
    /// Exact 7-day `poe.ninja` slot array (`None` = untraded day, `Some(pct)` = % trajectory).
    pub graph_slots: Vec<Option<f32>>,
    /// Matched `poe.ninja` variant template when unambiguous (used for Viscera mod display).
    pub variant_hint: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DenseOverviewsRoot {
    #[serde(default)]
    currency_overviews: Vec<DenseCategoryBlock>,
    #[serde(default)]
    item_overviews: Vec<DenseCategoryBlock>,
}

#[derive(Debug, Deserialize)]
struct DenseCategoryBlock {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    lines: Vec<DenseLine>,
}

#[derive(Debug, Deserialize)]
struct DenseLine {
    #[serde(default)]
    name: String,
    #[serde(default)]
    variant: Option<String>,
    #[serde(default)]
    chaos: Option<f64>,
    #[serde(default)]
    graph: Vec<Option<f64>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexStateRoot {
    #[serde(default)]
    economy_leagues: Vec<IndexLeague>,
    #[serde(default)]
    old_economy_leagues: Vec<IndexLeague>,
}

#[derive(Debug, Deserialize)]
struct IndexLeague {
    name: String,
}

#[derive(Debug, Deserialize)]
struct GggLeagueEntry {
    #[serde(default)]
    id: String,
}

/// Combined official GGG + `poe.ninja` league metadata used to populate every league
/// available to the player (Trade, HC, SSF, Ruthless, Private, Standard, Outdated)
/// sorted strictly by gameplay relevance rather than alphabetically.
#[derive(Debug, Clone, Default)]
pub struct LeagueCatalog {
    /// Current active softcore trade challenge league name (e.g. `"Covens"`).
    pub current_challenge: Option<String>,
    /// All active official leagues returned by GGG `/leagues?type=main&compact=1`.
    pub official_active: Vec<String>,
    /// Economy leagues directly priced by `poe.ninja` (`economyLeagues`).
    pub ninja_economy: Vec<String>,
    /// Ended/historical challenge leagues reported by `poe.ninja` (`oldEconomyLeagues`).
    pub ninja_old_economy: Vec<String>,
}

const CURRENT_PRICE_CACHE_SCHEMA_V: u8 = 5;

const ESSENCE_VENDOR_TIERS: [&str; 7] = [
    "whispering",
    "muttering",
    "weeping",
    "wailing",
    "screaming",
    "shrieking",
    "deafening",
];

const OIL_VENDOR_TIERS: [&str; 13] = [
    "clear oil",
    "sepia oil",
    "amber oil",
    "verdant oil",
    "teal oil",
    "azure oil",
    "indigo oil",
    "violet oil",
    "crimson oil",
    "black oil",
    "opalescent oil",
    "silver oil",
    "golden oil",
];

fn graph_slot_map_key(category: &str, name_lower: &str, variant: &str) -> String {
    format!("{category}\x1f{name_lower}\x1f{variant}")
}

/// Enforces deterministic Path of Exile 3:1 vendor-upgrade ceilings across the 7 standard Essence
/// tiers (`Whispering -> ... -> Deafening`) and 13 Blight Oil tiers (`Clear -> ... -> Golden`,
/// leaving `Reflective Oil` and `Tainted Oil` untouched).
///
/// Prevents single-item Faustus Currency Exchange RMT wash-trades on illiquid low-tier Essences
/// or Oils (such as `Wailing Essence of Loathing` trading 1x for 373 Divines while `Screaming`
/// is 0.45c and `Deafening` is 10.36c) from poisoning valuation, while leaving genuine top-tier
/// spikes (`Deafening` / `Golden Oil`) intact for the interactive Suspicious Spike Quarantine Gate.
fn apply_vendor_tier_ceilings(
    by_name: &mut HashMap<String, Vec<PriceEntry>>,
) -> HashMap<String, (f64, String)> {
    let mut clamps: HashMap<String, (f64, String)> = HashMap::new();
    // 1. Standard 7-tier Essences (`"{Tier} Essence of {Kind}"`)
    let mut essence_kinds: Vec<String> = Vec::new();
    for (k, rows) in by_name.iter() {
        if rows.iter().any(|r| r.category == "Essence") {
            if let Some((_, rest)) = k.split_once(" essence of ") {
                let kind = rest.trim().to_string();
                if !kind.is_empty() && !essence_kinds.contains(&kind) {
                    essence_kinds.push(kind);
                }
            }
        }
    }
    for kind in essence_kinds {
        let mut tier_vals: [Option<(f64, usize)>; 7] = [None; 7];
        let mut tier_names: [String; 7] = std::array::from_fn(|_| String::new());
        for (ti, prefix) in ESSENCE_VENDOR_TIERS.iter().enumerate() {
            let full_key = format!("{prefix} essence of {kind}");
            if let Some(rows) = by_name.get(&full_key) {
                if let Some(e) = rows.iter().find(|r| r.category == "Essence") {
                    tier_vals[ti] = Some((e.chaos, e.sparkline.len()));
                    tier_names[ti] = e.name.clone();
                }
            }
        }
        clamp_three_to_one_ladder(&tier_vals, |ti, anchor_hi, clamped_chaos| {
            let full_key = format!("{} essence of {kind}", ESSENCE_VENDOR_TIERS[ti]);
            let anchor_lbl = if !tier_names[anchor_hi].is_empty() {
                tier_names[anchor_hi].clone()
            } else {
                format!("{} Essence of {kind}", ESSENCE_VENDOR_TIERS[anchor_hi])
            };
            if let Some(rows) = by_name.get_mut(&full_key) {
                for r in rows.iter_mut().filter(|r| r.category == "Essence") {
                    let orig = r.chaos;
                    r.chaos = clamped_chaos;
                    clamps.insert(
                        full_key.clone(),
                        (
                            orig,
                            format!(
                                "Capped via 3:1 Essence vendor upgrade rule against {anchor_lbl}"
                            ),
                        ),
                    );
                }
            }
        });
    }

    // 2. 13-tier Blight Oils (`Clear Oil -> ... -> Golden Oil`)
    let mut oil_vals: [Option<(f64, usize)>; 13] = [None; 13];
    let mut oil_names: [String; 13] = std::array::from_fn(|_| String::new());
    for (ti, oil_key) in OIL_VENDOR_TIERS.iter().enumerate() {
        if let Some(rows) = by_name.get(*oil_key) {
            if let Some(e) = rows.iter().find(|r| r.category == "Oil") {
                oil_vals[ti] = Some((e.chaos, e.sparkline.len()));
                oil_names[ti] = e.name.clone();
            }
        }
    }
    clamp_three_to_one_ladder(&oil_vals, |ti, anchor_hi, clamped_chaos| {
        let oil_key = OIL_VENDOR_TIERS[ti];
        let anchor_lbl = if !oil_names[anchor_hi].is_empty() {
            oil_names[anchor_hi].clone()
        } else {
            OIL_VENDOR_TIERS[anchor_hi].to_string()
        };
        if let Some(rows) = by_name.get_mut(oil_key) {
            for r in rows.iter_mut().filter(|r| r.category == "Oil") {
                let orig = r.chaos;
                r.chaos = clamped_chaos;
                clamps.insert(
                    oil_key.to_string(),
                    (
                        orig,
                        format!(
                            "Capped via 3:1 Blight Oil vendor upgrade rule against {anchor_lbl}"
                        ),
                    ),
                );
            }
        }
    });
    clamps
}

fn clamp_three_to_one_ladder<const N: usize>(
    tiers: &[Option<(f64, usize)>; N],
    mut apply_clamp: impl FnMut(usize, usize, f64),
) {
    // Skip using a sparse (`<= 2` active days) upper tier as an anchor if a liquid (`>= 4` days)
    // lower tier exists and the upper tier exceeds `3^(gap) * 10x` of that liquid lower tier
    // (so a wash-traded top tier stays un-anchored for the interactive Quarantine Check-Gate).
    let is_sparse_outlier_above_liquid_lower = |h: usize, h_chaos: f64, h_days: usize| -> bool {
        if h_days > 2 {
            return false;
        }
        (0..h).any(|l| {
            tiers[l].is_some_and(|(l_chaos, l_days)| {
                l_days >= 4
                    && l_chaos > 0.0
                    && h_chaos > l_chaos * 3.0_f64.powi((h - l) as i32) * 10.0
            })
        })
    };

    let mut anchor: Option<(usize, f64)> = None;
    for t in (0..N).rev() {
        let Some((t_chaos, t_days)) = tiers[t] else {
            continue;
        };
        if let Some((h, h_chaos)) = anchor {
            let steps = (h - t) as i32;
            let vendor_equiv = (h_chaos / 3.0_f64.powi(steps)).max(0.01);
            // 1 unit of a strictly inferior lower tier can never organically exceed 3x a higher tier
            // when 3 lower units deterministically vendor-upgrade into 1 higher unit.
            if t_chaos > h_chaos * 3.0 {
                apply_clamp(t, h, vendor_equiv);
                anchor = Some((t, vendor_equiv));
                continue;
            }
        }
        if !is_sparse_outlier_above_liquid_lower(t, t_chaos, t_days) {
            anchor = Some((t, t_chaos));
        }
    }
}

/// Parses deterministic `<currencyitem>{[Kx ]CurrencyName}` Divination Card metadata from GGG's
/// item tooltip (`Stack Size: cur/set_size` + single-line `card_reward_raw`).
/// Returns `Some((set_size, reward_qty, reward_currency_name))`.
fn parse_divination_card_currency_turn_in(item: &NormalizedItem) -> Option<(u32, u32, String)> {
    if item.frame_type != 6 || item.tooltip.card_reward_raw.len() != 1 {
        return None;
    }
    let raw = item.tooltip.card_reward_raw[0].trim();
    let inner = raw
        .strip_prefix("<currencyitem>{")?
        .strip_suffix('}')?
        .trim();
    if inner.is_empty() || inner.contains('{') || inner.contains('}') || inner.contains('<') {
        return None;
    }

    let mut set_size: Option<u32> = None;
    for prop in &item.tooltip.properties {
        let trimmed = prop.trim();
        if trimmed.len() >= 11 && trimmed[..11].eq_ignore_ascii_case("stack size:") {
            if let Some((_, max_part)) = trimmed[11..].split_once('/') {
                let digits: String = max_part
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u32>() {
                    if n >= 1 {
                        set_size = Some(n);
                        break;
                    }
                }
            }
        }
    }
    let set_size = set_size?;

    let (reward_qty, reward_name) = if let Some((num_s, rest)) = inner.split_once("x ") {
        if !num_s.is_empty() && num_s.bytes().all(|b| b.is_ascii_digit()) {
            let q = num_s.parse::<u32>().ok()?.max(1);
            (q, rest.trim().to_string())
        } else {
            (1, inner.to_string())
        }
    } else {
        (1, inner.to_string())
    };
    if reward_name.is_empty() {
        return None;
    }
    Some((set_size, reward_qty, reward_name))
}

impl Default for PriceTable {
    fn default() -> Self {
        Self {
            schema_v: CURRENT_PRICE_CACHE_SCHEMA_V,
            league: "Covens".to_string(),
            fetched_at: Utc::now(),
            divine_chaos: 190.0,
            by_name: HashMap::new(),
            currency_icons: HashMap::new(),
            graph_slots: HashMap::new(),
            vendor_clamps: HashMap::new(),
            etag: None,
            total_entries: 0,
            cached_currency_names: Vec::new(),
            cached_graph_horizon: None,
        }
    }
}

impl PriceTable {
    fn compute_currency_names(
        by_name: &HashMap<String, Vec<PriceEntry>>,
        divine_chaos: f64,
    ) -> Vec<String> {
        let mut pairs: Vec<(String, f64)> = by_name
            .values()
            .flatten()
            .filter(|e| e.category == "Currency")
            .map(|e| (e.name.clone(), e.chaos))
            .collect();
        if !pairs
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("Chaos Orb"))
        {
            pairs.push(("Chaos Orb".to_string(), 1.0));
        }
        if !pairs
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("Divine Orb"))
        {
            pairs.push(("Divine Orb".to_string(), divine_chaos));
        }
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut seen = std::collections::HashSet::new();
        pairs
            .into_iter()
            .filter(|(n, _)| seen.insert(n.to_ascii_lowercase()))
            .map(|(n, _)| n)
            .collect()
    }

    /// Loads a cached price table from disk if it's younger than `max_age_mins` and has sparklines (`schema_v >= 2`).
    pub fn load_cached(league: &str, max_age_mins: i64) -> Option<Self> {
        let mut table: Self = crate::http_util::read_cache_json_sync(&price_cache_path(league))?;
        let age = Utc::now().signed_duration_since(table.fetched_at);
        if table.schema_v < CURRENT_PRICE_CACHE_SCHEMA_V
            || table.currency_icons.is_empty()
            || age.num_minutes() > max_age_mins
            || table.total_entries == 0
        {
            return None;
        }
        table
            .by_name
            .retain(|k, _| !crate::poe_api::is_ignored_scroll_name(k));
        table.cached_currency_names =
            Self::compute_currency_names(&table.by_name, table.divine_chaos);
        table.cached_graph_horizon = Some(Self::compute_graph_horizon(&table.by_name));
        Some(table)
    }

    /// Loads a cached price table from disk regardless of age (strictly for `ETag` / `304` revalidation).
    pub fn load_any_cached(league: &str) -> Option<Self> {
        let mut table: Self = crate::http_util::read_cache_json_sync(&price_cache_path(league))?;
        if table.schema_v < CURRENT_PRICE_CACHE_SCHEMA_V
            || table.currency_icons.is_empty()
            || table.total_entries == 0
        {
            return None;
        }
        table
            .by_name
            .retain(|k, _| !crate::poe_api::is_ignored_scroll_name(k));
        table.cached_currency_names =
            Self::compute_currency_names(&table.by_name, table.divine_chaos);
        table.cached_graph_horizon = Some(Self::compute_graph_horizon(&table.by_name));
        Some(table)
    }

    pub fn save_cache(&self) {
        crate::http_util::write_cache_json_sync(&price_cache_path(&self.league), self);
    }

    /// Fetches PoE 1 prices preferring the pre-compressed `poewealth.cc/api/economy/v1` cache
    /// with conditional `If-None-Match` (`304 Not Modified`), automatically falling back to
    /// direct `poe.ninja` endpoints for Private Leagues or if the cache endpoint is unreachable.
    pub async fn refresh_live_with_client(
        client: &reqwest::Client,
        league: &str,
        prev_cached: Option<&Self>,
    ) -> Result<Self> {
        if let Some(min_ver) = crate::http_util::economy_upgrade_required() {
            return Err(crate::http_util::economy_upgrade_required_error(&min_ver));
        }
        if !is_private_league(league) {
            #[derive(Deserialize)]
            struct Poe1EconomyBundleWire {
                #[serde(default)]
                league: String,
                dense: DenseOverviewsRoot,
                #[serde(default)]
                currency_icons: HashMap<String, String>,
            }
            let slug = poe_core::league::league_slug(league);
            if !slug.is_empty() {
                let url = format!(
                    "{}/poe1/prices/{slug}",
                    poe_core::league::POEWEALTH_ECONOMY_API_BASE
                );
                let prev_etag = prev_cached
                    .filter(|t| t.league.eq_ignore_ascii_case(league))
                    .and_then(|t| t.etag.as_deref());
                match crate::http_util::get_json_conditional::<Poe1EconomyBundleWire>(
                    client,
                    &url,
                    prev_etag,
                    std::time::Duration::from_secs(18),
                )
                .await
                {
                    Ok(crate::http_util::ConditionalJson::NotModified) => {
                        if let Some(prev) = prev_cached {
                            let mut refreshed = prev.clone();
                            refreshed.fetched_at = Utc::now();
                            refreshed.save_cache();
                            return Ok(refreshed);
                        }
                    }
                    Ok(crate::http_util::ConditionalJson::Fresh { value, etag }) => {
                        let resolved_name = if value.league.trim().is_empty() {
                            league
                        } else {
                            value.league.trim()
                        };
                        let mut table = Self::from_dense_root(resolved_name, value.dense);
                        table.currency_icons = value.currency_icons;
                        table.etag = etag;
                        if table.total_entries > 0 {
                            table.save_cache();
                            return Ok(table);
                        }
                    }
                    Ok(crate::http_util::ConditionalJson::UpgradeRequired { min_version }) => {
                        return Err(crate::http_util::economy_upgrade_required_error(
                            min_version.as_deref().unwrap_or("latest"),
                        ));
                    }
                    Err(_) => {
                        // Fall through cleanly to direct poe.ninja fallback.
                    }
                }
            }
        }
        Self::fetch_live_direct_with_client(client, league).await
    }

    pub async fn fetch_live_with_client(client: &reqwest::Client, league: &str) -> Result<Self> {
        let disk_prev = Self::load_any_cached(league);
        Self::refresh_live_with_client(client, league, disk_prev.as_ref()).await
    }

    /// Direct upstream fallback: fetches `dense/overviews` and icon overviews from `poe.ninja`.
    async fn fetch_live_direct_with_client(client: &reqwest::Client, league: &str) -> Result<Self> {
        let enc_league = urlencoding::encode(league.trim());
        let url = format!(
            "https://poe.ninja/poe1/api/economy/current/dense/overviews?league={enc_league}&language=en"
        );
        let icon_url = format!(
            "https://poe.ninja/poe1/api/economy/exchange/current/overview?league={enc_league}&type=Currency"
        );

        let dense_fut = async {
            let resp = client
                .get(&url)
                .header("User-Agent", crate::app_info::USER_AGENT)
                .send()
                .await
                .context("Failed reaching poe.ninja")?;
            if !resp.status().is_success() {
                anyhow::bail!("poe.ninja returned HTTP {}", resp.status());
            }
            resp.json::<DenseOverviewsRoot>()
                .await
                .context("Failed parsing poe.ninja dense overviews JSON")
        };
        let icons_fut = async {
            let ic_resp = client
                .get(&icon_url)
                .header("User-Agent", crate::app_info::USER_AGENT)
                .send()
                .await
                .ok()?;
            if !ic_resp.status().is_success() {
                return None;
            }
            ic_resp.json::<serde_json::Value>().await.ok()
        };

        let viscera_icon_url = format!(
            "https://poe.ninja/poe1/api/economy/stash/current/item/overview?league={}&type=Viscera",
            urlencoding::encode(league)
        );
        let viscera_icons_fut = async {
            let v_resp = client
                .get(&viscera_icon_url)
                .header("User-Agent", crate::app_info::USER_AGENT)
                .send()
                .await
                .ok()?;
            if !v_resp.status().is_success() {
                return None;
            }
            v_resp.json::<serde_json::Value>().await.ok()
        };

        let (dense_res, icons_opt, viscera_icons_opt) =
            tokio::join!(dense_fut, icons_fut, viscera_icons_fut);
        let root = dense_res?;
        let mut table = Self::from_dense_root(league, root);

        if let Some(val) = icons_opt {
            if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
                for it in items {
                    let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let img = it
                        .get("image")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if !name.is_empty() && !img.is_empty() {
                        let full = if img.starts_with('/') {
                            format!("https://web.poecdn.com{img}")
                        } else {
                            img.to_string()
                        };
                        table.currency_icons.insert(name.to_ascii_lowercase(), full);
                    }
                }
            }
        }
        if let Some(val) = viscera_icons_opt {
            if let Some(lines) = val.get("lines").and_then(|v| v.as_array()) {
                for line in lines {
                    let name = line
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let img = line
                        .get("icon")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    if !name.is_empty() && !img.is_empty() {
                        let full = if img.starts_with('/') {
                            format!("https://web.poecdn.com{img}")
                        } else {
                            img.to_string()
                        };
                        table
                            .currency_icons
                            .entry(name.to_ascii_lowercase())
                            .or_insert_with(|| full.clone());
                        let (base, _) = poe_core::item_helpers::split_viscera_trade_type(name);
                        if !base.is_empty() {
                            table
                                .currency_icons
                                .entry(base.to_ascii_lowercase())
                                .or_insert(full);
                        }
                    }
                }
            }
        }

        if table.total_entries > 0 {
            table.save_cache();
        }
        Ok(table)
    }

    fn from_dense_root(league: &str, root: DenseOverviewsRoot) -> Self {
        let mut by_name: HashMap<String, Vec<PriceEntry>> = HashMap::with_capacity(16_000);
        let mut graph_slots: HashMap<String, Vec<Option<f32>>> = HashMap::with_capacity(16_000);
        let mut divine_chaos = 190.0f64;
        let mut total_entries = 0usize;

        // Avoid double-inserting `Currency` / `Fragment` which appear in both arrays
        let mut seen_blocks: std::collections::HashSet<String> = std::collections::HashSet::new();

        for block in root
            .currency_overviews
            .into_iter()
            .chain(root.item_overviews)
        {
            if block.kind.is_empty() || !seen_blocks.insert(block.kind.clone()) {
                continue;
            }
            for line in block.lines {
                let Some(chaos) = line.chaos else {
                    continue;
                };
                if !chaos.is_finite()
                    || chaos <= 0.0
                    || line.name.is_empty()
                    || crate::poe_api::is_ignored_scroll_name(&line.name)
                {
                    continue;
                }
                if block.kind == "Currency" && line.name == "Divine Orb" && chaos >= 1.0 {
                    divine_chaos = chaos;
                }
                let raw_slots: Vec<Option<f32>> = line
                    .graph
                    .iter()
                    .map(|v| v.filter(|x| x.is_finite()).map(|x| x as f32))
                    .collect();
                let sparkline: Vec<f32> = raw_slots.iter().flatten().copied().collect();
                let change_7d_pct = sparkline.last().copied().map(|v| v as f64);
                let key = line.name.to_ascii_lowercase();
                let variant = line.variant.unwrap_or_default();
                if !raw_slots.is_empty() {
                    let tail = if raw_slots.len() > 7 {
                        raw_slots[raw_slots.len() - 7..].to_vec()
                    } else {
                        raw_slots
                    };
                    graph_slots.insert(graph_slot_map_key(&block.kind, &key, &variant), tail);
                }
                by_name.entry(key).or_default().push(PriceEntry {
                    name: line.name,
                    category: block.kind.clone(),
                    variant,
                    chaos,
                    change_7d_pct,
                    sparkline,
                });
                total_entries += 1;
            }
        }

        let vendor_clamps = apply_vendor_tier_ceilings(&mut by_name);

        // Chaos Orb itself is always exactly 1.0c
        by_name.insert(
            "chaos orb".to_string(),
            vec![PriceEntry {
                name: "Chaos Orb".to_string(),
                category: "Currency".to_string(),
                variant: String::new(),
                chaos: 1.0,
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
            }],
        );
        graph_slots.insert(
            graph_slot_map_key("Currency", "chaos orb", ""),
            vec![Some(0.0); 7],
        );

        let cached_currency_names = Self::compute_currency_names(&by_name, divine_chaos);
        let cached_graph_horizon = Some(Self::compute_graph_horizon(&by_name));
        Self {
            schema_v: CURRENT_PRICE_CACHE_SCHEMA_V,
            league: league.to_string(),
            fetched_at: Utc::now(),
            divine_chaos,
            by_name,
            currency_icons: HashMap::new(),
            graph_slots,
            vendor_clamps,
            etag: None,
            total_entries,
            cached_currency_names,
            cached_graph_horizon,
        }
    }

    fn compute_graph_horizon(by_name: &HashMap<String, Vec<PriceEntry>>) -> usize {
        by_name
            .iter()
            .filter(|(k, _)| k.as_str() != "chaos orb")
            .flat_map(|(_, rows)| rows.iter())
            .filter(|e| e.category == "Currency")
            .map(|e| e.sparkline.len())
            .max()
            .unwrap_or(0)
    }

    /// Maximum active 7-day graph history length among core non-Chaos currencies.
    /// Returns `4..=7` in a mature league (>= 4 days old) and `0..=3` on Day 1-3 of a new league launch
    /// (or in synthetic unit tests without 7d currency graphs) so sparse-graph triggers never misfire at launch.
    pub fn league_graph_horizon(&self) -> usize {
        self.cached_graph_horizon
            .unwrap_or_else(|| Self::compute_graph_horizon(&self.by_name))
    }

    pub fn graph_slots_for_entry(&self, entry: &PriceEntry) -> Vec<Option<f32>> {
        let key = graph_slot_map_key(
            &entry.category,
            &entry.name.to_ascii_lowercase(),
            &entry.variant,
        );
        if let Some(slots) = self.graph_slots.get(&key) {
            return slots.clone();
        }
        entry.sparkline.iter().copied().map(Some).collect()
    }

    /// Returns the chaos value of a named currency (`"Chaos Orb"` = 1.0, `"Divine Orb"` = `divine_chaos`).
    pub fn currency_chaos(&self, name: &str) -> Option<f64> {
        let key = name.trim().to_ascii_lowercase();
        if key == "chaos orb" {
            return Some(1.0);
        }
        if key == "divine orb" {
            return Some(self.divine_chaos.max(1.0));
        }
        let rows = self.by_name.get(&key)?;
        rows.iter()
            .find(|e| e.category == "Currency")
            .or_else(|| rows.first())
            .map(|e| e.chaos)
            .filter(|v| v.is_finite() && *v > 0.0)
    }

    /// Returns how many units of `pay_currency` (left icon) are required to get 1 unit of
    /// `target_currency` (right icon), i.e. `target_chaos / pay_chaos` (`X pay -> 1 target`).
    pub fn convert_currency(&self, pay_currency: &str, target_currency: &str) -> Option<f64> {
        let pay = self.currency_chaos(pay_currency)?;
        let target = self.currency_chaos(target_currency)?;
        if pay <= 0.0 {
            return None;
        }
        Some(target / pay)
    }

    fn deterministic_stackable_reward_chaos(&self, reward_name: &str) -> Option<f64> {
        let key = reward_name.trim().to_ascii_lowercase();
        if key == "chaos orb" {
            return Some(1.0);
        }
        if key == "divine orb" {
            return Some(self.divine_chaos.max(1.0));
        }
        let rows = self.by_name.get(&key)?;
        let horizon = self.league_graph_horizon();
        let div = self.divine_chaos.max(20.0);
        rows.iter()
            .find(|e| {
                matches!(
                    e.category.as_str(),
                    "Currency"
                        | "Fragment"
                        | "Oil"
                        | "Essence"
                        | "Scarab"
                        | "DeliriumOrb"
                        | "Fossil"
                        | "Resonator"
                        | "Omen"
                        | "Tattoo"
                ) && e.variant.is_empty()
                    && e.chaos.is_finite()
                    && e.chaos > 0.0
                    && !(horizon >= 4 && e.sparkline.len() <= 2 && e.chaos >= div * 2.0)
            })
            .map(|e| e.chaos)
    }

    fn divination_card_currency_ceiling_from_parts(
        &self,
        set_size: u32,
        reward_qty: u32,
        reward_name: &str,
    ) -> Option<(f64, f64)> {
        let reward_unit = self.deterministic_stackable_reward_chaos(reward_name)?;
        let intrinsic = ((reward_qty as f64) * reward_unit / (set_size as f64)).max(0.01);
        let max_sane = (intrinsic * 3.0).max(intrinsic + 15.0);
        Some((intrinsic, max_sane))
    }

    /// For Divination Cards (`frame_type == 6`) whose single turn-in reward is a concrete
    /// `<currencyitem>{K x CurrencyName}` across a set of `N` cards (`Stack Size: cur/N`),
    /// returns `(intrinsic_card_chaos, max_sane_card_chaos)` so RMT wash-trades on cheap
    /// currency cards (like `Lucky Connections`: `20x Orb of Fusing / 7`) are clamped silently.
    pub fn divination_card_currency_ceiling(&self, item: &NormalizedItem) -> Option<(f64, f64)> {
        let (set_size, reward_qty, reward_name) = parse_divination_card_currency_turn_in(item)?;
        self.divination_card_currency_ceiling_from_parts(set_size, reward_qty, &reward_name)
    }

    /// Inspects whether `item` had an anomalous upstream `poe.ninja` price clamped by either
    /// a deterministic `<currencyitem>` Divination Card turn-in rule or a 3:1 vendor ladder.
    /// Returns `Some((raw_api_unit_chaos, action_kind, reason))`.
    pub fn inspect_item_clamp(
        &self,
        item: &NormalizedItem,
        applied_unit_chaos: f64,
    ) -> Option<(f64, &'static str, String)> {
        let name_key = item.display_name.trim().to_ascii_lowercase();
        if item.frame_type == 6 {
            if let Some((set_size, reward_qty, reward_name)) =
                parse_divination_card_currency_turn_in(item)
            {
                if let Some((_intrinsic, max_sane)) = self
                    .divination_card_currency_ceiling_from_parts(set_size, reward_qty, &reward_name)
                {
                    if let Some(best) = self
                        .by_name
                        .get(&name_key)
                        .and_then(|rows| rows.iter().find(|e| e.category != "BaseType"))
                    {
                        if best.chaos > max_sane && best.chaos > applied_unit_chaos + 1.0 {
                            return Some((
                                best.chaos,
                                "card_cap",
                                format!(
                                    "Capped via Divination Card turn-in reward ({reward_qty}x {reward_name} / {set_size} cards)"
                                ),
                            ));
                        }
                    }
                }
            }
        }
        if let Some((raw_c, note)) = self.vendor_clamps.get(&name_key) {
            if *raw_c > applied_unit_chaos + 1.0 {
                return Some((*raw_c, "vendor_cap", note.clone()));
            }
        }
        None
    }

    /// Returns `(max_sane_unit_chaos, action_kind, reason)` whenever `name` is governed by a
    /// deterministic game-mechanic ceiling (Divination Card currency turn-in or 3:1 Essence / Oil ladder).
    pub fn deterministic_item_ceiling_details(
        &self,
        name: &str,
        sample_card: Option<&NormalizedItem>,
    ) -> Option<(f64, &'static str, String)> {
        if let Some(card) = sample_card {
            if let Some((set_size, reward_qty, reward_name)) =
                parse_divination_card_currency_turn_in(card)
            {
                if let Some((_intrinsic, max_sane)) = self
                    .divination_card_currency_ceiling_from_parts(set_size, reward_qty, &reward_name)
                {
                    return Some((
                        max_sane,
                        "card_cap",
                        format!(
                            "Capped via Divination Card turn-in reward ({reward_qty}x {reward_name} / {set_size} cards)"
                        ),
                    ));
                }
            }
        }
        let lower = name.trim().to_ascii_lowercase();
        let horizon = self.league_graph_horizon();
        let div = self.divine_chaos.max(20.0);

        if let Some((prefix, kind_raw)) = lower.split_once(" essence of ") {
            let kind = kind_raw.trim();
            if let Some(ti) = ESSENCE_VENDOR_TIERS[..6]
                .iter()
                .position(|&p| p == prefix.trim())
            {
                for (hi, upper_prefix) in ESSENCE_VENDOR_TIERS.iter().enumerate().skip(ti + 1) {
                    let upper_key = format!("{upper_prefix} essence of {kind}");
                    if let Some(rows) = self.by_name.get(&upper_key) {
                        if let Some(e) = rows.iter().find(|r| {
                            r.category == "Essence"
                                && r.chaos.is_finite()
                                && r.chaos > 0.0
                                && !(horizon >= 4 && r.sparkline.len() <= 2 && r.chaos >= div * 2.0)
                        }) {
                            let steps = (hi - ti) as i32;
                            let equiv = (e.chaos / 3.0_f64.powi(steps)).max(0.01);
                            let ceil = (equiv * 9.0).max(e.chaos * 3.0).max(15.0);
                            return Some((
                                ceil,
                                "vendor_cap",
                                format!(
                                    "Capped via 3:1 Essence vendor upgrade rule against {}",
                                    e.name
                                ),
                            ));
                        }
                    }
                }
            }
        }

        if let Some(ti) = OIL_VENDOR_TIERS[..12]
            .iter()
            .position(|&o| o == lower.as_str())
        {
            for (hi, upper_oil) in OIL_VENDOR_TIERS.iter().enumerate().skip(ti + 1) {
                if let Some(rows) = self.by_name.get(*upper_oil) {
                    if let Some(e) = rows.iter().find(|r| {
                        r.category == "Oil"
                            && r.chaos.is_finite()
                            && r.chaos > 0.0
                            && !(horizon >= 4 && r.sparkline.len() <= 2 && r.chaos >= div * 2.0)
                    }) {
                        let steps = (hi - ti) as i32;
                        let equiv = (e.chaos / 3.0_f64.powi(steps)).max(0.01);
                        let ceil = (equiv * 9.0).max(e.chaos * 3.0).max(15.0);
                        return Some((
                            ceil,
                            "vendor_cap",
                            format!(
                                "Capped via 3:1 Blight Oil vendor upgrade rule against {}",
                                e.name
                            ),
                        ));
                    }
                }
            }
        }

        None
    }

    /// Returns a deterministic game-mechanic upper bound (`max_sane_unit_chaos`) for items
    /// governed by 3:1 vendor upgrade ladders (standard Essence tiers `Whispering..Shrieking`
    /// and Blight Oil tiers `Clear..Silver`) or deterministic `<currencyitem>` Divination Card
    /// turn-in sets. Used to auto-repair historical RMT spikes already recorded in SQLite.
    pub fn deterministic_item_ceiling_chaos(
        &self,
        name: &str,
        sample_card: Option<&NormalizedItem>,
    ) -> Option<f64> {
        self.deterministic_item_ceiling_details(name, sample_card)
            .map(|(ceil, _, _)| ceil)
    }

    /// Resolves the official `web.poecdn.com` icon URL for any currency, with built-in fallbacks
    /// for major Path of Exile currencies so icons render cleanly even before a fresh cache refresh.
    pub fn currency_icon_url(&self, name: &str) -> String {
        let key = name.trim().to_ascii_lowercase();
        if let Some(u) = self.currency_icons.get(&key) {
            if !u.is_empty() {
                return u.clone();
            }
        }
        known_currency_icon_url(&key).to_string()
    }

    /// Returns all selectable currency names sorted cleanly by value descending (with Chaos Orb included).
    pub fn available_currency_names(&self) -> Vec<String> {
        if !self.cached_currency_names.is_empty() {
            return self.cached_currency_names.clone();
        }
        Self::compute_currency_names(&self.by_name, self.divine_chaos)
    }

    /// Resolves the unit chaos value of a normalized PoE item using category, links, gem level/quality,
    /// corruption, Viscera implicit mod matching, map tier, and unique variant hints (such as Mageblood's flask count).
    pub fn price_item(&self, item: &NormalizedItem) -> Option<PricedMatch> {
        if crate::poe_api::is_ignored_scroll_item(item) {
            return None;
        }
        let name_key = item.display_name.to_ascii_lowercase();
        if name_key == "chaos orb" {
            return Some(PricedMatch {
                unit_chaos: 1.0,
                category: "Currency".to_string(),
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
                graph_slots: vec![Some(0.0); 7],
                variant_hint: None,
            });
        }
        // 0. Endgame & Special Maps (handled before generic rarity rules so Rare/Magic maps
        //    such as Vaal Temple, Nightmare/T17, Originator, Influenced Guardian, Blighted,
        //    Blight-ravaged, Unique, and Valdo's foil maps are ALL accurately priced!)
        if item.is_map() {
            if let Some(m) = self.price_map(item) {
                return Some(m);
            }
        }

        // Skip generic unpriced Rare / Magic gear unless it's a valued Cluster Jewel / Base / Map / Unique / Currency / Viscera.
        // For Vaal Transfigured gems (`"Vaal X (Transfigured Y)"`), fall back to the transfigured
        // skill `display_title_override` (`"Transfigured Y"`) rather than the 1c `"Vaal X"` base!
        let candidates = self.by_name.get(&name_key).or_else(|| {
            if item.frame_type == 4 {
                let ov_key = item
                    .tooltip
                    .display_title_override
                    .trim()
                    .to_ascii_lowercase();
                if !ov_key.is_empty() && name_key.contains(" (") {
                    self.by_name.get(&ov_key)
                } else {
                    if !ov_key.is_empty() {
                        self.by_name.get(&ov_key)
                    } else {
                        None
                    }
                    .or_else(|| self.by_name.get(&item.base_type.to_ascii_lowercase()))
                }
            } else if matches!(item.frame_type, 0 | 5 | 6 | 15) {
                self.by_name.get(&item.base_type.to_ascii_lowercase())
            } else {
                None
            }
        })?;

        if candidates.is_empty() {
            return None;
        }

        // 1. Exact currency / div card / stackable fragment / fossil / essence / scarab match
        if matches!(item.frame_type, 5 | 6) {
            if let Some(best) = candidates
                .iter()
                .find(|e| e.category != "BaseType")
                .or_else(|| candidates.first())
            {
                let mut unit_chaos = best.chaos;
                if item.frame_type == 6 {
                    if let Some((intrinsic, max_sane)) = self.divination_card_currency_ceiling(item)
                    {
                        if unit_chaos > max_sane {
                            unit_chaos = intrinsic;
                        }
                    }
                }
                return Some(PricedMatch {
                    unit_chaos,
                    category: friendly_category(&best.category),
                    change_7d_pct: best.change_7d_pct,
                    sparkline: best.sparkline.clone(),
                    graph_slots: self.graph_slots_for_entry(best),
                    variant_hint: None,
                });
            }
        }

        // 1b. Viscera (`frame_type == 15`, Covens of Umbra): match rolled implicit mod(s)
        //     against `poe.ninja`'s `Viscera` `variant` templates!
        if item.frame_type == 15 || candidates.iter().any(|e| e.category == "Viscera") {
            if let Some(m) = self.price_viscera(item, candidates) {
                return Some(m);
            }
        }

        // 2. Skill Gems (`frame_type == 4`): match `level/quality[c]` strictly within `SkillGem`
        //    (preventing `ImbuedGem` pollution unless the gem is actually imbued).
        if item.frame_type == 4 {
            if let Some(m) = self.price_skill_gem(item, candidates) {
                return Some(m);
            }
        }

        // 3. Unique / Relic / Foulborn items (`frame_type == 3 | 9 | 10`): match Voices passives,
        //    Forbidden Flame/Flesh allocated notable, Mageblood flask count, 5L / 6L, and baseType!
        if matches!(item.frame_type, 3 | 9 | 10) {
            if name_key == "forbidden flame" || name_key == "forbidden flesh" {
                let fb_rows: Vec<&PriceEntry> = candidates
                    .iter()
                    .filter(|e| e.category == "ForbiddenJewel" && !e.variant.trim().is_empty())
                    .collect();
                let exp_lowers: Vec<String> = item
                    .tooltip
                    .explicit_mods
                    .iter()
                    .map(|m| m.trim().to_ascii_lowercase())
                    .collect();
                if let Some(m) = fb_rows.iter().find(|e| {
                    let v_l = e.variant.trim().to_ascii_lowercase();
                    let notable = v_l.strip_prefix("allocates ").unwrap_or(&v_l).trim();
                    !notable.is_empty()
                        && exp_lowers.iter().any(|line| {
                            line.starts_with(&format!("allocates {notable} if "))
                                || line == &format!("allocates {notable}")
                        })
                }) {
                    return Some(PricedMatch {
                        unit_chaos: m.chaos,
                        category: friendly_category(&m.category),
                        change_7d_pct: m.change_7d_pct,
                        sparkline: m.sparkline.clone(),
                        graph_slots: self.graph_slots_for_entry(m),
                        variant_hint: Some(m.variant.clone()),
                    });
                }
                return None;
            }

            let uniq_rows: Vec<&PriceEntry> = candidates
                .iter()
                .filter(|e| e.category.starts_with("Unique"))
                .collect();
            if let Some((e, explicit_hint)) = match_unique_entry_in_rows(
                &uniq_rows,
                name_key == "voices",
                &item.tooltip.explicit_mods,
                item.flask_count_hint,
                item.links,
                &item.base_type,
            ) {
                return Some(PricedMatch {
                    unit_chaos: e.chaos,
                    category: friendly_category(&e.category),
                    change_7d_pct: e.change_7d_pct,
                    sparkline: e.sparkline.clone(),
                    graph_slots: self.graph_slots_for_entry(e),
                    variant_hint: explicit_hint,
                });
            }
        }

        // 4. Maps (match tier when available)
        if let Some(tier) = item.map_tier {
            let map_rows: Vec<&PriceEntry> = candidates
                .iter()
                .filter(|e| e.category.contains("Map"))
                .collect();
            if !map_rows.is_empty() {
                let tier_tag = format!("T{tier}");
                let picked = map_rows
                    .iter()
                    .find(|e| e.variant.contains(&tier_tag))
                    .or_else(|| map_rows.iter().min_by(|a, b| a.chaos.total_cmp(&b.chaos)));
                if let Some(e) = picked {
                    return Some(PricedMatch {
                        unit_chaos: e.chaos,
                        category: "Map".to_string(),
                        change_7d_pct: e.change_7d_pct,
                        sparkline: e.sparkline.clone(),
                        graph_slots: self.graph_slots_for_entry(e),
                        variant_hint: None,
                    });
                }
            }
        }

        // 5. General stackables/league items (Fossils, Resonators, Essences, Oils, Tattoos, Omens, etc.)
        //    Explicitly exclude `BaseType`, `ClusterJewel`, `ImbuedGem`, and `Viscera` here.
        let general_rows: Vec<&PriceEntry> = candidates
            .iter()
            .filter(|e| {
                !matches!(
                    e.category.as_str(),
                    "BaseType" | "ClusterJewel" | "ImbuedGem" | "Viscera"
                )
            })
            .collect();
        if let Some(best) = general_rows
            .iter()
            .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        {
            return Some(PricedMatch {
                unit_chaos: best.chaos,
                category: friendly_category(&best.category),
                change_7d_pct: best.change_7d_pct,
                sparkline: best.sparkline.clone(),
                graph_slots: self.graph_slots_for_entry(best),
                variant_hint: None,
            });
        }

        None
    }

    /// Matches a Skill Gem (`frame_type == 4`) strictly against `SkillGem` (or `ImbuedGem` only
    /// when the gem actually carries an imbued modifier) using exact level/quality/corruption first,
    /// then quantizing quality downward without ever inflating to a higher tier.
    fn price_skill_gem(
        &self,
        item: &NormalizedItem,
        candidates: &[PriceEntry],
    ) -> Option<PricedMatch> {
        let imbued_lines = crate::poe_api::collect_imbued_gem_lines(&item.tooltip);
        if let Some(best) = match_imbued_gem_entry(candidates, &imbued_lines) {
            return Some(PricedMatch {
                unit_chaos: best.chaos,
                category: "Skill Gem".to_string(),
                change_7d_pct: best.change_7d_pct,
                sparkline: best.sparkline.clone(),
                graph_slots: self.graph_slots_for_entry(best),
                variant_hint: Some(best.variant.clone()),
            });
        }

        let lvl = item.gem_level.unwrap_or(1);
        let qual = item.gem_quality.unwrap_or(0);
        let (picked, _exact_probe) = match_skill_gem_entry(candidates, lvl, qual, item.corrupted)?;

        Some(PricedMatch {
            unit_chaos: picked.chaos,
            category: "Skill Gem".to_string(),
            change_7d_pct: picked.change_7d_pct,
            sparkline: picked.sparkline.clone(),
            graph_slots: self.graph_slots_for_entry(picked),
            variant_hint: None,
        })
    }

    /// Prices a Viscera item (`frame_type == 15`) by normalizing its rolled GGG `implicitMods`
    /// against `poe.ninja`'s `Viscera` `variant` templates (supporting single-line, `" / "`-joined
    /// multi-line, and multi-implicit bases such as Coven Queen's Crown).
    fn price_viscera(
        &self,
        item: &NormalizedItem,
        candidates: &[PriceEntry],
    ) -> Option<PricedMatch> {
        let (picked, include_hint) = match_viscera_entry(
            candidates,
            &item.tooltip.implicit_mods,
            &item.tooltip.explicit_mods,
        )?;
        Some(PricedMatch {
            unit_chaos: picked.chaos,
            category: "Viscera".to_string(),
            change_7d_pct: picked.change_7d_pct,
            sparkline: picked.sparkline.clone(),
            graph_slots: self.graph_slots_for_entry(picked),
            variant_hint: include_hint
                .then(|| picked.variant.clone())
                .filter(|s| !s.is_empty()),
        })
    }

    /// Resolves exact prices for all Path of Exile map classes:
    /// Valdo's foil maps (`ValdoMap`), Unique maps (`UniqueMap`), Vaal Temple (normal + influenced),
    /// Blight-ravaged & Blighted maps, Nightmare/T17 maps, Originator maps, Conqueror/Elder/Shaper
    /// influenced maps, and standard tiered Atlas maps.
    fn price_map(&self, item: &NormalizedItem) -> Option<PricedMatch> {
        let name_key = item.display_name.to_ascii_lowercase();
        let base_key = item.base_type.to_ascii_lowercase();
        let hint = item.map_hint.as_deref();
        let tier = item.map_tier.unwrap_or(16);

        let lookup_cat = |key: &str, cat_pred: fn(&str) -> bool| -> Option<PricedMatch> {
            let rows = self.by_name.get(key)?;
            let matched: Vec<&PriceEntry> = rows.iter().filter(|e| cat_pred(&e.category)).collect();
            if matched.is_empty() {
                return None;
            }
            let tier_tag = format!("T{tier}");
            let picked = matched
                .iter()
                .find(|e| e.variant.contains(&tier_tag))
                .or_else(|| matched.iter().min_by(|a, b| a.chaos.total_cmp(&b.chaos)))?;
            Some(PricedMatch {
                unit_chaos: picked.chaos,
                category: friendly_category(&picked.category),
                change_7d_pct: picked.change_7d_pct,
                sparkline: picked.sparkline.clone(),
                graph_slots: self.graph_slots_for_entry(picked),
                variant_hint: None,
            })
        };

        // 1. Valdo's Maps (1,272 distinct reward maps in `ValdoMap`)
        if hint == Some("Valdo") || matches!(item.frame_type, 2 | 9) {
            if let Some(m) = lookup_cat(&name_key, |c| c == "ValdoMap") {
                return Some(m);
            }
        }

        // 2. Unique Maps (`Cortex`, `Replica Cortex`, `Doryani's Machinarium`, Distant Memories, etc.)
        if matches!(item.frame_type, 3 | 9) {
            if let Some(m) = lookup_cat(&name_key, |c| c == "UniqueMap") {
                return Some(m);
            }
        }

        // 3. Vaal Temple Maps (Conqueror/Elder influenced + plain Vaal Temple)
        if base_key == "vaal temple map" || name_key.contains("vaal temple map") {
            if let Some(h) = hint {
                let influenced_key = format!("{} vaal temple map", h.to_ascii_lowercase());
                if let Some(m) = lookup_cat(&influenced_key, |c| c == "Map") {
                    return Some(m);
                }
            }
            if let Some(m) = lookup_cat("vaal temple map", |c| c == "Map") {
                return Some(m);
            }
        }

        // 4. Blight-ravaged & Blighted Maps
        if hint == Some("Blight-ravaged") || base_key.contains("blight-ravaged") {
            let k = format!("blight-ravaged map (tier {tier})");
            if let Some(m) = lookup_cat(&k, |c| c == "BlightRavagedMap" || c == "Map") {
                return Some(m);
            }
            if let Some(m) = lookup_cat("blight-ravaged map (tier 16)", |c| c == "BlightRavagedMap")
            {
                return Some(m);
            }
        }
        if hint == Some("Blighted") || base_key.contains("blighted") {
            let k = format!("blighted map (tier {tier})");
            if let Some(m) = lookup_cat(&k, |c| c == "BlightedMap" || c == "Map") {
                return Some(m);
            }
            if let Some(m) = lookup_cat(&base_key, |c| c == "BlightedMap") {
                return Some(m);
            }
        }

        // 5. Nightmare / Tier 17 Endgame Maps
        if hint == Some("Nightmare") || item.map_tier == Some(17) {
            if let Some(m) = lookup_cat(&base_key, |c| c == "Map") {
                return Some(m);
            }
            if let Some(m) = lookup_cat("nightmare map", |c| c == "Map") {
                return Some(m);
            }
        }

        // 6. Originator-Influenced Maps (checks exact Originator entries first, then T17/tiered fallback)
        if hint == Some("Originator") {
            let k_tier = format!("originator map (tier {tier})");
            if let Some(m) = lookup_cat(&k_tier, |c| c.contains("Map"))
                .or_else(|| lookup_cat("originator map", |c| c.contains("Map")))
                .or_else(|| lookup_cat(&base_key, |c| c == "Map"))
            {
                return Some(m);
            }
            if item.map_tier == Some(17) {
                if let Some(m) = lookup_cat("nightmare map", |c| c == "Map") {
                    return Some(m);
                }
            }
        }

        // 7. Conqueror / Elder Guardian / Shaper Guardian Influenced Maps
        match hint {
            Some(
                h @ ("Baran" | "Al-Hezmin" | "Drox" | "Veritania" | "The Purifier"
                | "The Constrictor" | "The Eradicator" | "The Enslaver"),
            ) => {
                let k = format!("{} map (tier {tier})", h.to_ascii_lowercase());
                if let Some(m) = lookup_cat(&k, |c| c == "Map") {
                    return Some(m);
                }
                let k16 = format!("{} map (tier 16)", h.to_ascii_lowercase());
                if let Some(m) = lookup_cat(&k16, |c| c == "Map") {
                    return Some(m);
                }
            }
            Some("Shaper Guardian") => {
                if let Some(m) = lookup_cat("shaper guardian map", |c| c == "Map")
                    .or_else(|| lookup_cat(&base_key, |c| c == "Map"))
                {
                    return Some(m);
                }
            }
            _ => {}
        }

        // 8. Exact map name / base match, then generic `Map (Tier N)` fallback
        if let Some(m) = lookup_cat(&name_key, |c| c.contains("Map"))
            .or_else(|| lookup_cat(&base_key, |c| c.contains("Map")))
        {
            return Some(m);
        }
        if let Some(t) = item.map_tier {
            let generic_k = format!("map (tier {t})");
            if let Some(m) = lookup_cat(&generic_k, |c| c == "Map") {
                return Some(m);
            }
        }

        None
    }
}

pub use crate::leagues::{is_private_league, is_private_league_name};
use crate::leagues::{
    current_variation_subrank, detect_current_challenge_name, is_hardcore_league, is_void_league,
    permanent_league_rank,
};

/// Fetches both `poe.ninja` economy state and GGG's official active leagues list
/// (preferring the unified `poewealth.cc/api/economy/v1/leagues` cache with direct upstream fallback)
/// so Trade, Hardcore, SSF, Ruthless, Standard, and outdated classification are all accurate.
pub async fn fetch_league_catalog_with_client(client: &reqwest::Client) -> Result<LeagueCatalog> {
    if let Some(bundle) = crate::http_util::fetch_cached_leagues_bundle(client).await {
        if !bundle.poe1.ninja_economy.is_empty() || !bundle.poe1.official_active.is_empty() {
            let current_challenge = bundle.poe1.current_challenge.or_else(|| {
                detect_current_challenge_name(
                    &bundle.poe1.ninja_economy,
                    &bundle.poe1.official_active,
                )
            });
            return Ok(LeagueCatalog {
                current_challenge,
                official_active: bundle.poe1.official_active,
                ninja_economy: bundle.poe1.ninja_economy,
                ninja_old_economy: bundle.poe1.ninja_old_economy,
            });
        }
    }

    let ninja_fut = async {
        let resp = client
            .get("https://poe.ninja/poe1/api/data/index-state")
            .header("User-Agent", crate::app_info::USER_AGENT)
            .send()
            .await?;
        let root: IndexStateRoot = resp.json().await?;
        Ok::<IndexStateRoot, anyhow::Error>(root)
    };

    let ggg_fut = async {
        let resp = client
            .get("https://api.pathofexile.com/leagues?type=main&compact=1")
            .header("User-Agent", crate::app_info::GGG_USER_AGENT)
            .send()
            .await?;
        let list: Vec<GggLeagueEntry> = resp.json().await?;
        let ids: Vec<String> = list
            .into_iter()
            .map(|e| e.id.trim().to_string())
            .filter(|id| !id.is_empty())
            .collect();
        Ok::<Vec<String>, anyhow::Error>(ids)
    };

    let (ninja_res, ggg_res) = tokio::join!(ninja_fut, ggg_fut);

    let (ninja_economy, ninja_old_economy) = match ninja_res {
        Ok(root) => (
            root.economy_leagues
                .into_iter()
                .map(|l| l.name.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            root.old_economy_leagues
                .into_iter()
                .map(|l| l.name.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        ),
        Err(_) => (Vec::new(), Vec::new()),
    };

    let official_active = ggg_res.unwrap_or_default();

    if ninja_economy.is_empty() && official_active.is_empty() {
        anyhow::bail!("Failed reaching both poe.ninja and Path of Exile leagues API");
    }

    let current_challenge = detect_current_challenge_name(&ninja_economy, &official_active);
    Ok(LeagueCatalog {
        current_challenge,
        official_active,
        ninja_economy,
        ninja_old_economy,
    })
}

/// Builds the full deduplicated list of leagues available to the player, sorted strictly by
/// relevance rather than alphabetically:
/// 1. Current challenge league & all its variations (Trade -> HC -> SSF -> HC SSF -> Ruthless -> Private Leagues -> other active events)
/// 2. Standard & permanent variations (`Standard` -> `Hardcore` -> `Solo Self-Found` -> `Hardcore SSF` -> `Ruthless`...)
/// 3. Outdated / historical / Void leagues (from player's older characters or saved config)
pub fn build_sorted_league_list(
    catalog: &LeagueCatalog,
    player_leagues: &[String],
    selected_league: &str,
) -> Vec<String> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut all: Vec<String> = Vec::new();
    let mut push_unique = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let lc = trimmed.to_ascii_lowercase();
        if seen.insert(lc) {
            all.push(trimmed.to_string());
        }
    };

    for l in &catalog.official_active {
        push_unique(l);
    }
    for l in &catalog.ninja_economy {
        push_unique(l);
    }
    for l in player_leagues {
        push_unique(l);
    }
    push_unique(selected_league);
    drop(push_unique);
    if all.is_empty() {
        all.push("Standard".to_string());
    }

    let cur_lc = catalog
        .current_challenge
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    let official_lc: std::collections::HashSet<String> = catalog
        .official_active
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let player_lc: std::collections::HashSet<String> = player_leagues
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let old_lc: Vec<String> = catalog
        .ninja_old_economy
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let relevance_key = |name: &str| -> (u8, u8, u8, String) {
        let lc = name.trim().to_ascii_lowercase();
        let owned_bias = if player_lc.contains(&lc) { 0u8 } else { 1u8 };

        // Tier 1 check first for permanent leagues so they never collide with challenge matching
        if let Some(perm_rank) = permanent_league_rank(&lc) {
            return (1, perm_rank, owned_bias, lc);
        }

        // Void is always at the bottom of Outdated
        if is_void_league(&lc) {
            return (2, 2, owned_bias, lc);
        }

        // Tier 0 (sub 8): Active Private Leagues (e.g. "Covens of Umbra BROSF (PL87611)")
        // Checked before `current_variation_subrank` so private leagues whose custom name happens
        // to contain the current league word still sort cleanly after official variations.
        if is_private_league_name(name) {
            return (0, 8, owned_bias, lc);
        }

        // Tier 0 (sub 0..=7): Current challenge league & all its official variations
        if let Some(ref cur) = cur_lc {
            if let Some(sub) = current_variation_subrank(&lc, cur) {
                return (0, sub, owned_bias, lc);
            }
        }

        // Tier 0 (sub 9): Other active official non-permanent event leagues from GGG API
        if official_lc.contains(&lc) {
            return (0, 9, owned_bias, lc);
        }

        // Tier 2: Outdated / ended historical leagues (from old characters or oldEconomyLeagues)
        let is_known_old = old_lc
            .iter()
            .any(|o| lc == *o || lc.ends_with(&format!(" {o}")));
        let old_sub = if is_known_old { 0u8 } else { 1u8 };
        (2, old_sub, owned_bias, lc)
    };

    all.sort_by_key(|a| relevance_key(a));
    all
}

/// Resolves the `poe.ninja` economy league to query for pricing any selected league.
/// Trade leagues resolve directly to themselves; SSF, Ruthless, and Private Leagues cleanly
/// map to their corresponding Softcore or Hardcore parent trade league on `poe.ninja`.
pub fn resolve_pricing_league(selected_league: &str, catalog: &LeagueCatalog) -> String {
    let trimmed = selected_league.trim();
    if trimmed.is_empty() {
        return catalog
            .current_challenge
            .clone()
            .unwrap_or_else(|| "Standard".to_string());
    }
    if let Some(exact) = catalog
        .ninja_economy
        .iter()
        .find(|l| l.eq_ignore_ascii_case(trimmed))
    {
        return exact.clone();
    }

    let lc = trimmed.to_ascii_lowercase();
    let hc = is_hardcore_league(&lc);

    // Permanent non-trade variations map to Standard / Hardcore
    if permanent_league_rank(&lc).is_some() || is_void_league(&lc) {
        return if hc {
            "Hardcore".to_string()
        } else {
            "Standard".to_string()
        };
    }

    // Current challenge variations (SSF / HC SSF / Ruthless) & Private Leagues map to current trade league
    if let Some(cur) = &catalog.current_challenge {
        if hc {
            let hc_cur = format!("Hardcore {cur}");
            if let Some(found) = catalog
                .ninja_economy
                .iter()
                .find(|l| l.eq_ignore_ascii_case(&hc_cur))
            {
                return found.clone();
            }
            return hc_cur;
        }
        return cur.clone();
    }

    // Fallback if catalog wasn't loaded yet: strip SSF/Ruthless prefixes heuristically
    if trimmed.eq_ignore_ascii_case("Solo Self-Found")
        || trimmed.eq_ignore_ascii_case("SSF Standard")
        || trimmed.eq_ignore_ascii_case("Ruthless")
        || trimmed.eq_ignore_ascii_case("SSF Ruthless")
    {
        return "Standard".to_string();
    }
    if trimmed.eq_ignore_ascii_case("Hardcore SSF")
        || trimmed.eq_ignore_ascii_case("Hardcore Ruthless")
        || trimmed.eq_ignore_ascii_case("Hardcore SSF Ruthless")
    {
        return "Hardcore".to_string();
    }
    for prefix in [
        "HC SSF R ",
        "HC SSF Ruthless ",
        "Hardcore SSF Ruthless ",
        "HC Ruthless ",
        "Hardcore Ruthless ",
        "HC SSF ",
        "Hardcore SSF ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return format!("Hardcore {}", rest.trim());
        }
    }
    for prefix in ["SSF R ", "SSF Ruthless ", "Ruthless ", "SSF "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    if is_private_league_name(trimmed) {
        return if hc {
            "Hardcore".to_string()
        } else {
            "Standard".to_string()
        };
    }

    trimmed.to_string()
}

/// Shared Unique `poe.ninja` row matcher across Stash (`NormalizedItem`) and Character (`CharacterItem`):
/// matches Mageblood flask count (`2..=4 Flasks`), Voices empty passive count (`1/3/5/7 Passives`),
/// `5L`/`6L` link state, and multi-base Unique `baseType` disambiguation.
pub(crate) fn match_unique_entry_in_rows<'a>(
    uniq_rows: &[&'a PriceEntry],
    is_voices: bool,
    explicit_mods: &[String],
    flask_count_hint: Option<u8>,
    links: u8,
    base_type: &str,
) -> Option<(&'a PriceEntry, Option<String>)> {
    if uniq_rows.is_empty() {
        return None;
    }
    if let Some(flasks) = flask_count_hint {
        let needle = format!("{flasks} Flasks");
        if let Some(&m) = uniq_rows.iter().find(|e| e.variant.contains(&needle)) {
            return Some((m, Some(needle)));
        }
    }
    if is_voices {
        if let Some(passives) = poe_core::item_helpers::extract_voices_passive_count(explicit_mods) {
            let needle = if passives == 1 {
                "1 Passive".to_string()
            } else {
                format!("{passives} Passives")
            };
            let needle_l = needle.to_ascii_lowercase();
            if let Some(&m) = uniq_rows
                .iter()
                .find(|e| e.variant.to_ascii_lowercase().contains(&needle_l))
            {
                return Some((m, Some(needle)));
            }
        }
    }
    let want_6l = links >= 6;
    let want_5l = links == 5;
    let base_key = base_type.trim().to_ascii_lowercase();
    let link_matches: Vec<&'a PriceEntry> = uniq_rows
        .iter()
        .copied()
        .filter(|e| {
            let has_6l = e.variant.contains("6L");
            let has_5l = e.variant.contains("5L");
            if want_6l {
                has_6l
            } else if want_5l {
                has_5l
            } else {
                !has_6l && !has_5l
            }
        })
        .collect();
    let picked = link_matches
        .iter()
        .copied()
        .filter(|e| {
            !base_key.is_empty()
                && !e.variant.is_empty()
                && e.variant.to_ascii_lowercase().contains(&base_key)
        })
        .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        .or_else(|| {
            link_matches
                .iter()
                .copied()
                .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        })
        .or_else(|| {
            uniq_rows
                .iter()
                .copied()
                .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        })?;
    Some((picked, None))
}

/// Shared Imbued Gem row matcher across Stash and Character valuation.
pub(crate) fn match_imbued_gem_entry<'a>(
    candidates: &'a [PriceEntry],
    imbued_lines: &[&str],
) -> Option<&'a PriceEntry> {
    if imbued_lines.is_empty() {
        return None;
    }
    candidates
        .iter()
        .filter(|e| e.category == "ImbuedGem" && !e.variant.is_empty())
        .filter(|e| {
            let v = e.variant.to_ascii_lowercase();
            imbued_lines
                .iter()
                .any(|line| line.to_ascii_lowercase().contains(&v))
        })
        .max_by(|a, b| a.chaos.total_cmp(&b.chaos))
}

/// Shared Skill Gem `poe.ninja` row matcher across Stash and Character valuation:
/// probes exact `level/quality[c]`, downward quality buckets (`23`, `20`), and corrupted-first
/// fallbacks (`1/23c`, `1/20c`, `1c`) before uncorrupted equivalents.
pub(crate) fn match_skill_gem_entry(
    candidates: &[PriceEntry],
    lvl: u8,
    qual: u8,
    corr: bool,
) -> Option<(&PriceEntry, String)> {
    let gem_rows: Vec<&PriceEntry> = candidates
        .iter()
        .filter(|e| e.category == "SkillGem")
        .collect();
    if gem_rows.is_empty() {
        return None;
    }

    let corr_s = if corr { "c" } else { "" };
    let exact_probe = if qual > 0 {
        format!("{lvl}/{qual}{corr_s}")
    } else {
        format!("{lvl}{corr_s}")
    };

    let mut probes: Vec<String> = Vec::with_capacity(12);
    let mut push_probe = |v: String| {
        if !probes.contains(&v) {
            probes.push(v);
        }
    };
    push_probe(exact_probe.clone());
    if qual >= 23 {
        push_probe(format!("{lvl}/23{corr_s}"));
        push_probe(format!("{lvl}/20{corr_s}"));
    } else if qual >= 20 {
        push_probe(format!("{lvl}/20{corr_s}"));
    }
    push_probe(format!("{lvl}{corr_s}"));
    if !corr {
        push_probe(format!("{lvl}"));
    }
    if qual >= 23 {
        if corr {
            push_probe("1/23c".to_string());
            push_probe("1/20c".to_string());
        } else {
            push_probe("1/23".to_string());
        }
        push_probe("1/20".to_string());
    } else if qual >= 20 {
        if corr {
            push_probe("1/20c".to_string());
        }
        push_probe("1/20".to_string());
    }
    if corr {
        push_probe("1c".to_string());
    }
    push_probe("1".to_string());

    let picked = probes
        .iter()
        .find_map(|p| gem_rows.iter().copied().find(|e| e.variant == *p))
        .or_else(|| {
            if corr {
                gem_rows
                    .iter()
                    .copied()
                    .filter(|e| e.variant.ends_with('c'))
                    .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
            } else {
                None
            }
        })
        .or_else(|| {
            gem_rows
                .iter()
                .copied()
                .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        })?;
    Some((picked, exact_probe))
}

/// Matches a Viscera item's rolled `implicit_mods` (or fallback `explicit_mods`) against
/// `poe.ninja`'s `Viscera` rows, supporting single-line, `" / "`-joined multi-line, and
/// multi-implicit bases (e.g. Coven Queen's Crown). Returns `(entry, include_variant_hint)`.
pub fn match_viscera_entry<'a>(
    candidates: &'a [PriceEntry],
    implicit_mods: &[String],
    explicit_mods: &[String],
) -> Option<(&'a PriceEntry, bool)> {
    let visc_rows: Vec<&PriceEntry> = candidates
        .iter()
        .filter(|e| e.category == "Viscera")
        .collect();
    if visc_rows.is_empty() {
        return None;
    }

    let mods: &[String] = if !implicit_mods.is_empty() {
        implicit_mods
    } else {
        explicit_mods
    };

    if !mods.is_empty() {
        let norm_lines: Vec<String> = mods
            .iter()
            .map(|m| normalize_poe_mod_template(m))
            .filter(|s| !s.is_empty())
            .collect();
        let full_norm = norm_lines.join(" / ");

        // 1. Exact full match (covers single-line and `" / "`-joined multi-line Viscera 100%)
        if let Some(exact) = visc_rows
            .iter()
            .find(|e| normalize_poe_mod_template(&e.variant) == full_norm)
        {
            return Some((exact, true));
        }

        // 2. Multi-implicit Viscera (e.g. Coven Queen's Crown): match any individual implicit
        //    line (or contiguous multi-line template) and pick the highest-value rolled mod.
        if let Some(best) = visc_rows
            .iter()
            .filter(|e| {
                let v_norm = normalize_poe_mod_template(&e.variant);
                !v_norm.is_empty()
                    && (norm_lines.iter().any(|l| l == &v_norm)
                        || (v_norm.contains(" / ") && full_norm.contains(&v_norm)))
            })
            .max_by(|a, b| a.chaos.total_cmp(&b.chaos))
        {
            return Some((best, true));
        }
    }

    // 3. Unambiguous single-variant Viscera: expose its poe.ninja mod template even before re-sync.
    if visc_rows.len() == 1 {
        return Some((visc_rows[0], true));
    }

    // 4. Multi-variant Viscera without synced implicit mods yet: conservative floor price.
    visc_rows
        .iter()
        .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
        .map(|e| (*e, false))
}

/// Normalizes a rolled Path of Exile modifier line or `poe.ninja` range template into a canonical
/// `#`-placeholder lowercase form in a single UTF-8 pass (zero intermediate `Vec<char>` or
/// `split_whitespace().collect::<Vec<_>>()` heap allocations).
pub fn normalize_poe_mod_template(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut pending_space = false;
    let mut i = 0usize;

    let consume_number = |start: usize| -> Option<usize> {
        let mut j = start;
        while j < len && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j == start {
            return None;
        }
        if j + 1 < len && bytes[j] == b'.' && bytes[j + 1].is_ascii_digit() {
            j += 1;
            while j < len && bytes[j].is_ascii_digit() {
                j += 1;
            }
        }
        Some(j)
    };
    let skip_ws = |mut idx: usize| -> usize {
        while idx < len {
            let ch = raw[idx..].chars().next().unwrap_or(' ');
            if ch.is_whitespace() {
                idx += ch.len_utf8();
            } else {
                break;
            }
        }
        idx
    };

    while i < len {
        let ch = raw[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            i += ch.len_utf8();
            continue;
        }

        if ch == '(' {
            let j = skip_ws(i + 1);
            if let Some(after_first) = consume_number(j) {
                let k = skip_ws(after_first);
                if k < len {
                    let dash = raw[k..].chars().next().unwrap();
                    if matches!(dash, '-' | '\u{2013}' | '\u{2014}') {
                        let after_dash = skip_ws(k + dash.len_utf8());
                        if let Some(after_second) = consume_number(after_dash) {
                            let m = skip_ws(after_second);
                            if m < len && bytes[m] == b')' {
                                if pending_space {
                                    out.push(' ');
                                    pending_space = false;
                                }
                                out.push('#');
                                i = m + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }

        if let Some(after_num) = consume_number(i) {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push('#');
            i = after_num;
            continue;
        }

        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch.to_ascii_lowercase());
        i += ch.len_utf8();
    }

    out
}

fn friendly_category(raw: &str) -> String {
    match raw {
        "Currency" => "Currency",
        "Fragment" => "Fragment",
        "Fossil" | "Resonator" => "Delve",
        "Essence" => "Essence",
        "DivinationCard" => "Div Card",
        "Scarab" => "Scarab",
        "Oil" => "Blight Oil",
        "DeliriumOrb" => "Delirium",
        "Tattoo" => "Tattoo",
        "Omen" => "Omen",
        "Invitation" => "Invitation",
        "Viscera" => "Viscera",
        "UniqueAccessory" | "UniqueArmour" | "UniqueWeapon" | "UniqueFlask" | "UniqueJewel"
        | "UniqueMap" | "UniqueRelic" | "ForbiddenJewel" => "Unique",
        "SkillGem" | "ImbuedGem" => "Skill Gem",
        "Map" | "BlightedMap" | "BlightRavagedMap" | "ValdoMap" => "Map",
        other => other,
    }
    .to_string()
}

pub fn format_rate_value(val: f64) -> String {
    if !val.is_finite() || val <= 0.0 {
        return "--".to_string();
    }
    if val >= 100.0 {
        format!("{val:.0}")
    } else if val >= 10.0 {
        format!("{val:.1}")
    } else if val >= 1.0 {
        format!("{val:.2}")
    } else if val >= 0.01 {
        format!("{val:.3}")
    } else {
        format!("{val:.4}")
    }
}

fn known_currency_icon_url(lower_name: &str) -> &'static str {
    match lower_name {
        "chaos orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lSZXJvbGxSYXJlIiwic2NhbGUiOjF9XQ/46a2347805/CurrencyRerollRare.png",
        "divine orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lNb2RWYWx1ZXMiLCJzY2FsZSI6MX1d/ec48896769/CurrencyModValues.png",
        "mirror of kalandra" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lEdXBsaWNhdGUiLCJzY2FsZSI6MX1d/8d7fea29d1/CurrencyDuplicate.png",
        "hinekora's lock" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvSGluZWtvcmFzTG9jayIsInNjYWxlIjoxfV0/b188026e7f/HinekorasLock.png",
        "mirror shard" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvTWlycm9yU2hhcmQiLCJzY2FsZSI6MX1d/698183ea2b/MirrorShard.png",
        "fracturing orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvRnJhY3R1cmluZ09yYkNvbWJpbmVkIiwic2NhbGUiOjF9XQ/3fb18e8a5b/FracturingOrbCombined.png",
        "exalted orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lBZGRNb2RUb1JhcmUiLCJzY2FsZSI6MX1d/33f2656aea/CurrencyAddModToRare.png",
        "sacred orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvU2FjcmVkT3JiIiwic2NhbGUiOjF9XQ/0380fd0dba/SacredOrb.png",
        "orb of annulment" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQW5udWxsT3JiIiwic2NhbGUiOjF9XQ/0858a418ac/AnnullOrb.png",
        "awakener's orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvVHJhbnNmZXJPcmIiLCJzY2FsZSI6MX1d/f3b1c1566f/TransferOrb.png",
        "orb of conflict" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ29uZmxpY3RPcmJSYW5rMSIsInNjYWxlIjoxfV0/7e02c990fc/ConflictOrbRank1.png",
        "ancient orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQW5jaWVudE9yYiIsInNjYWxlIjoxfV0/83015d0dc9/AncientOrb.png",
        "vaal orb" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lWYWFsIiwic2NhbGUiOjF9XQ/593fe2e22e/CurrencyVaal.png",
        "orb of alchemy" => "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lVcGdyYWRlVG9SYXJlIiwic2NhbGUiOjF9XQ/0c72cd1d44/CurrencyUpgradeToRare.png",
        _ => "",
    }
}

pub fn format_chaos_or_div(chaos: f64, divine_chaos: f64) -> String {
    let div = divine_chaos.max(1.0);
    if chaos.abs() >= div * 0.95 {
        let d = chaos / div;
        if d.abs() >= 100.0 {
            format!("{d:.0} div")
        } else {
            format!("{d:.2} div")
        }
    } else if chaos.abs() >= 10.0 {
        format!("{chaos:.0}c")
    } else {
        format!("{chaos:.1}c")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_uzaza_mageblood_and_currency_accurately() {
        let mut table = PriceTable {
            divine_chaos: 189.7,
            ..PriceTable::default()
        };
        table.by_name.insert(
            "uzaza's valley".into(),
            vec![PriceEntry {
                name: "Uzaza's Valley".into(),
                category: "UniqueAccessory".into(),
                variant: "Sapphire Ring".into(),
                chaos: 16504.0,
                change_7d_pct: Some(153.2),
                sparkline: vec![0.0, 22.0, 48.0, 91.0, 120.0, 141.0, 153.2],
            }],
        );
        table.by_name.insert(
            "mageblood".into(),
            vec![
                PriceEntry {
                    name: "Mageblood".into(),
                    category: "UniqueAccessory".into(),
                    variant: "5 Flasks, Heavy Belt".into(),
                    chaos: 398370.0,
                    change_7d_pct: Some(11.4),
                    sparkline: vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 11.4],
                },
                PriceEntry {
                    name: "Mageblood".into(),
                    category: "UniqueAccessory".into(),
                    variant: "4 Flasks, Heavy Belt".into(),
                    chaos: 55013.0,
                    change_7d_pct: Some(60.1),
                    sparkline: vec![0.0, 12.0, 25.0, 38.0, 45.0, 52.0, 60.1],
                },
            ],
        );

        let uzaza = NormalizedItem {
            id: "1".into(),
            display_name: "Uzaza's Valley".into(),
            base_type: "Sapphire Ring".into(),
            stack_size: 1,
            frame_type: 3,
            ilvl: 84,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Stash".into(),
            tab_id: String::new(),
            icon: String::new(),
            tooltip: crate::poe_api::ItemTooltipData::default(),
        };
        let m1 = table.price_item(&uzaza).unwrap();
        assert_eq!(m1.unit_chaos, 16504.0);
        assert_eq!(m1.category, "Unique");

        let mb4 = NormalizedItem {
            display_name: "Mageblood".into(),
            base_type: "Heavy Belt".into(),
            flask_count_hint: Some(4),
            ..uzaza
        };
        let m2 = table.price_item(&mb4).unwrap();
        assert_eq!(m2.unit_chaos, 55013.0);
    }

    #[test]
    fn prices_endgame_nightmare_originator_influenced_unique_vaal_temple_and_valdo_maps() {
        let mut table = PriceTable::default();
        let add = |t: &mut PriceTable, name: &str, cat: &str, variant: &str, chaos: f64| {
            t.by_name
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(PriceEntry {
                    name: name.into(),
                    category: cat.into(),
                    variant: variant.into(),
                    chaos,
                    change_7d_pct: Some(0.0),
                    sparkline: vec![0.0; 7],
                });
        };
        add(&mut table, "Nightmare Map", "Map", "T0, Gen-24", 54.0);
        add(
            &mut table,
            "Originator Map (Tier 16)",
            "Map",
            "T0, Gen-24",
            42.0,
        );
        add(
            &mut table,
            "Baran Vaal Temple Map",
            "Map",
            "T0, Atlas",
            85.0,
        );
        add(&mut table, "Vaal Temple Map", "Map", "T0, Atlas", 69.0);
        add(&mut table, "Baran Map (Tier 16)", "Map", "T0, Gen-24", 25.0);
        add(
            &mut table,
            "The Purifier Map (Tier 16)",
            "Map",
            "T0, Gen-24",
            7.0,
        );
        add(&mut table, "Shaper Guardian Map", "Map", "T0, Gen-24", 5.0);
        add(
            &mut table,
            "Blight-ravaged Map (Tier 16)",
            "BlightRavagedMap",
            "T0, Gen-24",
            119.0,
        );
        add(
            &mut table,
            "Doryani's Machinarium",
            "UniqueMap",
            "T0",
            190.3,
        );
        add(&mut table, "Hidden Sanctuary", "ValdoMap", "T0", 52415.0);

        let mk = |display: &str, base: &str, frame: u8, tier: Option<u8>, hint: Option<&str>| {
            NormalizedItem {
                id: "m".into(),
                display_name: display.into(),
                base_type: base.into(),
                stack_size: 1,
                frame_type: frame,
                ilvl: 84,
                corrupted: false,
                identified: true,
                links: 0,
                gem_level: None,
                gem_quality: None,
                map_tier: tier,
                map_hint: hint.map(str::to_string),
                flask_count_hint: None,
                inventory_id: String::new(),
                source_tab: "Maps".into(),
                tab_id: "t".into(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData::default(),
            }
        };

        assert_eq!(
            table
                .price_item(&mk(
                    "Nightmare Map",
                    "Abomination Map",
                    2,
                    Some(17),
                    Some("Nightmare")
                ))
                .unwrap()
                .unit_chaos,
            54.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Originator Map (Tier 16)",
                    "Strand Map",
                    2,
                    Some(16),
                    Some("Originator")
                ))
                .unwrap()
                .unit_chaos,
            42.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Baran Vaal Temple Map",
                    "Vaal Temple Map",
                    2,
                    Some(16),
                    Some("Baran")
                ))
                .unwrap()
                .unit_chaos,
            85.0
        );
        assert_eq!(
            table
                .price_item(&mk("Vaal Temple Map", "Vaal Temple Map", 2, Some(16), None))
                .unwrap()
                .unit_chaos,
            69.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Baran Map (Tier 16)",
                    "Crimson Temple Map",
                    2,
                    Some(16),
                    Some("Baran")
                ))
                .unwrap()
                .unit_chaos,
            25.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "The Purifier Map (Tier 16)",
                    "Dunes Map",
                    2,
                    Some(16),
                    Some("The Purifier")
                ))
                .unwrap()
                .unit_chaos,
            7.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Shaper Guardian Map",
                    "Forge of the Phoenix Map",
                    2,
                    Some(16),
                    Some("Shaper Guardian")
                ))
                .unwrap()
                .unit_chaos,
            5.0
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Blight-ravaged Map (Tier 16)",
                    "Blight-ravaged Map",
                    2,
                    Some(16),
                    Some("Blight-ravaged")
                ))
                .unwrap()
                .unit_chaos,
            119.0
        );
        assert_eq!(
            table
                .price_item(&mk("Doryani's Machinarium", "Maze Map", 3, Some(16), None))
                .unwrap()
                .unit_chaos,
            190.3
        );
        assert_eq!(
            table
                .price_item(&mk(
                    "Hidden Sanctuary",
                    "Sanctuary Map",
                    9,
                    Some(17),
                    Some("Valdo")
                ))
                .unwrap()
                .unit_chaos,
            52415.0
        );
    }

    #[test]
    fn prices_viscera_by_single_multiline_and_coven_queen_implicit_mods() {
        assert_eq!(
            normalize_poe_mod_template("(10-12)% more Maximum Lightning Damage"),
            "#% more maximum lightning damage"
        );
        assert_eq!(
            normalize_poe_mod_template("18% increased Energy Shield from Equipped Body Armour"),
            "#% increased energy shield from equipped body armour"
        );
        assert_eq!(
            normalize_poe_mod_template("-(6-4)% to Fire Resistance"),
            "-#% to fire resistance"
        );
        assert_eq!(
            normalize_poe_mod_template("-5% to Fire Resistance"),
            "-#% to fire resistance"
        );
        assert_eq!(
            normalize_poe_mod_template("Regenerate 1.8% of Life per second"),
            "regenerate #% of life per second"
        );

        let mut table = PriceTable::default();
        let add = |t: &mut PriceTable, name: &str, variant: &str, chaos: f64| {
            t.by_name
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(PriceEntry {
                    name: name.into(),
                    category: "Viscera".into(),
                    variant: variant.into(),
                    chaos,
                    change_7d_pct: Some(5.0),
                    sparkline: vec![0.0; 7],
                });
        };
        add(
            &mut table,
            "Greater Gemling Torso",
            "#% increased Energy Shield from Equipped Body Armour",
            1905.0,
        );
        add(
            &mut table,
            "Greater Gemling Torso",
            "#% increased Evasion Rating from Equipped Body Armour",
            4.0,
        );
        add(
            &mut table,
            "Greater Solar Shield",
            "#% of Cold Damage from Hits taken as Fire Damage / #% of Lightning Damage from Hits taken as Fire Damage",
            85.0,
        );
        add(
            &mut table,
            "Coven Queen's Crown",
            "+# to maximum number of Spectres",
            110_871.0,
        );
        add(
            &mut table,
            "Coven Queen's Crown",
            "#% increased Effect of Chill",
            4.0,
        );
        add(
            &mut table,
            "Lesser Pocked Arm",
            "#% increased Attack Speed",
            2.0,
        );

        let mk = |name: &str, imps: Vec<&str>| NormalizedItem {
            id: "v".into(),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: 1,
            frame_type: 15,
            ilvl: 82,
            corrupted: false,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Viscera".into(),
            tab_id: "v1".into(),
            icon: String::new(),
            tooltip: crate::poe_api::ItemTooltipData {
                implicit_mods: imps.into_iter().map(str::to_string).collect(),
                ..Default::default()
            },
        };

        // Exact ES vs Evasion distinction on Greater Gemling Torso
        let es = table
            .price_item(&mk(
                "Greater Gemling Torso",
                vec!["18% increased Energy Shield from Equipped Body Armour"],
            ))
            .unwrap();
        assert_eq!(es.category, "Viscera");
        assert_eq!(es.unit_chaos, 1905.0);

        let eva = table
            .price_item(&mk(
                "Greater Gemling Torso",
                vec!["16% increased Evasion Rating from Equipped Body Armour"],
            ))
            .unwrap();
        assert_eq!(eva.unit_chaos, 4.0);

        // Multi-line `" / "`-joined Viscera mod
        let solar = table
            .price_item(&mk(
                "Greater Solar Shield",
                vec![
                    "12% of Cold Damage from Hits taken as Fire Damage",
                    "14% of Lightning Damage from Hits taken as Fire Damage",
                ],
            ))
            .unwrap();
        assert_eq!(solar.unit_chaos, 85.0);

        // Multi-implicit Coven Queen's Crown takes highest-value matched mod
        let crown = table
            .price_item(&mk(
                "Coven Queen's Crown",
                vec![
                    "15% increased Effect of Chill",
                    "+1 to maximum number of Spectres",
                ],
            ))
            .unwrap();
        assert_eq!(crown.unit_chaos, 110_871.0);
        assert_eq!(
            crown.variant_hint.as_deref(),
            Some("+# to maximum number of Spectres")
        );

        // Pre-sync single-variant Viscera exposes template hint; multi-variant stays conservative without guessing
        let cached_single = table.price_item(&mk("Lesser Pocked Arm", vec![])).unwrap();
        assert_eq!(cached_single.unit_chaos, 2.0);
        assert_eq!(
            cached_single.variant_hint.as_deref(),
            Some("#% increased Attack Speed")
        );

        let cached_multi = table
            .price_item(&mk("Greater Gemling Torso", vec![]))
            .unwrap();
        assert_eq!(cached_multi.unit_chaos, 4.0);
        assert!(cached_multi.variant_hint.is_none());
    }

    #[test]
    fn prices_skill_gems_accurately_by_quality_without_imbued_gem_pollution() {
        let mut table = PriceTable::default();
        let add = |t: &mut PriceTable, name: &str, cat: &str, variant: &str, chaos: f64| {
            t.by_name
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(PriceEntry {
                    name: name.into(),
                    category: cat.into(),
                    variant: variant.into(),
                    chaos,
                    change_7d_pct: Some(0.0),
                    sparkline: vec![0.0; 7],
                });
        };
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "SkillGem",
            "21/20c",
            1143.0,
        );
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "SkillGem",
            "20/20",
            190.0,
        );
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "SkillGem",
            "20/20c",
            62.7,
        );
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "SkillGem",
            "1/20",
            30.0,
        );
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "SkillGem",
            "1",
            8.0,
        );
        // Huge ImbuedGem entry sharing the same gem name must NOT pollute normal SkillGem pricing!
        add(
            &mut table,
            "Penance Brand of Dissipation",
            "ImbuedGem",
            "Penance",
            2_393_820.0,
        );
        add(
            &mut table,
            "Flame Link",
            "ImbuedGem",
            "Penance",
            2_393_820.0,
        );
        add(&mut table, "Enlighten Support", "SkillGem", "4c", 1330.0);
        add(&mut table, "Enlighten Support", "SkillGem", "3", 190.5);
        add(&mut table, "Enlighten Support", "SkillGem", "1", 14.0);

        let mk_gem = |name: &str, lvl: u8, qual: Option<u8>, corr: bool| NormalizedItem {
            id: "g".into(),
            display_name: name.into(),
            base_type: name.into(),
            stack_size: 1,
            frame_type: 4,
            ilvl: 0,
            corrupted: corr,
            identified: true,
            links: 0,
            gem_level: Some(lvl),
            gem_quality: qual,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Gems".into(),
            tab_id: "g1".into(),
            icon: String::new(),
            tooltip: crate::poe_api::ItemTooltipData::default(),
        };

        // 19/20c falls back cleanly to 1/20 (30c) instead of 1/0 (8c) or 20/20 (190c)
        assert_eq!(
            table
                .price_item(&mk_gem("Penance Brand of Dissipation", 19, Some(20), true))
                .unwrap()
                .unit_chaos,
            30.0
        );
        assert_eq!(
            table
                .price_item(&mk_gem("Penance Brand of Dissipation", 20, Some(20), false))
                .unwrap()
                .unit_chaos,
            190.0
        );
        assert_eq!(
            table
                .price_item(&mk_gem("Penance Brand of Dissipation", 1, None, false))
                .unwrap()
                .unit_chaos,
            8.0
        );
        // Enlighten 3/20 matches "3" (190.5c) rather than dropping to "1" (14c)
        assert_eq!(
            table
                .price_item(&mk_gem("Enlighten Support", 3, Some(20), false))
                .unwrap()
                .unit_chaos,
            190.5
        );
        // Non-imbued Flame Link must NOT pick ImbuedGem (2.39M c)!
        assert!(table
            .price_item(&mk_gem("Flame Link", 1, None, false))
            .is_none());
    }

    #[test]
    fn sorts_all_leagues_by_relevance_and_maps_pricing_league() {
        let catalog = LeagueCatalog {
            current_challenge: Some("Covens".into()),
            official_active: vec![
                "Standard".into(),
                "Hardcore".into(),
                "Solo Self-Found".into(),
                "Hardcore SSF".into(),
                "Ruthless".into(),
                "Hardcore Ruthless".into(),
                "SSF Ruthless".into(),
                "Hardcore SSF Ruthless".into(),
                "Covens".into(),
                "Hardcore Covens".into(),
                "SSF Covens".into(),
                "HC SSF Covens".into(),
                "Ruthless Covens".into(),
                "HC Ruthless Covens".into(),
                "SSF R Covens".into(),
                "HC SSF R Covens".into(),
            ],
            ninja_economy: vec![
                "Covens".into(),
                "Hardcore Covens".into(),
                "Standard".into(),
                "Hardcore".into(),
            ],
            ninja_old_economy: vec![
                "Mirage".into(),
                "Ancestors".into(),
                "Hardcore Mirage".into(),
            ],
        };

        let player_leagues = vec![
            "Void".to_string(),
            "Mirage".to_string(),
            "Covens of Umbra BROSF (PL87611)".to_string(),
            "SSF Covens".to_string(),
            "Standard".to_string(),
        ];

        let sorted = build_sorted_league_list(&catalog, &player_leagues, "SSF Covens");
        let idx = |name: &str| sorted.iter().position(|s| s == name).unwrap();

        // Current league & all variations (including Private League) come strictly before Standard
        assert_eq!(sorted[0], "Covens");
        assert!(idx("Covens") < idx("Hardcore Covens"));
        assert!(idx("Hardcore Covens") < idx("SSF Covens"));
        assert!(idx("SSF Covens") < idx("HC SSF Covens"));
        assert!(idx("HC SSF Covens") < idx("Ruthless Covens"));
        assert!(idx("Ruthless Covens") < idx("HC SSF R Covens"));
        assert!(idx("HC SSF R Covens") < idx("Covens of Umbra BROSF (PL87611)"));
        assert!(idx("Covens of Umbra BROSF (PL87611)") < idx("Standard"));

        // Permanent leagues strictly follow Tier 0 in canonical order
        assert!(idx("Standard") < idx("Hardcore"));
        assert!(idx("Hardcore") < idx("Solo Self-Found"));
        assert!(idx("Solo Self-Found") < idx("Hardcore SSF"));
        assert!(idx("Hardcore SSF") < idx("Ruthless"));
        assert!(idx("Ruthless") < idx("Hardcore SSF Ruthless"));

        // Outdated and Void leagues always appear at the very bottom
        assert!(idx("Hardcore SSF Ruthless") < idx("Mirage"));
        assert!(idx("Mirage") < idx("Void"));

        // Pricing league mapping works seamlessly for SSF, HC SSF, Ruthless, Private, and Permanent
        assert_eq!(resolve_pricing_league("Covens", &catalog), "Covens");
        assert_eq!(resolve_pricing_league("SSF Covens", &catalog), "Covens");
        assert_eq!(
            resolve_pricing_league("HC SSF Covens", &catalog),
            "Hardcore Covens"
        );
        assert_eq!(
            resolve_pricing_league("Covens of Umbra BROSF (PL87611)", &catalog),
            "Covens"
        );
        assert_eq!(
            resolve_pricing_league("Solo Self-Found", &catalog),
            "Standard"
        );
        assert_eq!(resolve_pricing_league("Hardcore SSF", &catalog), "Hardcore");
    }

    #[test]
    fn prices_voices_passives_and_vaal_transfigured_gems_accurately_in_stash() {
        use crate::poe_api::ItemTooltipData;

        let mut table = PriceTable {
            divine_chaos: 190.0,
            ..PriceTable::default()
        };
        table.by_name.insert(
            "voices".into(),
            vec![
                PriceEntry {
                    name: "Voices".into(),
                    category: "UniqueJewel".into(),
                    variant: "1 Passive".into(),
                    chaos: 190_000.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
                PriceEntry {
                    name: "Voices".into(),
                    category: "UniqueJewel".into(),
                    variant: "7 Passives".into(),
                    chaos: 95.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                },
            ],
        );
        table.by_name.insert(
            "cold snap of power".into(),
            vec![PriceEntry {
                name: "Cold Snap of Power".into(),
                category: "SkillGem".into(),
                variant: "20/20".into(),
                chaos: 140.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
        table.by_name.insert(
            "vaal cold snap".into(),
            vec![PriceEntry {
                name: "Vaal Cold Snap".into(),
                category: "SkillGem".into(),
                variant: "20/20c".into(),
                chaos: 3.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );

        let voices_1p = NormalizedItem {
            id: "v1".into(),
            display_name: "Voices".into(),
            base_type: "Large Cluster Jewel".into(),
            stack_size: 1,
            frame_type: 3,
            ilvl: 84,
            corrupted: true,
            identified: true,
            links: 0,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Uniques".into(),
            tab_id: "u1".into(),
            icon: String::new(),
            tooltip: ItemTooltipData {
                explicit_mods: vec![
                    "Adds 3 Jewel Socket Passive Skills".into(),
                    "Adds 1 Small Passive Skill which grants nothing".into(),
                ],
                ..Default::default()
            },
        };
        let pm_v1 = table.price_item(&voices_1p).expect("voices 1p priced");
        assert!((pm_v1.unit_chaos - 190_000.0).abs() < 0.01);

        let vaal_trans_gem = NormalizedItem {
            id: "g1".into(),
            display_name: "Vaal Cold Snap (Cold Snap of Power)".into(),
            base_type: "Vaal Cold Snap".into(),
            stack_size: 1,
            frame_type: 4,
            ilvl: 84,
            corrupted: true,
            identified: true,
            links: 0,
            gem_level: Some(20),
            gem_quality: Some(20),
            map_tier: None,
            map_hint: None,
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Gems".into(),
            tab_id: "g1".into(),
            icon: String::new(),
            tooltip: ItemTooltipData {
                display_title_override: "Cold Snap of Power".into(),
                hybrid_title: "Vaal Cold Snap".into(),
                ..Default::default()
            },
        };
        // Must fall back to `Cold Snap of Power` (140c), NEVER `Vaal Cold Snap` (3c)!
        let pm_gem = table
            .price_item(&vaal_trans_gem)
            .expect("vaal transfigured gem priced");
        assert!((pm_gem.unit_chaos - 140.0).abs() < 0.01);
    }

    #[test]
    fn vendor_tier_ceilings_clamp_wailing_essence_and_oil_wash_trades_while_preserving_top_tier_for_gate(
    ) {
        let raw_json = r#"{
            "currencyOverviews": [
                {
                    "type": "Currency",
                    "lines": [
                        { "name": "Divine Orb", "chaos": 198.7, "graph": [0.0, 2.0, 4.0, 8.0, 12.0, 15.0, 18.0] }
                    ]
                }
            ],
            "itemOverviews": [
                {
                    "type": "Essence",
                    "lines": [
                        { "name": "Deafening Essence of Loathing", "chaos": 10.36, "graph": [10.7, -0.8, 13.9, 3.9, 4.5, 8.7, 25.3] },
                        { "name": "Shrieking Essence of Loathing", "chaos": 2.32, "graph": [-16.5, -29.7, -19.7, -12.4, -10.3, -15.7, -17.5] },
                        { "name": "Screaming Essence of Loathing", "chaos": 0.45, "graph": [44.2, -12.3, 71.1, 106.8, 108.3, 82.0, -3.5] },
                        { "name": "Wailing Essence of Loathing", "chaos": 74275.0, "graph": [null, null, null, null, null, null, 0.0] },
                        { "name": "Deafening Essence of Scorn", "chaos": 55000.0, "graph": [null, null, null, null, null, null, 0.0] },
                        { "name": "Shrieking Essence of Scorn", "chaos": 3.6, "graph": [1.0, 2.0, 1.5, 0.5, -1.0, 0.0, 2.5] }
                    ]
                },
                {
                    "type": "Oil",
                    "lines": [
                        { "name": "Golden Oil", "chaos": 81.0, "graph": [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0] },
                        { "name": "Silver Oil", "chaos": 27.0, "graph": [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0] },
                        { "name": "Amber Oil", "chaos": 39500.0, "graph": [null, null, null, null, null, null, 0.0] },
                        { "name": "Reflective Oil", "chaos": 450.0, "graph": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0] }
                    ]
                }
            ]
        }"#;
        let root: DenseOverviewsRoot = serde_json::from_str(raw_json).unwrap();
        let table = PriceTable::from_dense_root("Covens", root);
        assert_eq!(table.league_graph_horizon(), 7);

        // 1. Wailing Essence of Loathing (74,275c = 373 div) clamped to Screaming (0.45c) / 3 = 0.15c!
        let wailing = &table.by_name["wailing essence of loathing"][0];
        assert!(
            (wailing.chaos - 0.15).abs() < 0.001,
            "Wailing Essence wash-trade must clamp to 1/3 of Screaming (0.15c); got {}",
            wailing.chaos
        );

        // 2. Amber Oil (39,500c) clamped along 3:1 ladder below Silver Oil (27c / 3^(11-2))
        let amber = &table.by_name["amber oil"][0];
        assert!(
            amber.chaos < 1.0,
            "Amber Oil wash-trade must clamp below 1c; got {}",
            amber.chaos
        );
        // Non-ladder Reflective Oil must remain untouched
        assert!((table.by_name["reflective oil"][0].chaos - 450.0).abs() < 0.01);

        // 3. Top-tier Deafening Essence of Scorn (55,000c, 1/7 active days) has no higher vendor tier,
        //    so it remains un-clamped with exact 7-slot `[None, ..., Some(0.0)]` for the Quarantine Check-Gate
        //    AND does NOT falsely inflate Shrieking Essence of Scorn (3.6c)!
        let deaf_scorn = &table.by_name["deafening essence of scorn"][0];
        assert!((deaf_scorn.chaos - 55000.0).abs() < 0.01);
        let slots = table.graph_slots_for_entry(deaf_scorn);
        assert_eq!(slots.len(), 7);
        assert_eq!(slots.iter().filter(|s| s.is_some()).count(), 1);
        assert!((table.by_name["shrieking essence of scorn"][0].chaos - 3.6).abs() < 0.01);
    }

    #[test]
    fn divination_card_currency_turn_in_ceilings_clamp_lucky_connections_without_touching_normal_cards(
    ) {
        let raw_json = r#"{
            "currencyOverviews": [
                {
                    "type": "Currency",
                    "lines": [
                        { "name": "Divine Orb", "chaos": 205.4, "graph": [0.0, 2.0, 4.0, 8.0, 12.0, 15.0, 18.0] },
                        { "name": "Mirror of Kalandra", "chaos": 315000.0, "graph": [5.0, 8.0, 10.0, 12.0, 14.0, 18.0, 22.0] },
                        { "name": "Orb of Fusing", "chaos": 0.28, "graph": [0.0, 0.0, -2.0, -4.0, -5.0, -6.0, -7.0] }
                    ]
                }
            ],
            "itemOverviews": [
                {
                    "type": "DivinationCard",
                    "lines": [
                        { "name": "Lucky Connections", "chaos": 20540.0, "graph": [null, null, null, null, null, null, 0.0] },
                        { "name": "House of Mirrors", "chaos": 35500.0, "graph": [2.0, 4.0, 6.0, 8.0, 10.0, 14.0, 18.0] },
                        { "name": "Emperor's Luck", "chaos": 2.5, "graph": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
                        { "name": "Toxic Tidings", "chaos": 420.0, "graph": [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0] }
                    ]
                }
            ]
        }"#;
        let root: DenseOverviewsRoot = serde_json::from_str(raw_json).unwrap();
        let table = PriceTable::from_dense_root("Covens", root);

        let mk_card = |name: &str, props: &[&str], raw_rewards: &[&str]| -> NormalizedItem {
            NormalizedItem {
                id: format!("uid:{name}"),
                display_name: name.to_string(),
                base_type: name.to_string(),
                stack_size: 5,
                frame_type: 6,
                ilvl: 0,
                corrupted: false,
                identified: true,
                links: 0,
                gem_level: None,
                gem_quality: None,
                map_tier: None,
                map_hint: None,
                flask_count_hint: None,
                inventory_id: "Stash1".to_string(),
                source_tab: "Cards".to_string(),
                tab_id: "cards_tab".to_string(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData {
                    properties: props.iter().map(|s| s.to_string()).collect(),
                    card_reward_raw: raw_rewards.iter().map(|s| s.to_string()).collect(),
                    ..Default::default()
                },
            }
        };

        // 1. Lucky Connections (`5/7`, `20x Orb of Fusing` = `5.6c / 7 = 0.80c`) wash-traded at 100 div (`20,540c`)
        //    must clamp deterministically to `0.80c`!
        let lucky = mk_card(
            "Lucky Connections",
            &["Stack Size: 5/7"],
            &["<currencyitem>{20x Orb of Fusing}"],
        );
        let pm_lucky = table.price_item(&lucky).expect("Lucky Connections priced");
        assert!(
            (pm_lucky.unit_chaos - 0.80).abs() < 0.01,
            "Expected Lucky Connections clamped to 0.80c; got {}",
            pm_lucky.unit_chaos
        );
        let ceil_lucky = table
            .deterministic_item_ceiling_chaos("Lucky Connections", Some(&lucky))
            .expect("deterministic ceiling present");
        assert!(ceil_lucky < 20.0);

        // 2. House of Mirrors (`1/9`, `Mirror of Kalandra` = `35,000c` intrinsic) trading organically at `35,500c` stays untouched!
        let hom = mk_card(
            "House of Mirrors",
            &["Stack Size: 1/9"],
            &["<currencyitem>{Mirror of Kalandra}"],
        );
        let pm_hom = table.price_item(&hom).expect("House of Mirrors priced");
        assert!((pm_hom.unit_chaos - 35500.0).abs() < 0.01);

        // 3. Generic random currency card (`Emperor's Luck`: `5x Currency`) and double-corrupted unique card (`Toxic Tidings`) stay untouched!
        let emp = mk_card(
            "Emperor's Luck",
            &["Stack Size: 5/5"],
            &["<currencyitem>{5x Currency}"],
        );
        assert!(table.divination_card_currency_ceiling(&emp).is_none());
        let toxic = mk_card(
            "Toxic Tidings",
            &["Stack Size: 1/5"],
            &["<uniqueitem>{Dendrobate}", "<corrupted>{Twice Corrupted}"],
        );
        assert!(table.divination_card_currency_ceiling(&toxic).is_none());
    }
}
