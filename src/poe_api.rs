use anyhow::{bail, Context, Result};
use reqwest::header::{COOKIE, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::rate_limit::GggRateLimiter;

pub const SYNC_CANCELLED_ERR: &str = "SYNC_CANCELLED";

const POE_BASE_URL: &str = "https://www.pathofexile.com";
const APP_USER_AGENT: &str = "OAuth poe-wealth-local/0.1.0 (personal local tracker)";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterSummary {
    pub name: String,
    #[serde(default)]
    pub league: String,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabColour {
    #[serde(default)]
    pub r: u8,
    #[serde(default)]
    pub g: u8,
    #[serde(default)]
    pub b: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StashTabMeta {
    pub id: String,
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "i")]
    pub index: usize,
    #[serde(rename = "type", default)]
    pub tab_type: String,
    #[serde(default)]
    pub colour: Option<TabColour>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone)]
struct RawSocket {
    group: u8,
}

#[derive(Debug, Clone)]
struct RawProperty {
    name: String,
    values: Vec<serde_json::Value>,
}

#[derive(Debug, Clone)]
struct RawPoeItem {
    id: String,
    name: String,
    type_line: String,
    base_type: String,
    stack_size: Option<u32>,
    frame_type: u8,
    ilvl: u16,
    corrupted: bool,
    identified: bool,
    inventory_id: String,
    sockets: Vec<RawSocket>,
    properties: Vec<RawProperty>,
    explicit_mods: Vec<String>,
    icon: String,
}

fn check_ggg_error(root: &serde_json::Value, endpoint: &str) -> Result<()> {
    if let Some(err) = root.get("error").filter(|v| !v.is_null()) {
        if let Some(obj) = err.as_object() {
            let code = obj.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
            let msg = obj
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown GGG API error");
            bail!("GGG {endpoint} error ({code}): {msg}");
        }
        if let Some(s) = err.as_str() {
            bail!("GGG {endpoint} error: {s}");
        }
    }
    Ok(())
}

fn parse_tab_meta(v: &serde_json::Value, fallback_index: usize) -> Option<StashTabMeta> {
    let obj = v.as_object()?;
    let id = obj
        .get("id")
        .and_then(|x| {
            x.as_str()
                .map(str::to_string)
                .or_else(|| x.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| format!("tab-{fallback_index}"));
    let name = obj
        .get("n")
        .or_else(|| obj.get("name"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let index = obj
        .get("i")
        .or_else(|| obj.get("index"))
        .and_then(|x| x.as_u64())
        .map(|n| n as usize)
        .unwrap_or(fallback_index);
    let tab_type = obj
        .get("type")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    // GGG's PHP backend can serialize empty colour structs as `[]` or `null`.
    let colour = obj
        .get("colour")
        .and_then(|c| c.as_object())
        .map(|c| TabColour {
            r: c.get("r").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
            g: c.get("g").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
            b: c.get("b").and_then(|x| x.as_u64()).unwrap_or(0).min(255) as u8,
        });
    let hidden = obj
        .get("hidden")
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
        || tab_type.eq_ignore_ascii_case("Folder");

    Some(StashTabMeta {
        id,
        name,
        index,
        tab_type,
        colour,
        hidden,
    })
}

fn parse_raw_item(v: &serde_json::Value) -> Option<RawPoeItem> {
    let obj = v.as_object()?;
    let id = obj
        .get("id")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let name = obj
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let type_line = obj
        .get("typeLine")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let base_type = obj
        .get("baseType")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let stack_size = obj
        .get("stackSize")
        .and_then(|x| x.as_u64())
        .map(|n| n.min(u32::MAX as u64) as u32);
    let frame_type = obj
        .get("frameType")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min(255) as u8;
    let ilvl = obj
        .get("ilvl")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .min(u16::MAX as u64) as u16;
    let corrupted = obj
        .get("corrupted")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let identified = obj
        .get("identified")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    let inventory_id = obj
        .get("inventoryId")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let sockets = obj
        .get("sockets")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let g = s.get("group").and_then(|v| v.as_u64())?;
                    Some(RawSocket {
                        group: g.min(255) as u8,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let properties = obj
        .get("properties")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let po = p.as_object()?;
                    let pname = po
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let values = po
                        .get("values")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    Some(RawProperty {
                        name: pname,
                        values,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let explicit_mods = obj
        .get("explicitMods")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let icon = obj
        .get("icon")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();

    Some(RawPoeItem {
        id,
        name,
        type_line,
        base_type,
        stack_size,
        frame_type,
        ilvl,
        corrupted,
        identified,
        inventory_id,
        sockets,
        properties,
        explicit_mods,
        icon,
    })
}

fn parse_stash_response(
    body: &str,
    tab_index: usize,
    tab_label: Option<&str>,
) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
    let root: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("Invalid get-stash-items JSON: {}", truncate_preview(body, 140)))?;
    check_ggg_error(&root, "get-stash-items")?;

    let tabs: Vec<StashTabMeta> = root
        .get("tabs")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, t)| parse_tab_meta(t, idx))
                .collect()
        })
        .unwrap_or_default();

    let resolved_label = tab_label
        .map(str::to_string)
        .or_else(|| {
            tabs.iter()
                .find(|t| t.index == tab_index)
                .map(|t| t.name.clone())
        })
        .unwrap_or_else(|| format!("Tab #{tab_index}"));

    let items: Vec<NormalizedItem> = root
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_raw_item)
                .map(|raw| normalize_raw_item(raw, resolved_label.clone()))
                .collect()
        })
        .unwrap_or_default();

    Ok((tabs, items))
}

