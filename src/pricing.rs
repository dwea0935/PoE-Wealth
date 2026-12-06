use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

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
    pub total_entries: usize,
}

#[derive(Debug, Clone)]
pub struct PricedMatch {
    pub unit_chaos: f64,
    pub category: String,
    pub change_7d_pct: Option<f64>,
    pub sparkline: Vec<f32>,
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
}

#[derive(Debug, Deserialize)]
struct IndexLeague {
    name: String,
}

impl Default for PriceTable {
    fn default() -> Self {
        Self {
            schema_v: 2,
            league: "Covens".to_string(),
            fetched_at: Utc::now(),
            divine_chaos: 190.0,
            by_name: HashMap::new(),
            currency_icons: HashMap::new(),
            total_entries: 0,
        }
    }
}

impl PriceTable {
    /// Loads a cached price table from disk if it's younger than `max_age_mins` and has sparklines (`schema_v >= 2`).
    pub fn load_cached(league: &str, max_age_mins: i64) -> Option<Self> {
        let path = price_cache_path(league);
        let raw = std::fs::read_to_string(path).ok()?;
        let table: Self = serde_json::from_str(&raw).ok()?;
        let age = Utc::now().signed_duration_since(table.fetched_at);
        if table.schema_v >= 2
            && !table.currency_icons.is_empty()
            && age.num_minutes() <= max_age_mins
            && table.total_entries > 0
        {
            Some(table)
        } else {
            None
        }
    }

    pub fn save_cache(&self) {
        let path = price_cache_path(&self.league);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(self) {
            let _ = std::fs::write(path, json);
        }
    }

    /// Fetches the entire PoE 1 league economy from `poe.ninja` in ONE single HTTP request!
    pub async fn fetch_live(league: &str) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        let url = format!(
            "https://poe.ninja/poe1/api/economy/current/dense/overviews?league={}&language=en",
            urlencoding::encode(league.trim())
        );
        let resp = client
            .get(&url)
            .header("User-Agent", "poe-wealth/0.1.0")
            .send()
            .await
            .context("Failed reaching poe.ninja")?;
        if !resp.status().is_success() {
            anyhow::bail!("poe.ninja returned HTTP {}", resp.status());
        }
        let root: DenseOverviewsRoot = resp
            .json()
            .await
            .context("Failed parsing poe.ninja dense overviews JSON")?;

        let mut table = Self::from_dense_root(league, root);

        // Enrich currency icon URLs from poe.ninja's Currency exchange overview (1 lightweight call)
        let icon_url = format!(
            "https://poe.ninja/poe1/api/economy/exchange/current/overview?league={}&type=Currency",
            urlencoding::encode(league.trim())
        );
        if let Ok(ic_resp) = client
            .get(&icon_url)
            .header("User-Agent", "poe-wealth/0.1.0")
            .send()
            .await
        {
            if let Ok(val) = ic_resp.json::<serde_json::Value>().await {
                if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
                    for it in items {
                        let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                        let img = it.get("image").and_then(|v| v.as_str()).unwrap_or("").trim();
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
        }

        table.save_cache();
        Ok(table)
    }

    fn from_dense_root(league: &str, root: DenseOverviewsRoot) -> Self {
        let mut by_name: HashMap<String, Vec<PriceEntry>> = HashMap::with_capacity(16_000);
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
                if !chaos.is_finite() || chaos <= 0.0 || line.name.is_empty() {
                    continue;
                }
                if block.kind == "Currency" && line.name == "Divine Orb" && chaos >= 20.0 {
                    divine_chaos = chaos;
                }
                let sparkline: Vec<f32> = line
                    .graph
                    .iter()
                    .filter_map(|v| v.filter(|x| x.is_finite()).map(|x| x as f32))
                    .collect();
                let change_7d_pct = sparkline.last().copied().map(|v| v as f64);
                let key = line.name.to_ascii_lowercase();
                by_name.entry(key).or_default().push(PriceEntry {
                    name: line.name,
                    category: block.kind.clone(),
                    variant: line.variant.unwrap_or_default(),
                    chaos,
                    change_7d_pct,
                    sparkline,
                });
                total_entries += 1;
            }
        }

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

