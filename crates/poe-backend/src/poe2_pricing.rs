use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::config::{poe2_price_cache_path, poe2_static_cache_path};
use crate::poe2_api::{is_private_poe2_league, Poe2LeagueCatalog};

pub const CURRENT_POE2_PRICE_CACHE_SCHEMA_V: u8 = 3;
pub const GGG_TRADE2_STATIC_URL: &str = "https://www.pathofexile.com/api/trade2/data/static";
/// Rejects upstream overflow/sentinel prices (e.g. `poe2scout` emitting `i64::MAX` / `9.22e18`
/// on newly launched leagues with `DivinePrice == 0`).
pub const MAX_SANE_POE2_EXALTED_PRICE: f64 = 1e9;
pub const MAX_SANE_POE2_DIVINE_PRICE: f64 = 1e7;
pub use poe_core::league::POE2SCOUT_API_BASE;

/// All live public `poe2scout` PoE 2 unique categories paired with canonical PoE category names
/// (all starting with `"Unique"` so `canonical_item_class` resolves authentic Unique frame class `3`).
pub const POE2SCOUT_UNIQUE_CATEGORIES: &[(&str, &str)] = &[
    ("accessory", "UniqueAccessory"),
    ("armour", "UniqueArmour"),
    ("weapon", "UniqueWeapon"),
    ("flask", "UniqueFlask"),
    ("jewel", "UniqueJewel"),
    ("map", "UniqueMap"),
    ("sanctum", "UniqueRelic"),
];

pub fn poe2scout_unique_category(api_id: &str) -> Option<&'static str> {
    let lc = api_id.trim().to_ascii_lowercase();
    POE2SCOUT_UNIQUE_CATEGORIES
        .iter()
        .find(|&&(id, _)| id == lc)
        .map(|&(_, cat)| cat)
}