fn parse_character_items_response(body: &str) -> Result<Vec<NormalizedItem>> {
    let root: serde_json::Value = serde_json::from_str(body)
        .with_context(|| format!("Invalid get-items JSON: {}", truncate_preview(body, 140)))?;
    check_ggg_error(&root, "get-items")?;

    let items = root
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(parse_raw_item)
                .map(|raw| {
                    let src = if raw.inventory_id == "MainInventory" {
                        "Backpack".to_string()
                    } else {
                        format!("Equipped ({})", raw.inventory_id)
                    };
                    normalize_raw_item(raw, src)
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(items)
}

/// Normalized PoE item extracted from either a stash tab or character inventory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedItem {
    pub id: String,
    pub display_name: String,
    pub base_type: String,
    pub stack_size: u32,
    pub frame_type: u8,
    pub ilvl: u16,
    pub corrupted: bool,
    pub identified: bool,
    pub links: u8,
    pub gem_level: Option<u8>,
    pub gem_quality: Option<u8>,
    pub map_tier: Option<u8>,
    pub flask_count_hint: Option<u8>,
    pub inventory_id: String,
    pub source_tab: String,
    #[serde(default)]
    pub tab_id: String,
    pub icon: String,
}

impl NormalizedItem {
    /// Stable aggregation key used for diffing backpack snapshots between zone enter and exit.
    pub fn diff_key(&self) -> String {
        format!(
            "{}|{}|f{}|l{}|gl{:?}|gq{:?}|c{}|mt{:?}",
            self.display_name,
            self.base_type,
            self.frame_type,
            self.links,
            self.gem_level,
            self.gem_quality,
            self.corrupted as u8,
            self.map_tier
        )
    }

    pub fn is_backpack(&self) -> bool {
        self.inventory_id == "MainInventory"
    }
}

#[derive(Clone)]
pub struct PoeApiClient {
    http: reqwest::Client,
    limiter: GggRateLimiter,
}

impl PoeApiClient {
    pub fn new(limiter: GggRateLimiter) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .context("Failed to initialize HTTP client")?;
        Ok(Self { http, limiter })
    }

    pub fn limiter(&self) -> &GggRateLimiter {
        &self.limiter
    }

    async fn get_text_with_cookie(
        &self,
        url: &str,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<String> {
        let sess = poesessid.trim();
        if sess.is_empty() {
            bail!("POESESSID is empty — open Settings and sign in with Path of Exile.");
        }

        for attempt in 0..4 {
            if !self.limiter.acquire_cancellable(cancel).await {
                bail!("{SYNC_CANCELLED_ERR}");
            }
            let resp = self
                .http
                .get(url)
                .header(USER_AGENT, APP_USER_AGENT)
                .header(COOKIE, format!("POESESSID={sess}"))
                .send()
                .await
                .with_context(|| "Network error talking to pathofexile.com")?;

            let status = resp.status().as_u16();
            self.limiter.record_response_headers(resp.headers(), status);

            if status == 429 && attempt < 3 {
                // `record_response_headers` set `blocked_until`; the next loop iteration sleeps
                // cleanly until the Retry-After window expires and then resumes.
                continue;
            }

            let body = resp.text().await.unwrap_or_default();
            if status == 401 || status == 403 {
                bail!(
                    "GGG returned HTTP {status} (unauthorized). Re-authenticate in Settings."
                );
            }
            if status == 404 {
                bail!("GGG returned HTTP 404 — check accountName#discriminator, character name, and league.");
            }
            if !(200..300).contains(&status) {
                bail!("GGG API returned HTTP {status}: {}", truncate_preview(&body, 160));
            }
            return Ok(body);
        }

        bail!("GGG rate limit (HTTP 429) persisted after waiting; try again shortly.")
    }

    /// Lists all characters on the account (used in Settings dropdown).
    pub async fn fetch_characters(
        &self,
        account_name: &str,
        realm: &str,
        poesessid: &str,
    ) -> Result<Vec<CharacterSummary>> {
        let mut url = format!(
            "{POE_BASE_URL}/character-window/get-characters?realm={}",
            urlencoding::encode(realm.trim())
        );
        if !account_name.trim().is_empty() {
            url.push_str("&accountName=");
            url.push_str(&urlencoding::encode(account_name.trim()));
        }
        let body = self.get_text_with_cookie(&url, poesessid, None).await?;
        if body.trim_start().starts_with('{') {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                if let Some(msg) = val
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                {
                    bail!("GGG get-characters error: {msg}");
                }
            }
        }
        let chars: Vec<CharacterSummary> = serde_json::from_str(&body)
            .with_context(|| format!("Unexpected get-characters JSON: {}", truncate_preview(&body, 140)))?;
        Ok(chars)
    }

    /// Fetches the character's backpack (`MainInventory`) and equipped items in ONE single API request.
    pub async fn fetch_character_items(
        &self,
        account_name: &str,
        character_name: &str,
        realm: &str,
        poesessid: &str,
    ) -> Result<Vec<NormalizedItem>> {
        self.fetch_character_items_cancellable(account_name, character_name, realm, poesessid, None)
            .await
    }

    pub async fn fetch_character_items_cancellable(
        &self,
        account_name: &str,
        character_name: &str,
        realm: &str,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<NormalizedItem>> {
        if account_name.trim().is_empty() || character_name.trim().is_empty() {
            bail!("Configure Account Name (Name#1234) and Character Name in Settings first.");
        }
        let url = format!(
            "{POE_BASE_URL}/character-window/get-items?accountName={}&realm={}&character={}",
            urlencoding::encode(account_name.trim()),
            urlencoding::encode(realm.trim()),
            urlencoding::encode(character_name.trim()),
        );
        let body = self.get_text_with_cookie(&url, poesessid, cancel).await?;
        parse_character_items_response(&body)
    }

    /// Fetches a single stash tab (and optionally the full tab list metadata when `include_tabs = true`).
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_stash_tab(
        &self,
        account_name: &str,
        league: &str,
        realm: &str,
        tab_index: usize,
        tab_label: Option<&str>,
        include_tabs: bool,
        poesessid: &str,
    ) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
        self.fetch_stash_tab_cancellable(
            account_name,
            league,
            realm,
            tab_index,
            tab_label,
            include_tabs,
            poesessid,
            None,
        )
        .await
    }

    /// Cancellable variant used by continuous slow-mode full-stash syncs.
    #[allow(clippy::too_many_arguments)]
    pub async fn fetch_stash_tab_cancellable(
        &self,
        account_name: &str,
        league: &str,
        realm: &str,
        tab_index: usize,
        tab_label: Option<&str>,
        include_tabs: bool,
        poesessid: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<(Vec<StashTabMeta>, Vec<NormalizedItem>)> {
        if account_name.trim().is_empty() || league.trim().is_empty() {
            bail!("Configure Account Name (Name#1234) and League in Settings first.");
        }
        let url = format!(
            "{POE_BASE_URL}/character-window/get-stash-items?accountName={}&realm={}&league={}&tabs={}&tabIndex={}",
            urlencoding::encode(account_name.trim()),
            urlencoding::encode(realm.trim()),
            urlencoding::encode(league.trim()),
            if include_tabs { 1 } else { 0 },
            tab_index,
        );
        let body = self.get_text_with_cookie(&url, poesessid, cancel).await?;
        parse_stash_response(&body, tab_index, tab_label)
    }
}

fn normalize_raw_item(raw: RawPoeItem, source_tab: String) -> NormalizedItem {
    let clean_name = strip_loc_tags(&raw.name);
    let clean_type = strip_loc_tags(&raw.type_line);
    let clean_base = if !raw.base_type.trim().is_empty() {
        strip_loc_tags(&raw.base_type)
    } else {
        clean_type.clone()
    };

    let display_name = if !clean_name.is_empty() {
        clean_name
    } else if !clean_type.is_empty() {
        clean_type
    } else {
        clean_base.clone()
    };

    let links = max_socket_links(&raw.sockets);
    let (gem_level, gem_quality, map_tier) = extract_properties(&raw.properties);
    let flask_count_hint = extract_mageblood_flask_count(&raw.explicit_mods);

    NormalizedItem {
        id: raw.id,
        display_name,
        base_type: clean_base,
        stack_size: raw.stack_size.unwrap_or(1).max(1),
        frame_type: raw.frame_type,
        ilvl: raw.ilvl,
        corrupted: raw.corrupted,
        identified: raw.identified,
        links,
        gem_level,
        gem_quality,
        map_tier,
        flask_count_hint,
        inventory_id: raw.inventory_id,
        source_tab,
        tab_id: String::new(),
        icon: raw.icon,
    }
}

fn strip_loc_tags(s: &str) -> String {
    let mut out = s.trim();
    while let Some(rest) = out.strip_prefix("<<") {
        if let Some(end) = rest.find(">>") {
            out = rest[end + 2..].trim_start();
        } else {
            break;
        }
    }
    out.to_string()
}

fn max_socket_links(sockets: &[RawSocket]) -> u8 {
    let mut counts: HashMap<u8, u8> = HashMap::new();
    let mut best = 0u8;
    for s in sockets {
        let c = counts.entry(s.group).or_insert(0);
        *c = c.saturating_add(1);
        best = best.max(*c);
    }
    best
}

fn extract_properties(props: &[RawProperty]) -> (Option<u8>, Option<u8>, Option<u8>) {
    let mut gem_level = None;
    let mut gem_quality = None;
    let mut map_tier = None;

    for prop in props {
        let first_val = prop
            .values
            .first()
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        match prop.name.as_str() {
            "Level" => {
                let digits: String = first_val
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u8>() {
                    gem_level = Some(n);
                }
            }
            "Quality" => {
                let digits: String = first_val
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(n) = digits.parse::<u8>() {
                    gem_quality = Some(n);
                }
            }
            "Map Tier" => {
                if let Ok(n) = first_val.trim().parse::<u8>() {
                    map_tier = Some(n);
                }
            }
            _ => {}
        }
    }
    (gem_level, gem_quality, map_tier)
}

fn extract_mageblood_flask_count(mods: &[String]) -> Option<u8> {
    for m in mods {
        if m.contains("Magic Utility Flasks constantly apply their Flask Effects") {
            for tok in m.split_whitespace() {
                if let Ok(n) = tok.parse::<u8>() {
                    if (2..=5).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let clean: String = s.chars().take(max_chars).collect();
    clean.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ggg_loc_tags_and_counts_links() {
        assert_eq!(
            strip_loc_tags("<<set:MS>><<set:M>><<set:S>>Uzaza's Valley"),
            "Uzaza's Valley"
        );
        let sockets = vec![
            RawSocket { group: 0 },
            RawSocket { group: 0 },
            RawSocket { group: 0 },
            RawSocket { group: 0 },
            RawSocket { group: 0 },
            RawSocket { group: 0 },
        ];
        assert_eq!(max_socket_links(&sockets), 6);
        assert_eq!(
            extract_mageblood_flask_count(&[
                "Magic Utility Flasks cannot be Used".into(),
                "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you".into()
            ]),
            Some(4)
        );
    }

    #[test]
    fn parses_ggg_stash_json_with_php_quirks_folders_and_nulls() {
        let json = r#"{
            "numTabs": 3,
            "tabs": [
                {"n":"Currency","i":0,"id":"6dc270","type":"CurrencyStash","colour":{"r":124,"g":84,"b":54}},
                {"n":"DumpFolder","i":1,"id":"fld1","type":"Folder","colour":[]},
                {"n":"Delve","i":2,"id":"delve1","type":"DelveStash","colour":null,"hidden":false}
            ],
            "items": [
                {"id":"i1","name":"","typeLine":"Divine Orb","baseType":"Divine Orb","stackSize":12,"frameType":5,"ilvl":0,"sockets":null,"properties":null,"explicitMods":null}
            ]
        }"#;
        let (tabs, items) = parse_stash_response(json, 0, None).expect("resilient parse");
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0].name, "Currency");
        assert!(tabs[1].hidden, "Folder tabs must be marked hidden/non-trackable");
        assert!(tabs[2].colour.is_none());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].display_name, "Divine Orb");
        assert_eq!(items[0].stack_size, 12);
    }
}