        Self {
            schema_v: 2,
            league: league.to_string(),
            fetched_at: Utc::now(),
            divine_chaos,
            by_name,
            currency_icons: HashMap::new(),
            total_entries,
        }
    }

    /// Returns the chaos value of a named currency (`"Chaos Orb"` = 1.0, `"Divine Orb"` = `divine_chaos`).
    pub fn currency_chaos(&self, name: &str) -> Option<f64> {
        let key = name.trim().to_ascii_lowercase();
        if key == "chaos orb" {
            return Some(1.0);
        }
        if key == "divine orb" {
            return Some(self.divine_chaos.max(20.0));
        }
        let rows = self.by_name.get(&key)?;
        rows.iter()
            .find(|e| e.category == "Currency")
            .or_else(|| rows.first())
            .map(|e| e.chaos)
            .filter(|v| v.is_finite() && *v > 0.0)
    }

    /// Converts 1 unit of `base` currency into `quote` currency (`base_chaos / quote_chaos`).
    pub fn convert_currency(&self, base: &str, quote: &str) -> Option<f64> {
        let b = self.currency_chaos(base)?;
        let q = self.currency_chaos(quote)?;
        if q <= 0.0 {
            return None;
        }
        Some(b / q)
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
        let mut pairs: Vec<(String, f64)> = self
            .by_name
            .values()
            .flatten()
            .filter(|e| e.category == "Currency")
            .map(|e| (e.name.clone(), e.chaos))
            .collect();
        if !pairs.iter().any(|(n, _)| n.eq_ignore_ascii_case("Chaos Orb")) {
            pairs.push(("Chaos Orb".to_string(), 1.0));
        }
        if !pairs.iter().any(|(n, _)| n.eq_ignore_ascii_case("Divine Orb")) {
            pairs.push(("Divine Orb".to_string(), self.divine_chaos));
        }
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut seen = std::collections::HashSet::new();
        pairs
            .into_iter()
            .filter(|(n, _)| seen.insert(n.to_ascii_lowercase()))
            .map(|(n, _)| n)
            .collect()
    }

    /// Resolves the unit chaos value of a normalized PoE item using category, links, gem level/quality,
    /// corruption, map tier, and unique variant hints (such as Mageblood's flask count).
    pub fn price_item(&self, item: &NormalizedItem) -> Option<PricedMatch> {
        let name_key = item.display_name.to_ascii_lowercase();
        if name_key == "chaos orb" {
            return Some(PricedMatch {
                unit_chaos: 1.0,
                category: "Currency".to_string(),
                change_7d_pct: Some(0.0),
                sparkline: vec![0.0; 7],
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

        let base_key = item.base_type.to_ascii_lowercase();

        // Skip generic unpriced Rare / Magic gear unless it's a valued Cluster Jewel / Base / Map / Unique / Currency
        let candidates = self.by_name.get(&name_key).or_else(|| {
            if item.frame_type == 0 || item.frame_type == 4 || item.frame_type == 5 || item.frame_type == 6 {
                self.by_name.get(&base_key)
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
                return Some(PricedMatch {
                    unit_chaos: best.chaos,
                    category: friendly_category(&best.category),
                    change_7d_pct: best.change_7d_pct,
                    sparkline: best.sparkline.clone(),
                });
            }
        }

        // 2. Skill Gems (`frame_type == 4`): match `level/quality[c]` variant cleanly!
        if item.frame_type == 4 {
            let lvl = item.gem_level.unwrap_or(1);
            let qual = item.gem_quality.unwrap_or(0);
            let corr = if item.corrupted { "c" } else { "" };
            let exact_v1 = format!("{lvl}/{qual}{corr}");
            let exact_v2 = format!("{lvl}{corr}");
            let gem_rows: Vec<&PriceEntry> = candidates
                .iter()
                .filter(|e| e.category == "SkillGem" || e.category == "ImbuedGem")
                .collect();
            if !gem_rows.is_empty() {
                let picked = gem_rows
                    .iter()
                    .find(|e| e.variant == exact_v1)
                    .or_else(|| gem_rows.iter().find(|e| e.variant == exact_v2))
                    .or_else(|| {
                        // Fall back to lowest-price matching level or base 1/0 gem to avoid inflating with 21/23c!
                        gem_rows
                            .iter()
                            .filter(|e| e.variant.starts_with(&format!("{lvl}/")) || e.variant == format!("{lvl}"))
                            .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
                    })
                    .or_else(|| {
                        gem_rows
                            .iter()
                            .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
                    });
                if let Some(e) = picked {
                    return Some(PricedMatch {
                        unit_chaos: e.chaos,
                        category: "Skill Gem".to_string(),
                        change_7d_pct: e.change_7d_pct,
                        sparkline: e.sparkline.clone(),
                    });
                }
            }
        }

        // 3. Unique / Relic items (`frame_type == 3 | 9`): match flask count / 5L / 6L / baseType!
        if matches!(item.frame_type, 3 | 9) {
            let uniq_rows: Vec<&PriceEntry> = candidates
                .iter()
                .filter(|e| e.category.starts_with("Unique") || e.category == "ForbiddenJewel")
                .collect();
            if !uniq_rows.is_empty() {
                if let Some(flasks) = item.flask_count_hint {
                    let needle = format!("{flasks} Flasks");
                    if let Some(m) = uniq_rows.iter().find(|e| e.variant.contains(&needle)) {
                        return Some(PricedMatch {
                            unit_chaos: m.chaos,
                            category: friendly_category(&m.category),
                            change_7d_pct: m.change_7d_pct,
                            sparkline: m.sparkline.clone(),
                        });
                    }
                }
                let want_6l = item.links >= 6;
                let want_5l = item.links == 5;
                let picked = uniq_rows
                    .iter()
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
                    // Avoid picking ultra-rare Foulborn/relic outlier variants when base unlinked matches
                    .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
                    .or_else(|| {
                        uniq_rows
                            .iter()
                            .min_by(|a, b| a.chaos.total_cmp(&b.chaos))
                    });
                if let Some(e) = picked {
                    return Some(PricedMatch {
                        unit_chaos: e.chaos,
                        category: friendly_category(&e.category),
                        change_7d_pct: e.change_7d_pct,
                        sparkline: e.sparkline.clone(),
                    });
                }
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
                    });
                }
            }
        }

        // 5. General stackables/league items (Fossils, Resonators, Essences, Oils, Tattoos, Omens, etc.)
        //    Explicitly exclude `BaseType` for random Rare/Magic drops so random rares aren't mispriced!
        let general_rows: Vec<&PriceEntry> = candidates
            .iter()
            .filter(|e| e.category != "BaseType" && e.category != "ClusterJewel")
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
            });
        }

        None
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
            let matched: Vec<&PriceEntry> =
                rows.iter().filter(|e| cat_pred(&e.category)).collect();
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
                h @ ("Baran"
                | "Al-Hezmin"
                | "Drox"
                | "Veritania"
                | "The Purifier"
                | "The Constrictor"
                | "The Eradicator"
                | "The Enslaver"),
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