/// All live public `poe.ninja/poe2` exchange categories paired with their display category label.
pub const POE2_NINJA_EXCHANGE_CATEGORIES: &[(&str, &str)] = &[
    ("Currency", "Currency"),
    ("Fragments", "Fragment"),
    ("Forgemarks", "Forgemark"),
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
    ("Vaal", "Vaal"),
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
    /// Item base type for PoE 2 uniques (e.g. `"Utility Belt"`, `"Heavy Belt"`, `"Silk Robe"`).
    #[serde(default)]
    pub base_type: String,
    /// `api.poe2scout.com` numeric `ItemId` for unique price history lookups.
    #[serde(default)]
    pub scout_item_id: Option<u64>,
    /// Active market listing count reported by `poe2scout`.
    #[serde(default)]
    pub listing_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Poe2StaticCatalogItem {
    pub name: String,
    pub category: String,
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
    /// Active `api.poe2scout.com` league backing unique item prices & history.
    #[serde(default)]
    pub scout_league: String,
    /// `1 Divine Orb = X Exalted Orbs` inside `scout_league` for cross-league history scaling.
    #[serde(default)]
    pub scout_divine_exalted: f64,
    /// Lowercased item name -> live price & sparkline row.
    pub by_name: HashMap<String, Poe2PriceEntry>,
    /// Merged official PoE 2 CDN icon catalog (`poe.ninja/poe2` + GGG `trade2/data/static`),
    /// indexed by lowercased item name -> `https://web.poecdn.com/...`.
    #[serde(default)]
    pub icons_by_name: HashMap<String, String>,
    /// Full GGG Trade 2 `/api/trade2/data/static` catalog preserving display names and categories
    /// for both priced and unpriced official PoE 2 currency/socketable/league items.
    #[serde(default)]
    pub static_catalog: Vec<Poe2StaticCatalogItem>,
    /// HTTP `ETag` returned by `poewealth.cc/api/economy/v1/poe2/prices/{slug}` for 0-byte `304` revalidation.
    #[serde(default)]
    pub etag: Option<String>,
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
            scout_league: String::new(),
            scout_divine_exalted: 0.0,
            by_name: HashMap::new(),
            icons_by_name: HashMap::new(),
            static_catalog: Vec::new(),
            etag: None,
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

pub use crate::http_util::normalize_poecdn_url;

/// Maps a PoE 2 league name (including SSF or Private League) to its closest trade economy league.
pub fn resolve_poe2_pricing_league(league: &str, catalog: &Poe2LeagueCatalog) -> String {
    let trimmed = league.trim();
    let active_challenge = catalog
        .current_challenge
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && !is_private_poe2_league(c));
    if trimmed.is_empty() {
        return active_challenge.unwrap_or("Standard").to_string();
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
    if is_private_poe2_league(trimmed) {
        let want_hc = is_poe2_hardcore_league(trimmed);
        if let Some(chal) = active_challenge {
            return if want_hc {
                format!("HC {chal}")
            } else {
                chal.to_string()
            };
        }
        return if want_hc {
            "Hardcore".to_string()
        } else {
            "Standard".to_string()
        };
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
    let mut primary_currency = "divine".to_string();
    let mut rate_divine: Option<f64> = None;
    let mut rate_exalted: Option<f64> = None;
    let mut rate_chaos: Option<f64> = None;
    let mut icons: Vec<(String, String)> = Vec::new();
    let mut item_meta: HashMap<String, (String, String, String)> = HashMap::new();

    if let Some(core) = root.get("core") {
        if let Some(p) = core.get("primary").and_then(|v| v.as_str()).map(str::trim) {
            if !p.is_empty() {
                primary_currency = p.to_ascii_lowercase();
            }
        }
        if let Some(rates) = core.get("rates") {
            let sane_rate = |key: &str| {
                rates
                    .get(key)
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite() && *v > 0.0 && *v < MAX_SANE_POE2_EXALTED_PRICE)
            };
            rate_divine = sane_rate("divine");
            rate_exalted = sane_rate("exalted");
            rate_chaos = sane_rate("chaos");
        }
        match primary_currency.as_str() {
            "exalted" => {
                if let Some(r_div) = rate_divine {
                    divine_exalted = Some(1.0 / r_div);
                    if let Some(r_ch) = rate_chaos {
                        divine_chaos = Some(r_ch / r_div);
                    }
                }
            }
            "chaos" => {
                if let Some(r_div) = rate_divine {
                    divine_chaos = Some(1.0 / r_div);
                    if let Some(r_ex) = rate_exalted {
                        divine_exalted = Some(r_ex / r_div);
                    }
                }
            }
            _ => {
                divine_exalted = rate_exalted;
                divine_chaos = rate_chaos;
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
    let div_ch = divine_chaos.unwrap_or(0.0);
    let max_pv = match primary_currency.as_str() {
        "exalted" | "chaos" => MAX_SANE_POE2_EXALTED_PRICE,
        _ => MAX_SANE_POE2_DIVINE_PRICE,
    };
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
                .filter(|v| v.is_finite() && *v >= 0.0 && *v < max_pv)
                .unwrap_or(0.0);
            let vol = line
                .get("volumePrimaryValue")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            let (divine_value, exalted_value, volume_divine) = match primary_currency.as_str() {
                "exalted" => {
                    let div_v = if div_ex > 0.0 { primary / div_ex } else { 0.0 };
                    let vol_d = if div_ex > 0.0 { vol / div_ex } else { 0.0 };
                    (div_v, primary, vol_d)
                }
                "chaos" => {
                    let div_v = if div_ch > 0.0 { primary / div_ch } else { 0.0 };
                    let ex_v = if let Some(r_ex) = rate_exalted {
                        primary * r_ex
                    } else if div_ex > 0.0 {
                        div_v * div_ex
                    } else {
                        0.0
                    };
                    let vol_d = if div_ch > 0.0 { vol / div_ch } else { 0.0 };
                    (div_v, ex_v, vol_d)
                }
                _ => (primary, if div_ex > 0.0 { primary * div_ex } else { 0.0 }, vol),
            };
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
                divine_value,
                exalted_value,
                volume_divine,
                change_7d_pct,
                sparkline,
                icon: icon.clone(),
                base_type: String::new(),
                scout_item_id: None,
                listing_count: 0,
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

fn map_trade2_static_group_category(group_id: &str, item_name: &str) -> &'static str {
    let low = item_name.to_ascii_lowercase();
    if low.contains("soul core") {
        return "Soul Core";
    }
    if low.starts_with("idol of ") || low.contains(" talisman") {
        return "Idol";
    }
    match group_id.trim() {
        "Currency" => "Currency",
        "Fragments" => "Fragment",
        "Forgemarks" => "Forgemark",
        "Verisium" => "Verisium",
        "Runes" => "Rune",
        "Expedition" => "Expedition",
        "Vaal" => "Vaal",
        "Delirium" => "Delirium",
        "Breach" => "Breach",
        "Ritual" => "Ritual",
        "Abyss" => "Abyss",
        "Essences" => "Essence",
        "UncutGems" => "Uncut Gem",
        "LineageSupportGems" => "Lineage Support",
        "Waystones" => "Waystone",
        _ => "Currency",
    }
}

/// Parses GGG Trade 2 `/api/trade2/data/static` JSON into full catalog entries preserving
/// display names, canonical categories, and official `web.poecdn.com` icon URLs.
pub fn parse_trade2_static_catalog_json(body: &str) -> Result<Vec<Poe2StaticCatalogItem>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid GGG trade2 static data JSON")?;
    let mut out = Vec::new();
    if let Some(groups) = root.get("result").and_then(|v| v.as_array()) {
        for group in groups {
            let group_id = group.get("id").and_then(|v| v.as_str()).unwrap_or("");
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
                        out.push(Poe2StaticCatalogItem {
                            name: text.to_string(),
                            category: map_trade2_static_group_category(group_id, text).to_string(),
                            icon: img,
                        });
                    }
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskPoe2StaticCache {
    fetched_at: DateTime<Utc>,
    #[serde(default)]
    etag: Option<String>,
    items: Vec<Poe2StaticCatalogItem>,
}

/// Loads or refreshes the official PoE 2 Trade 2 static icon catalog with a 24-hour local disk
/// cache and `ETag` revalidation against `poewealth.cc/api/economy/v1/poe2/static` (falling back
/// directly to `www.pathofexile.com/api/trade2/data/static` if the cache endpoint is unreachable).
pub async fn load_or_fetch_poe2_static_catalog(
    client: &reqwest::Client,
) -> Option<Vec<Poe2StaticCatalogItem>> {
    let path = poe2_static_cache_path();
    let disk: Option<DiskPoe2StaticCache> = crate::http_util::read_cache_json_sync(&path);
    if let Some(ref cached) = disk {
        let age_h = Utc::now().signed_duration_since(cached.fetched_at).num_hours();
        if (0..=6).contains(&age_h) && !cached.items.is_empty() {
            return Some(cached.items.clone());
        }
    }

    #[derive(Deserialize)]
    struct Poe2StaticBundleWire {
        #[serde(default)]
        items: Vec<Poe2StaticCatalogItem>,
    }

    let url = format!("{}/poe2/static", poe_core::league::POEWEALTH_ECONOMY_API_BASE);
    let prev_etag = disk.as_ref().and_then(|d| d.etag.as_deref());
    match crate::http_util::get_json_conditional::<Poe2StaticBundleWire>(
        client,
        &url,
        prev_etag,
        std::time::Duration::from_secs(15),
    )
    .await
    {
        Ok(crate::http_util::ConditionalJson::Fresh { value, etag }) if !value.items.is_empty() => {
            let record = DiskPoe2StaticCache {
                fetched_at: Utc::now(),
                etag,
                items: value.items.clone(),
            };
            crate::http_util::write_cache_json_async(path, &record).await;
            return Some(value.items);
        }
        Ok(crate::http_util::ConditionalJson::NotModified) => {
            if let Some(mut cached) = disk {
                cached.fetched_at = Utc::now();
                let items = cached.items.clone();
                crate::http_util::write_cache_json_async(path, &cached).await;
                return Some(items);
            }
        }
        _ => {}
    }

    // Fallback directly to GGG Trade 2 static endpoint
    if let Ok(resp) = client
        .get(GGG_TRADE2_STATIC_URL)
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                if let Ok(items) = parse_trade2_static_catalog_json(&text) {
                    if !items.is_empty() {
                        let record = DiskPoe2StaticCache {
                            fetched_at: Utc::now(),
                            etag: None,
                            items: items.clone(),
                        };
                        crate::http_util::write_cache_json_async(path, &record).await;
                        return Some(items);
                    }
                }
            }
        }
    }

    disk.map(|d| d.items)
}

#[derive(Debug, Clone)]
pub struct Poe2ScoutLeague {
    pub value: String,
    pub is_current: bool,
    pub divine_price: f64,
}

pub fn parse_poe2scout_leagues_json(body: &str) -> Result<Vec<Poe2ScoutLeague>> {
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(body).context("Invalid poe2scout /poe2/Leagues JSON")?;
    let mut out = Vec::with_capacity(arr.len());
    for row in arr {
        let value = row
            .get("Value")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if value.is_empty() {
            continue;
        }
        let is_current = row
            .get("IsCurrent")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let divine_price = row
            .get("DivinePrice")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < MAX_SANE_POE2_EXALTED_PRICE)
            .unwrap_or(0.0);
        out.push(Poe2ScoutLeague {
            value,
            is_current,
            divine_price,
        });
    }
    Ok(out)
}

fn is_poe2_hardcore_league(name: &str) -> bool {
    crate::leagues::is_hardcore_league(&name.trim().to_ascii_lowercase())
}

fn is_poe2_permanent_league(name: &str) -> bool {
    let lc = name.trim().to_ascii_lowercase();
    lc == "standard" || lc == "hardcore"
}

/// Resolves the best `api.poe2scout.com` league for unique item pricing.
/// Named challenge leagues strictly require an exact match so a newly launched league
/// (e.g. `Conquerors of Wraeclast`) never inherits retired-league prices before `poe2scout`
/// adds it. Permanent leagues (`Standard`/`Hardcore`), which `poe2scout` does not index
/// unique categories for, fall back to the active challenge league with matching HC polarity.
pub fn select_poe2scout_unique_league(
    requested: &str,
    leagues: &[Poe2ScoutLeague],
) -> Option<Poe2ScoutLeague> {
    let req = requested.trim();
    if !req.is_empty() && !is_poe2_permanent_league(req) {
        return leagues
            .iter()
            .find(|l| l.value.eq_ignore_ascii_case(req))
            .cloned();
    }
    let want_hc = is_poe2_hardcore_league(req);
    leagues
        .iter()
        .find(|l| {
            l.is_current
                && !is_poe2_permanent_league(&l.value)
                && is_poe2_hardcore_league(&l.value) == want_hc
                && l.divine_price > 0.0
        })
        .or_else(|| {
            leagues.iter().find(|l| {
                !is_poe2_permanent_league(&l.value)
                    && is_poe2_hardcore_league(&l.value) == want_hc
                    && l.divine_price > 0.0
            })
        })
        .or_else(|| {
            leagues
                .iter()
                .find(|l| !is_poe2_permanent_league(&l.value) && l.divine_price > 0.0)
        })
        .or_else(|| leagues.iter().find(|l| l.divine_price > 0.0))
        .cloned()
}

/// Parses one `api.poe2scout.com/poe2/Leagues/{league}/Uniques/ByCategory` response page.
/// Returns `(total_pages, parsed_unique_entries)`.
pub fn parse_poe2scout_uniques_page(
    body: &str,
    category_api_id: &str,
    scout_divine_exalted: f64,
) -> Result<(u32, Vec<Poe2PriceEntry>)> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid poe2scout Uniques/ByCategory JSON")?;
    let total_pages = root
        .get("Pages")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .clamp(1, 20) as u32;
    let display_cat = poe2scout_unique_category(category_api_id).unwrap_or("UniqueAccessory");
    let div_rate = scout_divine_exalted.max(0.0);

    let mut entries = Vec::new();
    let Some(items) = root.get("Items").and_then(|v| v.as_array()) else {
        return Ok((total_pages, entries));
    };

    for item in items {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if name.is_empty() || name.eq_ignore_ascii_case("INCOMPLETE") {
            continue;
        }
        let base_type = item
            .get("Type")
            .and_then(|v| v.as_str())
            .or_else(|| {
                item.get("ItemMetadata")
                    .and_then(|m| m.get("base_type"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("")
            .trim()
            .to_string();
        let icon = normalize_poecdn_url(
            item.get("IconUrl")
                .and_then(|v| v.as_str())
                .or_else(|| {
                    item.get("ItemMetadata")
                        .and_then(|m| m.get("icon"))
                        .and_then(|v| v.as_str())
                })
                .unwrap_or(""),
        );
        let scout_item_id = item.get("ItemId").and_then(|v| v.as_u64());
        let current_ex = item
            .get("CurrentPrice")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < MAX_SANE_POE2_EXALTED_PRICE)
            .unwrap_or(0.0);
        let divine_value = if current_ex > 0.0 && div_rate > 0.0 {
            current_ex / div_rate
        } else {
            0.0
        };
        let listing_count = item
            .get("CurrentQuantity")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;

        // `PriceLogs` arrives newest-first with optional nulls; sort chronologically for sparkline
        let mut logs: Vec<(&str, f64)> = item
            .get("PriceLogs")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let price = p
                            .get("Price")
                            .and_then(|v| v.as_f64())
                            .filter(|v| v.is_finite() && *v > 0.0 && *v < MAX_SANE_POE2_EXALTED_PRICE)?;
                        let ts = p.get("Time").and_then(|v| v.as_str()).unwrap_or("");
                        Some((ts, price))
                    })
                    .collect()
            })
            .unwrap_or_default();
        logs.sort_by(|a, b| a.0.cmp(b.0));

        let (sparkline, change_7d_pct) = if logs.len() >= 2 {
            let first = logs[0].1.max(0.0001);
            let last = logs[logs.len() - 1].1;
            let pts: Vec<f32> = logs
                .iter()
                .map(|(_, p)| (((p - first) / first) * 100.0) as f32)
                .collect();
            (pts, Some(((last - first) / first) * 100.0))
        } else {
            (Vec::new(), None)
        };

        entries.push(Poe2PriceEntry {
            name: name.to_string(),
            id: scout_item_id.map(|id| id.to_string()).unwrap_or_default(),
            details_id: String::new(),
            api_type: format!("poe2scout:{category_api_id}"),
            category: display_cat.to_string(),
            divine_value,
            exalted_value: current_ex,
            volume_divine: 0.0,
            change_7d_pct,
            sparkline,
            icon,
            base_type,
            scout_item_id,
            listing_count,
        });
    }

    Ok((total_pages, entries))
}

