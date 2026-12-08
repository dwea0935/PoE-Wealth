use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::config::poe2_price_cache_path;
use crate::poe2_api::Poe2LeagueCatalog;

pub const CURRENT_POE2_PRICE_CACHE_SCHEMA_V: u8 = 1;
pub const GGG_TRADE2_STATIC_URL: &str = "https://www.pathofexile.com/api/trade2/data/static";

/// All live public `poe.ninja/poe2` exchange categories paired with their display category label.
pub const POE2_NINJA_EXCHANGE_CATEGORIES: &[(&str, &str)] = &[
    ("Currency", "Currency"),
    ("Fragments", "Fragment"),
    ("Runes", "Rune"),
    ("SoulCores", "Soul Core"),
    ("Essences", "Essence"),
    ("Delirium", "Delirium"),
    ("Breach", "Breach"),
    ("Expedition", "Expedition"),
    ("Ritual", "Ritual"),
    ("UncutGems", "Uncut Gem"),
    ("LineageSupportGems", "Lineage Support"),
    ("Abyss", "Abyss"),
    ("Idols", "Idol"),
    ("Verisium", "Verisium"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2PriceEntry {
    pub name: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub details_id: String,
    #[serde(default)]
    pub api_type: String,
    pub category: String,
    /// Unit value in Divine Orbs (`primaryValue` from `poe.ninja/poe2`).
    pub divine_value: f64,
    /// Unit value in Exalted Orbs (`divine_value * divine_exalted`).
    pub exalted_value: f64,
    /// Daily trade volume denominated in Divine Orbs.
    #[serde(default)]
    pub volume_divine: f64,
    /// 7-day percentage change from `poe.ninja/poe2` sparkline.
    pub change_7d_pct: Option<f64>,
    #[serde(default)]
    pub sparkline: Vec<f32>,
    /// Official PoE 2 CDN icon URL (`https://web.poecdn.com/gen/image/...`).
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2PriceTable {
    #[serde(default)]
    pub schema_v: u8,
    pub league: String,
    pub fetched_at: DateTime<Utc>,
    /// Live `1 Divine Orb = X Exalted Orbs` rate from `poe.ninja/poe2` `core.rates.exalted`.
    pub divine_exalted: f64,
    /// Live `1 Divine Orb = Y Chaos Orbs` rate from `poe.ninja/poe2` `core.rates.chaos`.
    pub divine_chaos: f64,
    /// Lowercased item name -> live price & sparkline row.
    pub by_name: HashMap<String, Poe2PriceEntry>,
    /// Merged official PoE 2 CDN icon catalog (`poe.ninja/poe2` + GGG `trade2/data/static`),
    /// indexed by lowercased item name -> `https://web.poecdn.com/...`.
    #[serde(default)]
    pub icons_by_name: HashMap<String, String>,
    pub total_entries: usize,
    /// Precomputed sorted currency names for fast zero-allocation UI dropdowns.
    #[serde(skip)]
    pub cached_currency_names: Vec<String>,
}

impl Default for Poe2PriceTable {
    fn default() -> Self {
        Self {
            schema_v: CURRENT_POE2_PRICE_CACHE_SCHEMA_V,
            league: "Standard".to_string(),
            fetched_at: DateTime::<Utc>::from_timestamp(0, 0).unwrap_or_else(Utc::now),
            divine_exalted: 0.0,
            divine_chaos: 0.0,
            by_name: HashMap::new(),
            icons_by_name: HashMap::new(),
            total_entries: 0,
            cached_currency_names: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedPoe2Category {
    pub divine_exalted: Option<f64>,
    pub divine_chaos: Option<f64>,
    pub entries: Vec<Poe2PriceEntry>,
    pub icons: Vec<(String, String)>,
}

pub fn normalize_poecdn_url(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.starts_with("https://") || t.starts_with("http://") {
        t.to_string()
    } else if t.starts_with("//") {
        format!("https:{t}")
    } else if t.starts_with('/') {
        format!("https://web.poecdn.com{t}")
    } else {
        format!("https://web.poecdn.com/{t}")
    }
}

/// Maps a PoE 2 league name (including SSF or Private League) to its closest trade economy league.
pub fn resolve_poe2_pricing_league(league: &str, catalog: &Poe2LeagueCatalog) -> String {
    let trimmed = league.trim();
    if trimmed.is_empty() {
        return catalog
            .current_challenge
            .clone()
            .unwrap_or_else(|| "Standard".to_string());
    }
    let lc = trimmed.to_ascii_lowercase();
    if lc == "solo self-found" || lc == "ssf standard" {
        return "Standard".to_string();
    }
    if lc == "hardcore ssf" || lc == "ssf hardcore" || lc == "hc ssf" {
        return "Hardcore".to_string();
    }
    if let Some(rest) = trimmed
        .strip_prefix("SSF ")
        .or_else(|| trimmed.strip_prefix("ssf "))
    {
        if !rest.trim().is_empty() {
            return rest.trim().to_string();
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix("HC SSF ")
        .or_else(|| trimmed.strip_prefix("Hardcore SSF "))
    {
        if !rest.trim().is_empty() {
            return format!("HC {}", rest.trim());
        }
    }
    if trimmed.contains("(PL") {
        return catalog
            .current_challenge
            .clone()
            .unwrap_or_else(|| "Standard".to_string());
    }
    trimmed.to_string()
}

/// Parses one `poe.ninja/poe2/api/economy/exchange/current/overview` JSON payload.
pub fn parse_exchange_overview_json(
    body: &str,
    api_type: &str,
    display_category: &str,
) -> Result<ParsedPoe2Category> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid poe.ninja/poe2 exchange overview JSON")?;

    let mut divine_exalted: Option<f64> = None;
    let mut divine_chaos: Option<f64> = None;
    let mut icons: Vec<(String, String)> = Vec::new();
    let mut item_meta: HashMap<String, (String, String, String)> = HashMap::new();

    if let Some(core) = root.get("core") {
        if let Some(rates) = core.get("rates") {
            if let Some(ex) = rates.get("exalted").and_then(|v| v.as_f64()) {
                if ex.is_finite() && ex > 0.0 {
                    divine_exalted = Some(ex);
                }
            }
            if let Some(ch) = rates.get("chaos").and_then(|v| v.as_f64()) {
                if ch.is_finite() && ch > 0.0 {
                    divine_chaos = Some(ch);
                }
            }
        }
        if let Some(core_items) = core.get("items").and_then(|v| v.as_array()) {
            for it in core_items {
                let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let img = normalize_poecdn_url(
                    it.get("image").and_then(|v| v.as_str()).unwrap_or(""),
                );
                let details_id = it
                    .get("detailsId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !name.is_empty() && !img.is_empty() {
                    icons.push((name.to_string(), img.clone()));
                }
                if !id.is_empty() && !name.is_empty() {
                    item_meta
                        .entry(id.to_string())
                        .or_insert_with(|| (name.to_string(), img, details_id.to_string()));
                }
            }
        }
    }

    if let Some(items_arr) = root.get("items").and_then(|v| v.as_array()) {
        for it in items_arr {
            let id = it.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let img =
                normalize_poecdn_url(it.get("image").and_then(|v| v.as_str()).unwrap_or(""));
            let details_id = it
                .get("detailsId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !name.is_empty() && !img.is_empty() {
                icons.push((name.to_string(), img.clone()));
            }
            if !id.is_empty() && !name.is_empty() {
                item_meta.insert(
                    id.to_string(),
                    (name.to_string(), img, details_id.to_string()),
                );
            }
        }
    }

    let div_ex = divine_exalted.unwrap_or(0.0);
    let mut entries = Vec::new();
    if let Some(lines) = root.get("lines").and_then(|v| v.as_array()) {
        for line in lines {
            let id = line.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() {
                continue;
            }
            let Some((name, icon, details_id)) = item_meta.get(id) else {
                continue;
            };
            let primary = line
                .get("primaryValue")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            let vol = line
                .get("volumePrimaryValue")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            let spark_obj = line.get("sparkline");
            let change_7d_pct = spark_obj
                .and_then(|s| s.get("totalChange"))
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite());
            let sparkline: Vec<f32> = spark_obj
                .and_then(|s| s.get("data"))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| p.as_f64().filter(|x| x.is_finite()).map(|x| x as f32))
                        .collect()
                })
                .unwrap_or_default();

            entries.push(Poe2PriceEntry {
                name: name.clone(),
                id: id.to_string(),
                details_id: details_id.clone(),
                api_type: api_type.to_string(),
                category: display_category.to_string(),
                divine_value: primary,
                exalted_value: if div_ex > 0.0 { primary * div_ex } else { 0.0 },
                volume_divine: vol,
                change_7d_pct,
                sparkline,
                icon: icon.clone(),
            });
        }
    }

    Ok(ParsedPoe2Category {
        divine_exalted,
        divine_chaos,
        entries,
        icons,
    })
}

/// Parses GGG Trade 2 `/api/trade2/data/static` JSON into `(item_name, full_cdn_icon_url)` pairs.
pub fn parse_trade2_static_icons_json(body: &str) -> Result<Vec<(String, String)>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid GGG trade2 static data JSON")?;
    let mut out = Vec::new();
    if let Some(groups) = root.get("result").and_then(|v| v.as_array()) {
        for group in groups {
            if let Some(entries) = group.get("entries").and_then(|v| v.as_array()) {
                for entry in entries {
                    let text = entry
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let img = normalize_poecdn_url(
                        entry.get("image").and_then(|v| v.as_str()).unwrap_or(""),
                    );
                    if !text.is_empty() && !img.is_empty() {
                        out.push((text.to_string(), img));
                    }
                }
            }
        }
    }
    Ok(out)
}

impl Poe2PriceTable {
    fn compute_currency_names(by_name: &HashMap<String, Poe2PriceEntry>) -> Vec<String> {
        let mut pinned = vec![
            "Divine Orb".to_string(),
            "Exalted Orb".to_string(),
            "Chaos Orb".to_string(),
            "Mirror of Kalandra".to_string(),
        ];
        let mut rest: Vec<(f64, String)> = by_name
            .values()
            .filter(|e| {
                e.category.eq_ignore_ascii_case("Currency")
                    && !pinned.iter().any(|p| p.eq_ignore_ascii_case(&e.name))
            })
            .map(|e| (e.divine_value, e.name.clone()))
            .collect();
        rest.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        pinned.extend(rest.into_iter().map(|(_, n)| n));
        pinned
    }

    pub fn finalize(&mut self) {
        // Ensure core reference currencies exist in `by_name` for seamless lookup & search
        if self.divine_exalted > 0.0 {
            let div_icon = self
                .icons_by_name
                .get("divine orb")
                .cloned()
                .unwrap_or_default();
            self.by_name
                .entry("divine orb".to_string())
                .or_insert_with(|| Poe2PriceEntry {
                    name: "Divine Orb".to_string(),
                    id: "divine".to_string(),
                    details_id: "divine-orb".to_string(),
                    api_type: "Currency".to_string(),
                    category: "Currency".to_string(),
                    divine_value: 1.0,
                    exalted_value: self.divine_exalted,
                    volume_divine: 0.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                    icon: div_icon,
                });
            let ex_icon = self
                .icons_by_name
                .get("exalted orb")
                .cloned()
                .unwrap_or_default();
            self.by_name
                .entry("exalted orb".to_string())
                .or_insert_with(|| Poe2PriceEntry {
                    name: "Exalted Orb".to_string(),
                    id: "exalted".to_string(),
                    details_id: "exalted-orb".to_string(),
                    api_type: "Currency".to_string(),
                    category: "Currency".to_string(),
                    divine_value: 1.0 / self.divine_exalted,
                    exalted_value: 1.0,
                    volume_divine: 0.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                    icon: ex_icon,
                });
        }
        if self.divine_chaos > 0.0 {
            let ch_icon = self
                .icons_by_name
                .get("chaos orb")
                .cloned()
                .unwrap_or_default();
            let ex_val = if self.divine_exalted > 0.0 {
                self.divine_exalted / self.divine_chaos
            } else {
                0.0
            };
            self.by_name
                .entry("chaos orb".to_string())
                .or_insert_with(|| Poe2PriceEntry {
                    name: "Chaos Orb".to_string(),
                    id: "chaos".to_string(),
                    details_id: "chaos-orb".to_string(),
                    api_type: "Currency".to_string(),
                    category: "Currency".to_string(),
                    divine_value: 1.0 / self.divine_chaos,
                    exalted_value: ex_val,
                    volume_divine: 0.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                    icon: ch_icon,
                });
        }

        // Backfill exalted_value & icon on every row from merged `icons_by_name`
        for entry in self.by_name.values_mut() {
            if self.divine_exalted > 0.0 && entry.divine_value > 0.0 {
                entry.exalted_value = entry.divine_value * self.divine_exalted;
            }
            if entry.icon.trim().is_empty() {
                if let Some(u) = self.icons_by_name.get(&entry.name.to_ascii_lowercase()) {
                    entry.icon = u.clone();
                }
            }
        }
        self.total_entries = self.by_name.len();
        self.cached_currency_names = Self::compute_currency_names(&self.by_name);
    }

    pub fn load_cached(league: &str, max_age_mins: i64) -> Option<Self> {
        let path = poe2_price_cache_path(league);
        let raw = std::fs::read_to_string(path).ok()?;
        let mut table: Self = serde_json::from_str(&raw).ok()?;
        let age = Utc::now().signed_duration_since(table.fetched_at);
        if table.schema_v >= CURRENT_POE2_PRICE_CACHE_SCHEMA_V
            && age.num_minutes() <= max_age_mins
            && table.total_entries > 0
            && !table.icons_by_name.is_empty()
        {
            table.cached_currency_names = Self::compute_currency_names(&table.by_name);
            Some(table)
        } else {
            None
        }
    }

    pub fn save_cache(&self) {
        let path = poe2_price_cache_path(&self.league);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(self) {
            let _ = std::fs::write(path, json);
        }
    }

    /// Returns the official PoE 2 CDN icon URL for `name` if available.
    pub fn icon_for(&self, name: &str) -> Option<&str> {
        let key = name.trim().to_ascii_lowercase();
        if let Some(u) = self.icons_by_name.get(&key) {
            if !u.trim().is_empty() {
                return Some(u.as_str());
            }
        }
        self.by_name
            .get(&key)
            .map(|e| e.icon.as_str())
            .filter(|s| !s.trim().is_empty())
    }

    /// Returns the unit value of `currency_name` denominated in Divine Orbs.
    pub fn divine_value_of(&self, currency_name: &str) -> Option<f64> {
        let key = currency_name.trim().to_ascii_lowercase();
        if key == "divine orb" || key == "divine" {
            return Some(1.0);
        }
        if key == "exalted orb" || key == "exalted" {
            return (self.divine_exalted > 0.0).then_some(1.0 / self.divine_exalted);
        }
        if key == "chaos orb" || key == "chaos" {
            return (self.divine_chaos > 0.0).then_some(1.0 / self.divine_chaos);
        }
        self.by_name
            .get(&key)
            .map(|e| e.divine_value)
            .filter(|&v| v.is_finite() && v > 0.0)
    }

    /// Computes live conversion rate `1 <base> = X <quote>` using exact Divine-denominated ratios.
    pub fn exchange_rate(&self, base: &str, quote: &str) -> Option<f64> {
        let b = self.divine_value_of(base)?;
        let q = self.divine_value_of(quote)?;
        if q <= 0.0 || !b.is_finite() || !q.is_finite() {
            return None;
        }
        Some(b / q)
    }

    /// Fetches all 14 live `poe.ninja/poe2` exchange categories AND GGG's public Trade 2 static
    /// icon catalog concurrently over a shared HTTP connection pool.
    pub async fn fetch_live_with_client(client: &reqwest::Client, league: &str) -> Result<Self> {
        let enc_league = urlencoding::encode(league.trim());

        let static_fut = async {
            let resp = client
                .get(GGG_TRADE2_STATIC_URL)
                .header("User-Agent", crate::app_info::GGG_USER_AGENT)
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            parse_trade2_static_icons_json(&text).ok()
        };

        let mut cat_handles = Vec::with_capacity(POE2_NINJA_EXCHANGE_CATEGORIES.len());
        for &(api_type, display_cat) in POE2_NINJA_EXCHANGE_CATEGORIES {
            let url = format!(
                "https://poe.ninja/poe2/api/economy/exchange/current/overview?league={enc_league}&type={api_type}"
            );
            let c = client.clone();
            cat_handles.push(tokio::spawn(async move {
                let resp = c
                    .get(&url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let text = resp.text().await.ok()?;
                parse_exchange_overview_json(&text, api_type, display_cat).ok()
            }));
        }

        let static_icons_opt = static_fut.await;
        let mut table = Self {
            schema_v: CURRENT_POE2_PRICE_CACHE_SCHEMA_V,
            league: league.trim().to_string(),
            fetched_at: Utc::now(),
            ..Self::default()
        };

        if let Some(static_icons) = static_icons_opt {
            for (name, url) in static_icons {
                table
                    .icons_by_name
                    .entry(name.to_ascii_lowercase())
                    .or_insert(url);
            }
        }

        for h in cat_handles {
            if let Ok(Some(parsed)) = h.await {
                if let Some(ex) = parsed.divine_exalted {
                    if table.divine_exalted <= 0.0 {
                        table.divine_exalted = ex;
                    }
                }
                if let Some(ch) = parsed.divine_chaos {
                    if table.divine_chaos <= 0.0 {
                        table.divine_chaos = ch;
                    }
                }
                for (name, url) in parsed.icons {
                    table.icons_by_name.insert(name.to_ascii_lowercase(), url);
                }
                for entry in parsed.entries {
                    let key = entry.name.to_ascii_lowercase();
                    table.by_name.entry(key).or_insert(entry);
                }
            }
        }

        table.finalize();
        if table.total_entries > 0 {
            table.save_cache();
        }
        Ok(table)
    }
}

/// Formats a live PoE 2 exchange rate cleanly for the Overview `CURRENCY RATES` card.
pub fn format_poe2_rate(rate: f64) -> String {
    if !rate.is_finite() || rate <= 0.0 {
        return "--".to_string();
    }
    if rate >= 1000.0 {
        format_with_commas(rate.round() as i64)
    } else if rate >= 100.0 {
        format!("{:.0}", rate.round())
    } else if rate >= 10.0 {
        format!("{rate:.1}")
    } else if rate >= 1.0 {
        format!("{rate:.2}")
    } else if rate >= 0.01 {
        format!("{rate:.3}")
    } else {
        format!("{rate:.4}")
    }
}

fn format_with_commas(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    if neg {
        out.push('-');
    }
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_poe2_ninja_currency_rates_sparklines_and_trade2_static_icons() {
        let cur_json = r#"{
            "core": {
                "primary": "divine",
                "secondary": "chaos",
                "rates": {"exalted": 1208.0, "chaos": 6.15},
                "items": [
                    {"id":"divine","name":"Divine Orb","image":"/gen/image/div/Divine.png","detailsId":"divine-orb"},
                    {"id":"exalted","name":"Exalted Orb","image":"/gen/image/ex/Exalted.png","detailsId":"exalted-orb"},
                    {"id":"chaos","name":"Chaos Orb","image":"/gen/image/ch/Chaos.png","detailsId":"chaos-orb"}
                ]
            },
            "items": [
                {"id":"mirror","name":"Mirror of Kalandra","image":"/gen/image/mir/Mirror.png","detailsId":"mirror-of-kalandra"},
                {"id":"alch","name":"Orb of Alchemy","image":"/gen/image/alch/Alch.png","detailsId":"orb-of-alchemy"}
            ],
            "lines": [
                {"id":"mirror","primaryValue":650.0,"volumePrimaryValue":1950.0,"sparkline":{"totalChange":4.2,"data":[0,1.5,4.2]}},
                {"id":"alch","primaryValue":0.001128,"volumePrimaryValue":6.17,"sparkline":{"totalChange":-12.5,"data":[0,-5.0,-12.5]}}
            ]
        }"#;
        let parsed = parse_exchange_overview_json(cur_json, "Currency", "Currency").unwrap();
        assert_eq!(parsed.divine_exalted, Some(1208.0));
        assert_eq!(parsed.divine_chaos, Some(6.15));
        assert_eq!(parsed.entries.len(), 2);

        let static_json = r#"{"result":[
            {"id":"Currency","label":"Currency","entries":[
                {"id":"regal","text":"Regal Orb","image":"/gen/image/reg/Regal.png"}
            ]}
        ]}"#;
        let static_icons = parse_trade2_static_icons_json(static_json).unwrap();
        assert_eq!(
            static_icons,
            vec![(
                "Regal Orb".to_string(),
                "https://web.poecdn.com/gen/image/reg/Regal.png".to_string()
            )]
        );

        let mut table = Poe2PriceTable {
            league: "Standard".to_string(),
            divine_exalted: parsed.divine_exalted.unwrap(),
            divine_chaos: parsed.divine_chaos.unwrap(),
            ..Poe2PriceTable::default()
        };
        for (n, u) in static_icons {
            table.icons_by_name.insert(n.to_ascii_lowercase(), u);
        }
        for (n, u) in parsed.icons {
            table.icons_by_name.insert(n.to_ascii_lowercase(), u);
        }
        for e in parsed.entries {
            table.by_name.insert(e.name.to_ascii_lowercase(), e);
        }
        table.finalize();

        // Exact cross-currency exchange rates
        let div_ex = table.exchange_rate("Divine Orb", "Exalted Orb").unwrap();
        assert!((div_ex - 1208.0).abs() < 0.01);
        let ch_ex = table.exchange_rate("Chaos Orb", "Exalted Orb").unwrap();
        assert!((ch_ex - (1208.0 / 6.15)).abs() < 0.01);
        let mir_div = table
            .exchange_rate("Mirror of Kalandra", "Divine Orb")
            .unwrap();
        assert!((mir_div - 650.0).abs() < 0.01);

        // Merged official PoE 2 CDN icons from both poe.ninja/poe2 and trade2/data/static
        assert_eq!(
            table.icon_for("Divine Orb"),
            Some("https://web.poecdn.com/gen/image/div/Divine.png")
        );
        assert_eq!(
            table.icon_for("Regal Orb"),
            Some("https://web.poecdn.com/gen/image/reg/Regal.png")
        );
        assert_eq!(format_poe2_rate(1208.0), "1,208");
        assert_eq!(format_poe2_rate(196.4), "196");
        assert_eq!(format_poe2_rate(6.15), "6.15");
    }

    #[test]
    fn resolves_ssf_and_private_poe2_leagues_to_pricing_reference() {
        let cat = Poe2LeagueCatalog {
            current_challenge: Some("Dawn of the Hunt".to_string()),
            all_leagues: vec!["Dawn of the Hunt".into(), "Standard".into()],
        };
        assert_eq!(resolve_poe2_pricing_league("Solo Self-Found", &cat), "Standard");
        assert_eq!(resolve_poe2_pricing_league("Hardcore SSF", &cat), "Hardcore");
        assert_eq!(
            resolve_poe2_pricing_league("SSF Dawn of the Hunt", &cat),
            "Dawn of the Hunt"
        );
        assert_eq!(
            resolve_poe2_pricing_league("Eve of Exile (PL88735)", &cat),
            "Dawn of the Hunt"
        );
    }
}
