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
        if table.schema_v >= 2 && age.num_minutes() <= max_age_mins && table.total_entries > 0 {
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

        let table = Self::from_dense_root(league, root);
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
            total_entries,
        }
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
            flask_count_hint: None,
            inventory_id: "MainInventory".into(),
            source_tab: "Backpack".into(),
            tab_id: String::new(),
            icon: String::new(),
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
}