/// Parses `/poe2/Leagues/{league}/Items` to backfill any unique items that currently have zero
/// market listings (so 100% of PoE 2 uniques remain searchable for `poe2db.tw` tooltips & goals).
pub fn parse_poe2scout_all_items_uniques(
    body: &str,
    scout_divine_exalted: f64,
) -> Result<Vec<Poe2PriceEntry>> {
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(body).context("Invalid poe2scout /Items JSON")?;
    let div_rate = scout_divine_exalted.max(0.0);
    let mut out = Vec::new();
    for item in arr {
        let cat_api = item
            .get("CategoryApiId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        let Some(display_cat) = poe2scout_unique_category(cat_api) else {
            continue;
        };
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if name.is_empty() || name.eq_ignore_ascii_case("INCOMPLETE") {
            continue;
        }
        let base_type = item
            .get("Type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let icon = normalize_poecdn_url(
            item.get("IconUrl")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        );
        let scout_item_id = item.get("ItemId").and_then(|v| v.as_u64());
        let current_ex = item
            .get("CurrentPrice")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0 && *v < MAX_SANE_POE2_EXALTED_PRICE)
            .unwrap_or(0.0);
        let divine_value = if current_ex > 0.0 && div_rate > 0.0 {
            current_ex / div_rate
        } else {
            0.0
        };
        out.push(Poe2PriceEntry {
            name: name.to_string(),
            id: scout_item_id.map(|id| id.to_string()).unwrap_or_default(),
            details_id: String::new(),
            api_type: format!("poe2scout:{cat_api}"),
            category: display_cat.to_string(),
            divine_value,
            exalted_value: current_ex,
            volume_divine: 0.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
            icon,
            base_type,
            scout_item_id,
            listing_count: 0,
        });
    }
    Ok(out)
}

