//! Live GGG Trade API HTTP client, single-flight disk-cached dictionaries (`AsyncDiskCache`),
//! and pure Trade query builder (`TradeQuerySpec`).

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::app_info::{GGG_USER_AGENT, USER_AGENT};
use crate::config::{trade_items_cache_path, trade_stats_cache_path, unique_rolls_cache_path};
use crate::http_util::{trade_get_json, trade_post_json, write_cache_json_async, AsyncDiskCache};
use crate::json_ext::JsonObjExt;
use crate::poe_api::CharacterItem;
use crate::pricing::PriceTable;
use crate::rate_limit::GggRateLimiter;

use super::character_estimator::{
    compute_robust_trade_median, gem_canonical_name, gem_is_imbued, trade_currency_to_chaos,
};
use super::models::{
    CheckableQueryMod, PropertyFilterTarget, QueryModKind, TradeEstimateOutcome,
    UniqueEstimateSource,
};
use super::split_viscera_trade_type;
use super::stats_index::{
    parse_unique_mod_range, CachedStatsFile, CachedUniqueRollsFile, TradeStatGroup,
    TradeStatsIndex, UniqueModRange, UniqueRollIndex,
};
use super::unique_rules::{is_viscera_item, trade_category_for_item};
use super::{
    FLASK_INCR_EFFECT_STAT_ID, STATS_CACHE_TTL_HOURS, TRADE_BASE_URL, UNIQUE_ROLLS_CACHE_TTL_HOURS,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TradeGemItemsCache {
    fetched_at: DateTime<Utc>,
    /// Lowercase gem text -> `(type_option, optional_discriminator)`.
    gems: HashMap<String, (String, Option<String>)>,
}

type GemItemsLookupMap = HashMap<String, (String, Option<String>)>;

/// Parses GGG `/api/trade/data/items` (`id == "gem"`) into a lowercase display-name lookup map.
pub(super) fn parse_gem_items_from_trade_json(root: &serde_json::Value) -> GemItemsLookupMap {
    let mut map: GemItemsLookupMap = HashMap::new();
    let Some(groups) = root.arr_field("result") else {
        return map;
    };
    for grp in groups {
        let Some(gid) = grp.str_field("id") else {
            continue;
        };
        if gid != "gem" && gid != "gems" {
            continue;
        }
        let Some(entries) = grp.arr_field("entries") else {
            continue;
        };
        for e in entries {
            let typ = e.str_or("type", "").trim();
            let text = e
                .str_field("text")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(typ);
            let disc = e
                .str_field("disc")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if !text.is_empty() && !typ.is_empty() {
                map.insert(text.to_ascii_lowercase(), (typ.to_string(), disc.clone()));
                if disc.is_none() && !text.eq_ignore_ascii_case(typ) {
                    map.entry(typ.to_ascii_lowercase())
                        .or_insert_with(|| (typ.to_string(), None));
                }
            }
        }
    }
    map
}

/// Resolves the exact GGG Trade API `query.type` JSON value for any Skill Gem.
pub(super) fn resolve_gem_trade_type(
    item: &CharacterItem,
    gem_items_map: &GemItemsLookupMap,
) -> serde_json::Value {
    let canon = gem_canonical_name(item);
    let mut probes: Vec<String> = Vec::with_capacity(4);
    probes.push(canon.to_ascii_lowercase());
    let ov = item.tooltip.display_title_override.trim();
    let hyb = item.tooltip.hybrid_title.trim();
    if !hyb.is_empty() && !ov.is_empty() {
        probes.push(format!("{hyb} ({ov})").to_ascii_lowercase());
    }
    if !ov.is_empty() {
        probes.push(ov.to_ascii_lowercase());
    }
    if !item.type_line.trim().is_empty() {
        probes.push(item.type_line.trim().to_ascii_lowercase());
    }
    for key in probes {
        if let Some((opt, disc)) = gem_items_map.get(&key) {
            return match disc {
                Some(d) => serde_json::json!({ "option": opt, "discriminator": d }),
                None => serde_json::json!(opt),
            };
        }
    }
    serde_json::json!(canon)
}

struct ResolvedStat {
    short_label: String,
    stat_id: String,
    min_filter: Option<f64>,
    max_filter: Option<f64>,
    option_id: Option<serde_json::Value>,
    is_timeless_seed: bool,
    is_variant_mod: bool,
    is_max_roll: bool,
    priority: u8,
}

#[derive(Default)]
struct PropertyFilters {
    links_min: Option<u8>,
    misc_mins: Vec<(&'static str, f64)>,
    armour_mins: Vec<(&'static str, f64)>,
    weapon_mins: Vec<(&'static str, f64)>,
}

impl PropertyFilters {
    fn has_any(&self, links_req: Option<u8>) -> bool {
        links_req.is_some()
            || !self.misc_mins.is_empty()
            || !self.armour_mins.is_empty()
            || !self.weapon_mins.is_empty()
    }

    fn record(&mut self, target: PropertyFilterTarget, min_val: Option<f64>) -> bool {
        match target {
            PropertyFilterTarget::Links => {
                if let Some(v) = min_val {
                    self.links_min = Some(v.round().clamp(1.0, 6.0) as u8);
                    return true;
                }
                false
            }
            PropertyFilterTarget::Misc { field, round_clamp } => {
                if let Some(v) = min_val {
                    let final_v = match round_clamp {
                        Some((lo, hi)) => v.round().clamp(lo, hi),
                        None => v,
                    };
                    self.misc_mins.push((field, final_v));
                    return true;
                }
                false
            }
            PropertyFilterTarget::Armour(field) => {
                if let Some(v) = min_val {
                    self.armour_mins.push((field, v));
                }
                true
            }
            PropertyFilterTarget::Weapon(field) => {
                if let Some(v) = min_val {
                    self.weapon_mins.push((field, v));
                }
                true
            }
        }
    }

    fn insert_min_map(
        root: &mut serde_json::Map<String, serde_json::Value>,
        section: &str,
        pairs: &[(&'static str, f64)],
    ) {
        if pairs.is_empty() {
            return;
        }
        let mut inner = serde_json::Map::new();
        for &(field, val) in pairs {
            inner.insert(field.to_string(), serde_json::json!({ "min": val }));
        }
        root.insert(
            section.to_string(),
            serde_json::json!({ "filters": serde_json::Value::Object(inner) }),
        );
    }
}

#[derive(Clone)]
pub struct TradePriceClient {
    client: reqwest::Client,
    ninja_client: reqwest::Client,
    search_limiter: GggRateLimiter,
    fetch_limiter: GggRateLimiter,
    stats_cache: AsyncDiskCache<TradeStatsIndex>,
    gem_items_cache: AsyncDiskCache<GemItemsLookupMap>,
    unique_rolls_cache: AsyncDiskCache<UniqueRollIndex>,
}

impl TradePriceClient {
    pub fn with_limiters(
        search_limiter: GggRateLimiter,
        fetch_limiter: GggRateLimiter,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(GGG_USER_AGENT)
            .build()
            .context("Failed to create GGG Trade HTTP client")?;
        let ninja_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(USER_AGENT)
            .build()
            .context("Failed to create poe.ninja HTTP client")?;
        Ok(Self {
            client,
            ninja_client,
            search_limiter,
            fetch_limiter,
            stats_cache: AsyncDiskCache::new(),
            gem_items_cache: AsyncDiskCache::new(),
            unique_rolls_cache: AsyncDiskCache::new(),
        })
    }

    /// Loads (or fetches once per 24h from `/api/trade/data/items`) the exact `(option, discriminator)`
    /// map for all Skill Gems including Transfigured Gems.
    async fn load_or_fetch_gem_items(&self) -> Arc<GemItemsLookupMap> {
        let client = self.client.clone();
        self.gem_items_cache
            .get_or_load(
                trade_items_cache_path(),
                |raw| {
                    let cached: TradeGemItemsCache = serde_json::from_str(raw).ok()?;
                    (cached.gems.len() >= 100
                        && (Utc::now() - cached.fetched_at).num_hours() < STATS_CACHE_TTL_HOURS)
                        .then_some(cached.gems)
                },
                |cache_p| async move {
                    let url = format!("{TRADE_BASE_URL}/api/trade/data/items");
                    let mut map: GemItemsLookupMap = HashMap::new();
                    if let Ok(resp) = client
                        .get(&url)
                        .header("Accept", "application/json")
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(root) = resp.json::<serde_json::Value>().await {
                                map = parse_gem_items_from_trade_json(&root);
                            }
                        }
                    }
                    if !map.is_empty() {
                        #[derive(Serialize)]
                        struct CacheRef<'a> {
                            fetched_at: DateTime<Utc>,
                            gems: &'a GemItemsLookupMap,
                        }
                        write_cache_json_async(
                            cache_p,
                            &CacheRef {
                                fetched_at: Utc::now(),
                                gems: &map,
                            },
                        )
                        .await;
                    }
                    Ok(map)
                },
                |map| !map.is_empty(),
            )
            .await
            .unwrap_or_else(|_| Arc::new(HashMap::new()))
    }

    /// Loads (or fetches once per 24h from `poe.ninja`'s 5 Unique overviews) the official `(min, max)`
    /// modifier roll ranges for every Unique item in Path of Exile.
    pub async fn load_or_fetch_unique_rolls(&self, trade_league: &str) -> Arc<UniqueRollIndex> {
        let ninja_client = self.ninja_client.clone();
        let league = if trade_league.trim().is_empty() {
            "Standard".to_string()
        } else {
            trade_league.trim().to_string()
        };
        self.unique_rolls_cache
            .get_or_load(
                unique_rolls_cache_path(),
                |raw| {
                    let cached: CachedUniqueRollsFile = serde_json::from_str(raw).ok()?;
                    let age_h = Utc::now().signed_duration_since(cached.fetched_at).num_hours();
                    (age_h <= UNIQUE_ROLLS_CACHE_TTL_HOURS && !cached.by_name.is_empty())
                        .then_some(UniqueRollIndex { by_name: cached.by_name })
                },
                |cache_p| async move {
                    #[derive(Deserialize)]
                    struct CachedUniqueRollsWire {
                        #[serde(default)]
                        by_name: HashMap<String, Vec<String>>,
                    }

                    let mut by_name: HashMap<String, Vec<UniqueModRange>> = HashMap::new();
                    let insert_mod_text = |entry_vec: &mut Vec<UniqueModRange>, txt: &str| {
                        if let Some(parsed) = parse_unique_mod_range(txt) {
                            if let Some(existing) = entry_vec
                                .iter_mut()
                                .find(|e| e.template == parsed.template)
                            {
                                if existing.is_constant && !parsed.is_constant {
                                    *existing = parsed;
                                } else if !existing.is_constant && !parsed.is_constant {
                                    existing.min = existing.min.min(parsed.min);
                                    existing.max = existing.max.max(parsed.max);
                                }
                            } else {
                                entry_vec.push(parsed);
                            }
                        }
                    };

                    // 1. Prefer single pre-compressed poewealth.cc cache endpoint (1 call/24h instead of 5)
                    let cache_url = format!(
                        "{}/poe1/unique-rolls",
                        poe_core::league::POEWEALTH_ECONOMY_API_BASE
                    );
                    if let Ok(crate::http_util::ConditionalJson::Fresh { value, .. }) =
                        crate::http_util::get_json_conditional::<CachedUniqueRollsWire>(
                            &ninja_client,
                            &cache_url,
                            None,
                            Duration::from_secs(15),
                        )
                        .await
                    {
                        for (key, texts) in value.by_name {
                            let k = key.trim().to_ascii_lowercase();
                            if k.is_empty() {
                                continue;
                            }
                            let entry_vec = by_name.entry(k).or_default();
                            for txt in texts {
                                insert_mod_text(entry_vec, &txt);
                            }
                        }
                    }

                    // 2. Fallback to direct poe.ninja 5-category fetch only if cache endpoint is unavailable
                    //    (never fall back if poewealth.cc flagged this client build as requiring an upgrade)
                    if by_name.is_empty() && crate::http_util::economy_upgrade_required().is_none() {
                        let fetch_cat = |cat: &'static str| {
                            let url = format!(
                                "https://poe.ninja/poe1/api/economy/stash/current/item/overview?league={}&type={}",
                                urlencoding::encode(&league),
                                cat
                            );
                            let nc = ninja_client.clone();
                            async move {
                                let resp = nc.get(&url).header("Accept", "application/json").send().await.ok()?;
                                resp.status().is_success().then_some(resp)?.json::<serde_json::Value>().await.ok()
                            }
                        };
                        let (r1, r2, r3, r4, r5) = tokio::join!(
                            fetch_cat("UniqueWeapon"),
                            fetch_cat("UniqueArmour"),
                            fetch_cat("UniqueAccessory"),
                            fetch_cat("UniqueFlask"),
                            fetch_cat("UniqueJewel"),
                        );
                        for root in [r1, r2, r3, r4, r5].into_iter().flatten() {
                            let Some(lines) = root.arr_field("lines") else {
                                continue;
                            };
                            for line in lines {
                                let Some(name) = line.str_field("name") else {
                                    continue;
                                };
                                let key = name.trim().to_ascii_lowercase();
                                if key.is_empty() {
                                    continue;
                                }
                                let entry_vec = by_name.entry(key).or_default();
                                for field in ["explicitModifiers", "implicitModifiers"] {
                                    let Some(arr) = line.arr_field(field) else {
                                        continue;
                                    };
                                    for m in arr {
                                        let Some(txt) = m.str_field("text") else {
                                            continue;
                                        };
                                        insert_mod_text(entry_vec, txt);
                                    }
                                }
                            }
                        }
                    }
                    if !by_name.is_empty() {
                        #[derive(Serialize)]
                        struct CacheRef<'a> {
                            fetched_at: DateTime<Utc>,
                            by_name: &'a HashMap<String, Vec<UniqueModRange>>,
                        }
                        write_cache_json_async(
                            cache_p,
                            &CacheRef {
                                fetched_at: Utc::now(),
                                by_name: &by_name,
                            },
                        )
                        .await;
                    }
                    Ok(UniqueRollIndex { by_name })
                },
                |_| true,
            )
            .await
            .unwrap_or_else(|_| Arc::new(UniqueRollIndex::default()))
    }

    async fn load_or_fetch_stats(&self) -> Result<Arc<TradeStatsIndex>> {
        let client = self.client.clone();
        self.stats_cache
            .get_or_load(
                trade_stats_cache_path(),
                |raw| {
                    let cached: CachedStatsFile = serde_json::from_str(raw).ok()?;
                    let age_h = Utc::now().signed_duration_since(cached.fetched_at).num_hours();
                    (age_h <= STATS_CACHE_TTL_HOURS && !cached.groups.is_empty())
                        .then(|| TradeStatsIndex::from_groups(cached.groups))
                },
                |cache_p| async move {
                    let url = format!("{TRADE_BASE_URL}/api/trade/data/stats");
                    let resp = client
                        .get(&url)
                        .header("Accept", "application/json")
                        .send()
                        .await
                        .context("Failed fetching GGG trade stats dictionary")?;
                    if !resp.status().is_success() {
                        bail!("GGG trade stats dictionary HTTP {}", resp.status());
                    }
                    let body = resp.text().await?;
                    #[derive(Deserialize)]
                    struct StatsRoot {
                        result: Vec<TradeStatGroup>,
                    }
                    let parsed: StatsRoot =
                        serde_json::from_str(&body).context("Failed parsing GGG trade stats JSON")?;
                    #[derive(Serialize)]
                    struct CacheRef<'a> {
                        fetched_at: DateTime<Utc>,
                        groups: &'a [TradeStatGroup],
                    }
                    write_cache_json_async(
                        cache_p,
                        &CacheRef {
                            fetched_at: Utc::now(),
                            groups: &parsed.result,
                        },
                    )
                    .await;
                    Ok(TradeStatsIndex::from_groups(parsed.result))
                },
                |_| true,
            )
            .await
    }

    async fn run_trade_search(
        &self,
        trade_league: &str,
        payload: &serde_json::Value,
        cancel: Option<&AtomicBool>,
    ) -> Result<(String, Vec<String>, u32)> {
        let url = format!(
            "{TRADE_BASE_URL}/api/trade/search/{}",
            urlencoding::encode(trade_league.trim())
        );
        #[derive(Deserialize)]
        struct SearchResp {
            id: String,
            #[serde(default)]
            result: Vec<String>,
            #[serde(default)]
            total: u32,
        }
        let parsed: SearchResp = trade_post_json(
            &self.client,
            &self.search_limiter,
            &url,
            payload,
            Duration::from_secs(20),
            cancel,
            "Trade search",
        )
        .await?;
        Ok((parsed.id, parsed.result, parsed.total))
    }

    async fn fetch_trade_listings_chaos(
        &self,
        query_id: &str,
        listing_ids: &[String],
        prices: &PriceTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<f64>> {
        if listing_ids.is_empty() {
            return Ok(Vec::new());
        }
        let batch: Vec<&str> = listing_ids.iter().take(10).map(String::as_str).collect();
        let url = format!(
            "{TRADE_BASE_URL}/api/trade/fetch/{}?query={}",
            batch.join(","),
            urlencoding::encode(query_id)
        );
        #[derive(Deserialize)]
        struct FetchPrice {
            #[serde(default)]
            amount: f64,
            #[serde(default)]
            currency: String,
        }
        #[derive(Deserialize)]
        struct FetchListing {
            #[serde(default)]
            price: Option<FetchPrice>,
        }
        #[derive(Deserialize)]
        struct FetchEntry {
            #[serde(default)]
            listing: Option<FetchListing>,
        }
        #[derive(Deserialize)]
        struct FetchRoot {
            #[serde(default)]
            result: Vec<Option<FetchEntry>>,
        }

        let root: FetchRoot = trade_get_json(
            &self.client,
            &self.fetch_limiter,
            &url,
            Duration::from_secs(20),
            cancel,
            "Trade fetch",
        )
        .await?;
        let mut out = Vec::with_capacity(root.result.len());
        for entry in root.result.into_iter().flatten() {
            if let Some(price) = entry.listing.and_then(|l| l.price) {
                if let Some(c) = trade_currency_to_chaos(price.amount, &price.currency, prices) {
                    out.push(c);
                }
            }
        }
        Ok(out)
    }

    /// Queries GGG's official Trade API using the selected `CheckableQueryMod` rows on an item.
    #[allow(clippy::too_many_arguments)]
    pub async fn estimate_item_from_selection(
        &self,
        trade_league: &str,
        item: &CharacterItem,
        selected_mods: &[CheckableQueryMod],
        include_non_corrupted: bool,
        match_base_type: bool,
        allow_relaxation: bool,
        prices: &PriceTable,
        cancel: Option<&AtomicBool>,
    ) -> Result<TradeEstimateOutcome> {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            bail!("Cancelled");
        }
        let needs_stats = selected_mods.iter().any(|m| m.selected && m.kind.is_stat_kind());
        let stats_idx = if needs_stats {
            Some(self.load_or_fetch_stats().await?)
        } else {
            None
        };
        let is_gem = item.frame_type == 4 && !item.is_abyss_jewel;
        let is_viscera = is_viscera_item(item);
        let is_unique = !is_viscera && matches!(item.frame_type, 3 | 9 | 10);
        let gem_items_map = if is_gem {
            Some(self.load_or_fetch_gem_items().await)
        } else {
            None
        };
        let base_l = item.base_type.to_ascii_lowercase();
        let is_flask = item.inventory_id.eq_ignore_ascii_case("Flask") || base_l.contains("flask");
        let prefer_local = matches!(
            item.inventory_id.as_str(),
            "Weapon" | "Weapon2" | "Helm" | "BodyArmour" | "Gloves" | "Boots" | "Offhand" | "Offhand2"
        );
        let is_adorned_magic_jewel = item.frame_type == 1
            && (base_l.contains("jewel") || item.is_abyss_jewel)
            && !base_l.contains("cluster jewel");

        let mut props = PropertyFilters::default();
        let mut active_labels: Vec<String> = Vec::new();
        let mut resolved_stats: Vec<ResolvedStat> = Vec::new();
        let mut unmapped_count = 0usize;

        for m in selected_mods.iter().filter(|m| m.selected) {
            if let Some(target) = m.kind.trade_filter_target() {
                if props.record(target, m.active_min_filter()) {
                    active_labels.push(m.short_label.clone());
                }
            } else if m.kind.is_stat_kind() {
                if let Some(res) = stats_idx.as_deref().and_then(|idx| idx.resolve(m, prefer_local)) {
                    let a_min = m.active_min_filter();
                    let a_max = m.active_max_filter();
                    let (send_min, send_max) = if res.negated {
                        (a_max.map(|v| -v), a_min.map(|v| -v))
                    } else {
                        (a_min, a_max)
                    };
                    resolved_stats.push(ResolvedStat {
                        short_label: m.short_label.clone(),
                        stat_id: res.stat_id,
                        min_filter: send_min,
                        max_filter: send_max,
                        option_id: res.option_id,
                        is_timeless_seed: m.is_timeless_seed,
                        is_variant_mod: m.is_variant_mod,
                        is_max_roll: m.is_max_roll,
                        priority: m.priority,
                    });
                } else {
                    unmapped_count += 1;
                }
            }
        }

        resolved_stats.sort_by_key(|a| {
            std::cmp::Reverse((
                a.is_timeless_seed,
                a.is_variant_mod,
                a.is_max_roll,
                a.priority,
            ))
        });
        let min_required_stats = resolved_stats
            .iter()
            .filter(|r| r.is_timeless_seed || r.is_variant_mod)
            .count();

        let add_flask_not_effect = is_flask
            && item.frame_type == 1
            && selected_mods.iter().any(|m| {
                m.selected
                    && m.kind == QueryModKind::Explicit
                    && m.template == "#% increased charge recovery"
            })
            && !selected_mods.iter().any(|m| {
                m.kind == QueryModKind::Explicit && m.template == "#% increased effect"
            });

        let build_payload = |stat_count: usize, lk_req: Option<u8>, non_corr: bool| -> serde_json::Value {
            let filters: Vec<serde_json::Value> = resolved_stats
                .iter()
                .take(stat_count)
                .map(|rm| {
                    let mut val_obj = serde_json::Map::new();
                    if let Some(mn) = rm.min_filter {
                        val_obj.insert("min".to_string(), serde_json::json!(mn));
                    }
                    if let Some(mx) = rm.max_filter {
                        val_obj.insert("max".to_string(), serde_json::json!(mx));
                    }
                    if let Some(ref opt) = rm.option_id {
                        val_obj.insert("option".to_string(), opt.clone());
                    }
                    serde_json::json!({
                        "id": rm.stat_id,
                        "value": serde_json::Value::Object(val_obj),
                        "disabled": false,
                    })
                })
                .collect();

            let mut stat_groups = vec![serde_json::json!({
                "type": "and",
                "filters": filters,
                "disabled": false
            })];
            if add_flask_not_effect {
                stat_groups.push(serde_json::json!({
                    "type": "not",
                    "filters": [{ "id": FLASK_INCR_EFFECT_STAT_ID }],
                    "disabled": false
                }));
            }

            let mut root_filters = serde_json::Map::new();
            let mut misc_inner = serde_json::Map::new();
            let insert_opt = |map: &mut serde_json::Map<String, serde_json::Value>, k: &str, opt: &str| {
                map.insert(k.to_string(), serde_json::json!({ "option": opt }));
            };

            if non_corr {
                insert_opt(&mut misc_inner, "corrupted", "false");
            } else if is_adorned_magic_jewel || is_gem {
                insert_opt(&mut misc_inner, "corrupted", if item.corrupted { "true" } else { "false" });
            }
            if is_gem && !gem_is_imbued(item) && item.corrupted && item.gem_level.unwrap_or(0) >= 20 {
                insert_opt(&mut misc_inner, "gem_imbued", "false");
            }
            if !is_gem && !is_viscera && !non_corr && item.corrupted {
                insert_opt(&mut misc_inner, "twice_corrupted", if item.twice_corrupted { "true" } else { "false" });
            }
            if !is_gem && !is_viscera && !item.mirrored {
                insert_opt(&mut misc_inner, "mirrored", "false");
            }
            if !is_gem && !is_viscera && !is_unique && !item.fractured && !item.corrupted && !item.mirrored {
                insert_opt(&mut misc_inner, "fractured_item", "false");
            }
            if !is_gem
                && !is_viscera
                && !is_unique
                && !item.split
                && !item.corrupted
                && !item.mirrored
                && !item.synthesised
                && !item.fractured
                && item.influences.is_empty()
            {
                insert_opt(&mut misc_inner, "split", "false");
            }
            if is_unique && !item.tooltip.is_foulborn {
                insert_opt(&mut misc_inner, "foulborn_item", "false");
            }
            if is_unique {
                insert_opt(&mut misc_inner, "vestigial", "false");
            }
            for &(field, val) in &props.misc_mins {
                if field == "gem_level" && !is_gem {
                    continue;
                }
                misc_inner.insert(field.to_string(), serde_json::json!({ "min": val }));
            }
            if !misc_inner.is_empty() {
                root_filters.insert(
                    "misc_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(misc_inner) }),
                );
            }
            if let Some(lk) = lk_req {
                root_filters.insert(
                    "socket_filters".to_string(),
                    serde_json::json!({ "filters": { "links": { "min": lk } } }),
                );
            }
            PropertyFilters::insert_min_map(&mut root_filters, "armour_filters", &props.armour_mins);
            PropertyFilters::insert_min_map(&mut root_filters, "weapon_filters", &props.weapon_mins);

            let mut type_filter_inner = serde_json::Map::new();
            if is_viscera || (!is_gem && !is_unique && !match_base_type) {
                if let Some(cat) = trade_category_for_item(item) {
                    insert_opt(&mut type_filter_inner, "category", cat);
                }
            }
            if is_adorned_magic_jewel {
                insert_opt(&mut type_filter_inner, "rarity", "magic");
            } else if !is_unique && !is_gem && !is_viscera {
                insert_opt(&mut type_filter_inner, "rarity", "nonunique");
            }
            if !type_filter_inner.is_empty() {
                root_filters.insert(
                    "type_filters".to_string(),
                    serde_json::json!({ "filters": serde_json::Value::Object(type_filter_inner) }),
                );
            }

            root_filters.insert(
                "trade_filters".to_string(),
                serde_json::json!({
                    "filters": {
                        "collapse": { "option": "true" },
                        "sale_type": { "option": "priced" }
                    }
                }),
            );

            let mut query_obj = serde_json::Map::new();
            query_obj.insert("status".to_string(), serde_json::json!({ "option": "available" }));
            if is_gem {
                let empty_gems = HashMap::new();
                query_obj.insert(
                    "type".to_string(),
                    resolve_gem_trade_type(item, gem_items_map.as_deref().unwrap_or(&empty_gems)),
                );
            } else if is_viscera {
                if match_base_type {
                    let raw_base = [item.base_type.as_str(), item.type_line.as_str(), item.name.as_str()]
                        .into_iter()
                        .find(|s| !s.trim().is_empty())
                        .unwrap_or("");
                    let (trade_base, tier_prefix) = split_viscera_trade_type(raw_base);
                    if !trade_base.is_empty() {
                        query_obj.insert("type".to_string(), serde_json::json!(trade_base));
                    }
                    if let Some(prefix) = tier_prefix {
                        query_obj.insert("term".to_string(), serde_json::json!(prefix));
                    }
                }
            } else if is_unique {
                query_obj.insert("name".to_string(), serde_json::json!(item.name));
                if match_base_type && !item.base_type.is_empty() {
                    query_obj.insert("type".to_string(), serde_json::json!(item.base_type));
                }
            } else if match_base_type && !item.base_type.is_empty() {
                query_obj.insert("type".to_string(), serde_json::json!(item.base_type));
            }
            query_obj.insert("stats".to_string(), serde_json::Value::Array(stat_groups));
            query_obj.insert("filters".to_string(), serde_json::Value::Object(root_filters));

            serde_json::json!({
                "query": serde_json::Value::Object(query_obj),
                "sort": { "price": "asc" }
            })
        };

        let mut attempts: Vec<(usize, Option<u8>, bool)> =
            vec![(resolved_stats.len(), props.links_min, include_non_corrupted)];
        if allow_relaxation && is_unique {
            for n in (min_required_stats.max(1)..resolved_stats.len()).rev() {
                attempts.push((n, props.links_min, include_non_corrupted));
            }
            if include_non_corrupted && item.corrupted {
                attempts.push((resolved_stats.len(), props.links_min, false));
            }
            if props.links_min.is_some() && !resolved_stats.is_empty() {
                attempts.push((
                    resolved_stats.len().min(2).max(min_required_stats),
                    None,
                    include_non_corrupted,
                ));
            }
            if !resolved_stats.is_empty() && min_required_stats == 0 {
                attempts.push((0, props.links_min, include_non_corrupted));
            }
            attempts.truncate(4);
        }

        struct BestTradeMatch {
            qid: String,
            ids: Vec<String>,
            total: u32,
            stat_count: usize,
            links_req: Option<u8>,
            non_corr_used: bool,
        }
        let mut best: Option<BestTradeMatch> = None;
        for (stat_count, lk_req, non_corr) in attempts {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                bail!("Cancelled");
            }
            let payload = build_payload(stat_count, lk_req, non_corr);
            let (qid, ids, total) = self.run_trade_search(trade_league, &payload, cancel).await?;
            if best.is_none() || (!ids.is_empty() && best.as_ref().is_none_or(|b| b.ids.is_empty())) {
                best = Some(BestTradeMatch {
                    qid,
                    ids,
                    total,
                    stat_count,
                    links_req: lk_req,
                    non_corr_used: non_corr,
                });
            }
            if !allow_relaxation || total >= 1 || stat_count == 0 {
                break;
            }
        }

        let fallback_source = if is_unique {
            UniqueEstimateSource::PoeNinja
        } else {
            UniqueEstimateSource::Manual
        };

        let Some(BestTradeMatch {
            qid,
            ids,
            total,
            stat_count,
            links_req,
            non_corr_used,
        }) = best
        else {
            return Ok(TradeEstimateOutcome {
                trade_chaos: None,
                listing_count: 0,
                query_url: None,
                matched_mods: Vec::new(),
                source: fallback_source,
                note: "No live Trade listings found".to_string(),
            });
        };

        let enc_league = urlencoding::encode(trade_league.trim());
        let query_url = Some(format!("{TRADE_BASE_URL}/trade/search/{enc_league}/{qid}"));
        let mut matched_mods = active_labels;
        matched_mods.extend(
            resolved_stats
                .iter()
                .take(stat_count)
                .map(|r| r.short_label.clone()),
        );

        if ids.is_empty() {
            let mut msg = "0 live Trade listings".to_string();
            if unmapped_count > 0 {
                msg.push_str(&format!(" ({unmapped_count} mod unmapped)"));
            }
            return Ok(TradeEstimateOutcome {
                trade_chaos: None,
                listing_count: 0,
                query_url,
                matched_mods,
                source: fallback_source,
                note: msg,
            });
        }

        let chaos_prices = self
            .fetch_trade_listings_chaos(&qid, &ids, prices, cancel)
            .await?;
        let median_chaos = compute_robust_trade_median(chaos_prices);
        let source = if stat_count > 0 || props.has_any(links_req) {
            UniqueEstimateSource::TradeMatched
        } else {
            UniqueEstimateSource::TradeBase
        };
        let mut tags = Vec::new();
        if non_corr_used && item.corrupted {
            tags.push("Non-corr equiv".to_string());
        }
        if let Some(lk) = links_req {
            tags.push(format!("{lk}L"));
        }
        tags.push(format!("{total} listed"));
        if unmapped_count > 0 {
            tags.push(format!("{unmapped_count} unmapped"));
        }

        Ok(TradeEstimateOutcome {
            trade_chaos: median_chaos,
            listing_count: total,
            query_url,
            matched_mods,
            source,
            note: tags.join(" · "),
        })
    }
}