pub async fn fetch_active_leagues() -> Result<Vec<String>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let resp = client
        .get("https://poe.ninja/poe1/api/data/index-state")
        .header("User-Agent", "poe-wealth/0.1.0")
        .send()
        .await?;
    let root: IndexStateRoot = resp.json().await?;
    let mut leagues: Vec<String> = root.economy_leagues.into_iter().map(|l| l.name).collect();
    if leagues.is_empty() {
        leagues.push("Standard".to_string());
    }
    Ok(leagues)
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
    let div = divine_chaos.max(20.0);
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
        let mut table = PriceTable::default();
        table.divine_chaos = 189.7;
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
        add(&mut table, "Originator Map (Tier 16)", "Map", "T0, Gen-24", 42.0);
        add(&mut table, "Baran Vaal Temple Map", "Map", "T0, Atlas", 85.0);
        add(&mut table, "Vaal Temple Map", "Map", "T0, Atlas", 69.0);
        add(&mut table, "Baran Map (Tier 16)", "Map", "T0, Gen-24", 25.0);
        add(&mut table, "The Purifier Map (Tier 16)", "Map", "T0, Gen-24", 7.0);
        add(&mut table, "Shaper Guardian Map", "Map", "T0, Gen-24", 5.0);
        add(&mut table, "Blight-ravaged Map (Tier 16)", "BlightRavagedMap", "T0, Gen-24", 119.0);
        add(&mut table, "Doryani's Machinarium", "UniqueMap", "T0", 190.3);
        add(&mut table, "Hidden Sanctuary", "ValdoMap", "T0", 52415.0);

        let mk = |display: &str, base: &str, frame: u8, tier: Option<u8>, hint: Option<&str>| NormalizedItem {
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
        };

        assert_eq!(table.price_item(&mk("Nightmare Map", "Abomination Map", 2, Some(17), Some("Nightmare"))).unwrap().unit_chaos, 54.0);
        assert_eq!(table.price_item(&mk("Originator Map (Tier 16)", "Strand Map", 2, Some(16), Some("Originator"))).unwrap().unit_chaos, 42.0);
        assert_eq!(table.price_item(&mk("Baran Vaal Temple Map", "Vaal Temple Map", 2, Some(16), Some("Baran"))).unwrap().unit_chaos, 85.0);
        assert_eq!(table.price_item(&mk("Vaal Temple Map", "Vaal Temple Map", 2, Some(16), None)).unwrap().unit_chaos, 69.0);
        assert_eq!(table.price_item(&mk("Baran Map (Tier 16)", "Crimson Temple Map", 2, Some(16), Some("Baran"))).unwrap().unit_chaos, 25.0);
        assert_eq!(table.price_item(&mk("The Purifier Map (Tier 16)", "Dunes Map", 2, Some(16), Some("The Purifier"))).unwrap().unit_chaos, 7.0);
        assert_eq!(table.price_item(&mk("Shaper Guardian Map", "Forge of the Phoenix Map", 2, Some(16), Some("Shaper Guardian"))).unwrap().unit_chaos, 5.0);
        assert_eq!(table.price_item(&mk("Blight-ravaged Map (Tier 16)", "Blight-ravaged Map", 2, Some(16), Some("Blight-ravaged"))).unwrap().unit_chaos, 119.0);
        assert_eq!(table.price_item(&mk("Doryani's Machinarium", "Maze Map", 3, Some(16), None)).unwrap().unit_chaos, 190.3);
        assert_eq!(table.price_item(&mk("Hidden Sanctuary", "Sanctuary Map", 9, Some(17), Some("Valdo"))).unwrap().unit_chaos, 52415.0);
    }
}