async fn fetch_poe2scout_uniques(
    client: &reqwest::Client,
    requested_league: &str,
) -> Option<(Poe2ScoutLeague, Vec<Poe2PriceEntry>)> {
    let leagues_url = format!("{POE2SCOUT_API_BASE}/poe2/Leagues");
    let resp = client
        .get(&leagues_url)
        .header("User-Agent", crate::app_info::USER_AGENT)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let leagues_text = resp.text().await.ok()?;
    let leagues = parse_poe2scout_leagues_json(&leagues_text).ok()?;
    let chosen = select_poe2scout_unique_league(requested_league, &leagues)?;

    let enc_league = urlencoding::encode(&chosen.value);
    let scout_div = chosen.divine_price;

    // Fetch all 7 unique categories (with automatic multi-page support) + full `/Items` backfill concurrently
    let mut cat_handles = Vec::with_capacity(POE2SCOUT_UNIQUE_CATEGORIES.len());
    for &(cat_api, _) in POE2SCOUT_UNIQUE_CATEGORIES {
        let c = client.clone();
        let enc_lg = enc_league.to_string();
        cat_handles.push(tokio::spawn(async move {
            let mut cat_entries = Vec::new();
            let mut page: u32 = 1;
            loop {
                let url = format!(
                    "{POE2SCOUT_API_BASE}/poe2/Leagues/{enc_lg}/Uniques/ByCategory?category={cat_api}&page={page}&perPage=250&referenceCurrency=exalted"
                );
                let Ok(r) = c
                    .get(&url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .timeout(std::time::Duration::from_secs(15))
                    .send()
                    .await
                else {
                    break;
                };
                if !r.status().is_success() {
                    break;
                }
                let Ok(txt) = r.text().await else {
                    break;
                };
                let Ok((total_pages, batch)) = parse_poe2scout_uniques_page(&txt, cat_api, scout_div)
                else {
                    break;
                };
                let batch_empty = batch.is_empty();
                cat_entries.extend(batch);
                if page >= total_pages || batch_empty {
                    break;
                }
                page += 1;
            }
            cat_entries
        }));
    }

    let items_backfill_fut = {
        let c = client.clone();
        let url = format!("{POE2SCOUT_API_BASE}/poe2/Leagues/{enc_league}/Items");
        async move {
            let r = c
                .get(&url)
                .header("User-Agent", crate::app_info::USER_AGENT)
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await
                .ok()?;
            if !r.status().is_success() {
                return None;
            }
            let txt = r.text().await.ok()?;
            parse_poe2scout_all_items_uniques(&txt, scout_div).ok()
        }
    };

    let backfill_opt = items_backfill_fut.await;
    let mut merged: HashMap<String, Poe2PriceEntry> = HashMap::new();
    for h in cat_handles {
        if let Ok(batch) = h.await {
            for e in batch {
                let k = e.name.to_ascii_lowercase();
                merged.entry(k).or_insert(e);
            }
        }
    }
    if let Some(backfill) = backfill_opt {
        for e in backfill {
            let k = e.name.to_ascii_lowercase();
            merged.entry(k).or_insert(e);
        }
    }
    Some((chosen, merged.into_values().collect()))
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
                    base_type: String::new(),
                    scout_item_id: None,
                    listing_count: 0,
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
                    base_type: String::new(),
                    scout_item_id: None,
                    listing_count: 0,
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
                    base_type: String::new(),
                    scout_item_id: None,
                    listing_count: 0,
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
        let mut table: Self = crate::http_util::read_cache_json_sync(&poe2_price_cache_path(league))?;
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

    pub fn load_any_cached(league: &str) -> Option<Self> {
        let mut table: Self =
            crate::http_util::read_cache_json_sync(&poe2_price_cache_path(league))?;
        if table.schema_v >= CURRENT_POE2_PRICE_CACHE_SCHEMA_V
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
        crate::http_util::write_cache_json_sync(&poe2_price_cache_path(&self.league), self);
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

    /// Computes live conversion rate `X <pay_currency> -> 1 <target_currency>`
    /// (`divine_value(target) / divine_value(pay)`).
    pub fn exchange_rate(&self, pay_currency: &str, target_currency: &str) -> Option<f64> {
        let pay = self.divine_value_of(pay_currency)?;
        let target = self.divine_value_of(target_currency)?;
        if pay <= 0.0 || !pay.is_finite() || !target.is_finite() {
            return None;
        }
        Some(target / pay)
    }

    /// Fetches PoE 2 prices preferring the pre-compressed `poewealth.cc/api/economy/v1/poe2/prices/{slug}`
    /// bundle (1 request with `If-None-Match` `304` revalidation instead of 24+ upstream calls),
    /// paired with a 24h-cached Trade 2 static icon catalog, falling back to direct `poe.ninja/poe2`
    /// + `poe2scout` if the cache endpoint does not carry the requested league or is unreachable.
    pub async fn refresh_live_with_client(
        client: &reqwest::Client,
        league: &str,
        prev_cached: Option<&Self>,
    ) -> Result<Self> {
        if let Some(min_ver) = crate::http_util::economy_upgrade_required() {
            return Err(crate::http_util::economy_upgrade_required_error(&min_ver));
        }
        #[derive(Deserialize)]
        struct Poe2EconomyBundleWire {
            #[serde(default)]
            league: String,
            #[serde(default)]
            divine_exalted: f64,
            #[serde(default)]
            divine_chaos: f64,
            #[serde(default)]
            scout_league: String,
            #[serde(default)]
            scout_divine_exalted: f64,
            #[serde(default)]
            entries: Vec<Poe2PriceEntry>,
            #[serde(default)]
            icons_by_name: HashMap<String, String>,
        }

        let slug = poe_core::league::league_slug(league);
        if !slug.is_empty() && !is_private_poe2_league(league) {
            let url = format!(
                "{}/poe2/prices/{slug}",
                poe_core::league::POEWEALTH_ECONOMY_API_BASE
            );
            let prev_etag = prev_cached
                .filter(|t| t.league.eq_ignore_ascii_case(league))
                .and_then(|t| t.etag.as_deref());
            match crate::http_util::get_json_conditional::<Poe2EconomyBundleWire>(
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
                        if refreshed.static_catalog.is_empty() {
                            if let Some(static_cat) = load_or_fetch_poe2_static_catalog(client).await {
                                for item in &static_cat {
                                    refreshed
                                        .icons_by_name
                                        .entry(item.name.to_ascii_lowercase())
                                        .or_insert_with(|| item.icon.clone());
                                }
                                refreshed.static_catalog = static_cat;
                                refreshed.finalize();
                            }
                        }
                        refreshed.save_cache();
                        return Ok(refreshed);
                    }
                }
                Ok(crate::http_util::ConditionalJson::Fresh { value, etag }) => {
                    if !value.entries.is_empty() {
                        let static_cat = load_or_fetch_poe2_static_catalog(client)
                            .await
                            .unwrap_or_default();
                        let mut table = Self {
                            schema_v: CURRENT_POE2_PRICE_CACHE_SCHEMA_V,
                            league: if value.league.trim().is_empty() {
                                league.trim().to_string()
                            } else {
                                value.league.trim().to_string()
                            },
                            fetched_at: Utc::now(),
                            divine_exalted: value.divine_exalted,
                            divine_chaos: value.divine_chaos,
                            scout_league: value.scout_league,
                            scout_divine_exalted: value.scout_divine_exalted,
                            icons_by_name: value.icons_by_name,
                            etag,
                            ..Self::default()
                        };
                        for item in &static_cat {
                            table
                                .icons_by_name
                                .entry(item.name.to_ascii_lowercase())
                                .or_insert_with(|| item.icon.clone());
                        }
                        table.static_catalog = static_cat;
                        for entry in value.entries {
                            let key = entry.name.to_ascii_lowercase();
                            if !entry.icon.trim().is_empty() {
                                table
                                    .icons_by_name
                                    .entry(key.clone())
                                    .or_insert_with(|| entry.icon.clone());
                            }
                            table.by_name.entry(key).or_insert(entry);
                        }
                        table.finalize();
                        if table.total_entries > 0 {
                            table.save_cache();
                            return Ok(table);
                        }
                    }
                }
                Ok(crate::http_util::ConditionalJson::UpgradeRequired { min_version }) => {
                    return Err(crate::http_util::economy_upgrade_required_error(
                        min_version.as_deref().unwrap_or("latest"),
                    ));
                }
                Err(_) => {
                    // Fall through cleanly to direct upstream fallback.
                }
            }
        }

        Self::fetch_live_direct_with_client(client, league).await
    }

    pub async fn fetch_live_with_client(client: &reqwest::Client, league: &str) -> Result<Self> {
        let disk_prev = Self::load_any_cached(league);
        Self::refresh_live_with_client(client, league, disk_prev.as_ref()).await
    }

    /// Direct upstream fallback: fetches all 14 live `poe.ninja/poe2` exchange categories,
    /// `poe2scout` uniques, and the 24h-cached Trade 2 static catalog.
    async fn fetch_live_direct_with_client(client: &reqwest::Client, league: &str) -> Result<Self> {
        let enc_league = urlencoding::encode(league.trim());

        let static_fut = load_or_fetch_poe2_static_catalog(client);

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

        let scout_fut = fetch_poe2scout_uniques(client, league);

        let (static_icons_opt, scout_opt) = tokio::join!(static_fut, scout_fut);
        let mut table = Self {
            schema_v: CURRENT_POE2_PRICE_CACHE_SCHEMA_V,
            league: league.trim().to_string(),
            fetched_at: Utc::now(),
            ..Self::default()
        };

        if let Some(static_catalog) = static_icons_opt {
            for item in &static_catalog {
                table
                    .icons_by_name
                    .entry(item.name.to_ascii_lowercase())
                    .or_insert_with(|| item.icon.clone());
            }
            table.static_catalog = static_catalog;
        }

        let mut ninja_entry_count = 0usize;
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
                    ninja_entry_count += 1;
                    let key = entry.name.to_ascii_lowercase();
                    table.by_name.entry(key).or_insert(entry);
                }
            }
        }

        if ninja_entry_count == 0 && !is_poe2_permanent_league(league) {
            anyhow::bail!("poe.ninja/poe2 has no exchange economy for league {league}");
        }

        if let Some((scout_league, scout_uniques)) = scout_opt {
            table.scout_league = scout_league.value;
            table.scout_divine_exalted = scout_league.divine_price;
            if table.divine_exalted <= 0.0 && scout_league.divine_price > 0.0 {
                table.divine_exalted = scout_league.divine_price;
            }
            for entry in scout_uniques {
                let key = entry.name.to_ascii_lowercase();
                if !entry.icon.trim().is_empty() {
                    table
                        .icons_by_name
                        .entry(key.clone())
                        .or_insert_with(|| entry.icon.clone());
                }
                table.by_name.entry(key).or_insert(entry);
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
            ]},
            {"id":"Vaal","label":"Vaal","entries":[
                {"id":"sc","text":"Soul Core of Citaqualotl","image":"/gen/image/sc/Cita.png"}
            ]},
            {"id":"Ritual","label":"Ritual","entries":[
                {"id":"ps","text":"Petition Splinter","image":"/gen/image/ps/Pet.png"}
            ]}
        ]}"#;
        let static_catalog = parse_trade2_static_catalog_json(static_json).unwrap();
        assert_eq!(static_catalog.len(), 3);
        assert_eq!(static_catalog[0].category, "Currency");
        assert_eq!(static_catalog[1].category, "Soul Core");
        assert_eq!(static_catalog[2].category, "Ritual");
        assert_eq!(static_catalog[0].name, "Regal Orb");
        assert_eq!(
            static_catalog[0].icon,
            "https://web.poecdn.com/gen/image/reg/Regal.png"
        );

        let mut table = Poe2PriceTable {
            league: "Standard".to_string(),
            divine_exalted: parsed.divine_exalted.unwrap(),
            divine_chaos: parsed.divine_chaos.unwrap(),
            ..Poe2PriceTable::default()
        };
        for item in &static_catalog {
            table
                .icons_by_name
                .insert(item.name.to_ascii_lowercase(), item.icon.clone());
        }
        table.static_catalog = static_catalog;
        for (n, u) in parsed.icons {
            table.icons_by_name.insert(n.to_ascii_lowercase(), u);
        }
        for e in parsed.entries {
            table.by_name.insert(e.name.to_ascii_lowercase(), e);
        }
        table.finalize();

        // Exact left-to-right cross-currency exchange rates (`X pay -> 1 target`)
        let ex_to_div = table.exchange_rate("Exalted Orb", "Divine Orb").unwrap();
        assert!((ex_to_div - 1208.0).abs() < 0.01);
        let ex_to_ch = table.exchange_rate("Exalted Orb", "Chaos Orb").unwrap();
        assert!((ex_to_ch - (1208.0 / 6.15)).abs() < 0.01);
        let div_to_mir = table
            .exchange_rate("Divine Orb", "Mirror of Kalandra")
            .unwrap();
        assert!((div_to_mir - 650.0).abs() < 0.01);
        let div_to_ex = table.exchange_rate("Divine Orb", "Exalted Orb").unwrap();
        assert!((div_to_ex - (1.0 / 1208.0)).abs() < 0.0001);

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

    #[test]
    fn parses_poe2scout_leagues_uniques_sparklines_and_normalizes_standard_divine_prices() {
        let leagues_json = r#"[
            {"Value": "Forbidden Rites", "IsCurrent": true, "DivinePrice": 292.7},
            {"Value": "HC Forbidden Rites", "IsCurrent": true, "DivinePrice": 222.0},
            {"Value": "Standard", "IsCurrent": false, "DivinePrice": 1420.5},
            {"Value": "Hardcore", "IsCurrent": false, "DivinePrice": 300.0}
        ]"#;
        let leagues = parse_poe2scout_leagues_json(leagues_json).unwrap();
        let std_choice = select_poe2scout_unique_league("Standard", &leagues).unwrap();
        assert_eq!(std_choice.value, "Forbidden Rites");
        let hc_choice = select_poe2scout_unique_league("Hardcore", &leagues).unwrap();
        assert_eq!(hc_choice.value, "HC Forbidden Rites");
        assert!(select_poe2scout_unique_league("Conquerors of Wraeclast", &leagues).is_none());

        let uniques_json = r#"{
            "CurrentPage": 1,
            "Pages": 1,
            "Total": 2,
            "Items": [
                {
                    "ItemId": 14035,
                    "IconUrl": "https://web.poecdn.com/gen/image/poe2/Mageblood.png",
                    "Name": "Mageblood",
                    "Type": "Utility Belt",
                    "CategoryApiId": "accessory",
                    "CurrentPrice": 81956.0,
                    "CurrentQuantity": 4537,
                    "PriceLogs": [
                        null,
                        {"Price": 81956.0, "Time": "2026-12-07T00:00:00Z", "Quantity": 4537},
                        {"Price": 74505.45, "Time": "2026-12-05T00:00:00Z", "Quantity": 4845}
                    ]
                },
                {
                    "ItemId": 22,
                    "IconUrl": "https://web.poecdn.com/gen/image/poe2/Headhunter.png",
                    "Name": "Headhunter",
                    "Type": "Heavy Belt",
                    "CategoryApiId": "accessory",
                    "CurrentPrice": 14635.0,
                    "CurrentQuantity": 1124,
                    "PriceLogs": []
                }
            ]
        }"#;
        let (pages, uniques) =
            parse_poe2scout_uniques_page(uniques_json, "accessory", std_choice.divine_price)
                .unwrap();
        assert_eq!(pages, 1);
        assert_eq!(uniques.len(), 2);

        let mut table = Poe2PriceTable {
            league: "Standard".to_string(),
            divine_exalted: 1208.0,
            scout_league: std_choice.value,
            scout_divine_exalted: std_choice.divine_price,
            ..Poe2PriceTable::default()
        };
        for u in uniques {
            table.by_name.insert(u.name.to_ascii_lowercase(), u);
        }
        table.finalize();

        let mb = table.by_name.get("mageblood").unwrap();
        assert_eq!(mb.category, "UniqueAccessory");
        assert_eq!(mb.base_type, "Utility Belt");
        assert_eq!(mb.scout_item_id, Some(14035));
        assert_eq!(mb.listing_count, 4537);
        assert!((mb.divine_value - 280.0).abs() < 0.1);
        assert!((mb.exalted_value - (280.0 * 1208.0)).abs() < 150.0);
        assert!((mb.change_7d_pct.unwrap() - 10.0).abs() < 0.2);

        let hh = table.by_name.get("headhunter").unwrap();
        assert_eq!(hh.base_type, "Heavy Belt");
        assert_eq!(hh.scout_item_id, Some(22));
        assert!((hh.divine_value - 50.0).abs() < 0.1);
    }

    #[test]
    fn resolve_poe2_pricing_league_maps_private_leagues_safely_and_skips_incomplete_unique() {
        let empty_cat = Poe2LeagueCatalog {
            current_challenge: None,
            all_leagues: vec!["Standard".into(), "Hardcore".into()],
        };
        assert_eq!(
            resolve_poe2_pricing_league(
                "PoEasy Eve of Exile Full Release (PL88735)",
                &empty_cat
            ),
            "Standard"
        );
        assert_eq!(
            resolve_poe2_pricing_league("HC Community Event (PL99999)", &empty_cat),
            "Hardcore"
        );
        // Even if a private league somehow lingered in current_challenge, never return it
        let tainted_cat = Poe2LeagueCatalog {
            current_challenge: Some("PoEasy Eve of Exile Full Release (PL88735)".into()),
            all_leagues: vec!["Standard".into()],
        };
        assert_eq!(
            resolve_poe2_pricing_league(
                "PoEasy Eve of Exile Full Release (PL88735)",
                &tainted_cat
            ),
            "Standard"
        );
        let live_cat = Poe2LeagueCatalog {
            current_challenge: Some("Forbidden Rites".into()),
            all_leagues: vec!["Forbidden Rites".into(), "Standard".into()],
        };
        assert_eq!(
            resolve_poe2_pricing_league(
                "PoEasy Eve of Exile Full Release (PL88735)",
                &live_cat
            ),
            "Forbidden Rites"
        );
        assert_eq!(
            resolve_poe2_pricing_league("HC Community Event (PL99999)", &live_cat),
            "HC Forbidden Rites"
        );

        let incomplete_json = r#"{
            "CurrentPage": 1,
            "Pages": 1,
            "Items": [
                {"ItemId": 243, "Name": "INCOMPLETE", "Type": "Slender Flail", "CategoryApiId": "weapon", "CurrentPrice": 367528.0},
                {"ItemId": 14035, "Name": "Mageblood", "Type": "Utility Belt", "CategoryApiId": "accessory", "CurrentPrice": 81956.0}
            ]
        }"#;
        let (_, items) = parse_poe2scout_uniques_page(incomplete_json, "weapon", 292.7).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "Mageblood");
    }
}
