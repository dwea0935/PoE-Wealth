use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use poe_core::models::poe_item::CharacterSummary;

pub const GGG_OAUTH_API_BASE: &str = "https://api.pathofexile.com";
pub const GGG_TRADE2_LEAGUES_URL: &str = "https://www.pathofexile.com/api/trade2/data/leagues";
pub const POE2_NINJA_INDEX_URL: &str = "https://poe.ninja/poe2/api/data/index-state";

/// Authenticated GGG account identity shared across both Path of Exile 1 and Path of Exile 2.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GggAccountProfile {
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub locale: Option<String>,
}

/// Discovered Path of Exile 2 league catalog combining public GGG Trade 2 leagues,
/// `poe.ninja/poe2` economy leagues, and (when authenticated) GGG OAuth account leagues.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Poe2LeagueCatalog {
    pub current_challenge: Option<String>,
    pub all_leagues: Vec<String>,
}

/// Builds the ordered Path of Exile 2 league dropdown list:
/// 1. Leagues where the account actually has PoE 2 characters (active/challenge first, then highest-level).
/// 2. Current PoE 2 challenge league (if any).
/// 3. Active permanent PoE 2 leagues (`Standard`, `Hardcore`, SSF variants).
/// 4. Any remaining discovered account or public leagues.
pub fn build_poe2_sorted_league_list(
    catalog: &Poe2LeagueCatalog,
    characters: &[CharacterSummary],
    account_leagues: &[String],
    selected_league: &str,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_unique = |name: &str| {
        let t = name.trim();
        if !t.is_empty() && seen.insert(t.to_ascii_lowercase()) {
            out.push(t.to_string());
        }
    };

    // 1. Enumerated leagues that actually have PoE 2 characters on the account
    let mut char_leagues: Vec<(&str, bool, u32, usize)> = Vec::new();
    for ch in characters {
        let lg = ch.league.trim();
        if lg.is_empty() {
            continue;
        }
        if let Some(entry) = char_leagues
            .iter_mut()
            .find(|(name, _, _, _)| name.eq_ignore_ascii_case(lg))
        {
            entry.2 = entry.2.max(ch.level);
            entry.3 += 1;
        } else {
            let is_perm = is_permanent_poe2_league(lg);
            char_leagues.push((lg, is_perm, ch.level, 1));
        }
    }
    char_leagues.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.0.cmp(b.0))
    });
    for (lg, _, _, _) in char_leagues {
        push_unique(lg);
    }

    // 2. Current PoE 2 challenge league (when active)
    if let Some(ref chal) = catalog.current_challenge {
        push_unique(chal);
    }

    // 3. Authenticated account leagues from `/account/leagues/poe2`
    for lg in account_leagues {
        if !is_permanent_poe2_league(lg) {
            push_unique(lg);
        }
    }
    for lg in account_leagues {
        push_unique(lg);
    }

    // 4. Public active PoE 2 leagues from Trade 2 & poe.ninja/poe2
    for lg in &catalog.all_leagues {
        push_unique(lg);
    }

    // 5. Fallback baseline leagues + currently selected league
    push_unique("Standard");
    push_unique("Hardcore");
    if !selected_league.trim().is_empty() {
        push_unique(selected_league);
    }
    out
}

pub fn is_permanent_poe2_league(league: &str) -> bool {
    let l = league.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "standard" | "hardcore" | "ssf standard" | "ssf hardcore" | "solo self-found" | "hardcore ssf"
    )
}

/// Returns `true` when `league` is a player-hosted private league (e.g. `"... (PL88735)"`).
pub fn is_private_poe2_league(league: &str) -> bool {
    poe_core::league::is_private_league_name(league)
}

/// Parses GGG Trade 2 `/api/trade2/data/leagues` JSON into official active PoE 2 league IDs.
pub fn parse_trade2_leagues_json(body: &str) -> Result<Vec<String>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid GGG trade2 leagues JSON")?;
    let mut out = Vec::new();
    if let Some(arr) = root.get("result").and_then(|v| v.as_array()) {
        for item in arr {
            let realm = item.get("realm").and_then(|v| v.as_str()).unwrap_or("poe2");
            if !realm.eq_ignore_ascii_case("poe2") {
                continue;
            }
            if let Some(id) = item
                .get("id")
                .or_else(|| item.get("text"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(id)) {
                    out.push(id.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// Parses `poe.ninja/poe2/api/data/index-state` JSON into active PoE 2 economy leagues.
/// Uses `economyLeagues` only so private/community events in `buildLeagues` never pollute the
/// trade economy catalog or override `current_challenge`.
pub fn parse_poe2_ninja_index_leagues(body: &str) -> Result<Vec<String>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid poe.ninja PoE 2 index-state JSON")?;
    let mut out = Vec::new();
    if let Some(arr) = root.get("economyLeagues").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item
                .get("name")
                .or_else(|| item.get("displayName"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && !is_private_poe2_league(s))
            {
                if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
                    out.push(name.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// Fetches public live PoE 2 leagues from GGG Trade 2 and `poe.ninja/poe2` over the shared HTTP pool.
pub async fn fetch_poe2_public_leagues(client: &reqwest::Client) -> Result<Poe2LeagueCatalog> {
    let trade_fut = async {
        let resp = client
            .get(GGG_TRADE2_LEAGUES_URL)
            .header("User-Agent", crate::app_info::GGG_USER_AGENT)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let text = resp.text().await.ok()?;
        parse_trade2_leagues_json(&text).ok()
    };
    let ninja_fut = async {
        let resp = client
            .get(POE2_NINJA_INDEX_URL)
            .header("User-Agent", crate::app_info::USER_AGENT)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let text = resp.text().await.ok()?;
        parse_poe2_ninja_index_leagues(&text).ok()
    };

    let (trade_opt, ninja_opt) = tokio::join!(trade_fut, ninja_fut);
    let mut all = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    {
        let mut push = |lg: String| {
            let t = lg.trim();
            if !t.is_empty() && seen.insert(t.to_ascii_lowercase()) {
                all.push(t.to_string());
            }
        };
        for lg in trade_opt.unwrap_or_default() {
            push(lg);
        }
        for lg in ninja_opt.unwrap_or_default() {
            push(lg);
        }
    }
    if all.is_empty() {
        all.push("Standard".to_string());
        all.push("Hardcore".to_string());
    }
    let current_challenge = all
        .iter()
        .find(|lg| {
            let lc = lg.to_ascii_lowercase();
            !is_permanent_poe2_league(lg)
                && !is_private_poe2_league(lg)
                && !lc.starts_with("hc ")
                && !lc.starts_with("ssf ")
                && !lc.contains("hardcore")
        })
        .cloned();
    Ok(Poe2LeagueCatalog {
        current_challenge,
        all_leagues: all,
    })
}

/// Parses GGG OAuth `GET /character/poe2` JSON (`{"characters": [...]}`) into `CharacterSummary` rows.
pub fn parse_oauth_poe2_characters_json(body: &str) -> Result<Vec<CharacterSummary>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid GGG OAuth /character/poe2 JSON")?;
    if let Some(msg) = root
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
    {
        bail!("GGG OAuth /character/poe2 error: {msg}");
    }
    let arr = root
        .get("characters")
        .and_then(|v| v.as_array())
        .or_else(|| root.as_array())
        .ok_or_else(|| anyhow::anyhow!("Missing characters array in GGG OAuth response"))?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(name) = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let league = item
            .get("league")
            .and_then(|v| v.as_str())
            .unwrap_or("Standard")
            .trim()
            .to_string();
        let class = item
            .get("class")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let level = item
            .get("level")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        out.push(CharacterSummary {
            name: name.to_string(),
            league,
            class,
            level,
        });
    }
    out.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

/// Parses GGG OAuth `GET /account/leagues/poe2` JSON (`{"leagues": [...]}`) into league IDs.
pub fn parse_oauth_poe2_account_leagues_json(body: &str) -> Result<Vec<String>> {
    let root: serde_json::Value =
        serde_json::from_str(body).context("Invalid GGG OAuth /account/leagues/poe2 JSON")?;
    if let Some(msg) = root
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
    {
        bail!("GGG OAuth /account/leagues/poe2 error: {msg}");
    }
    let arr = root
        .get("leagues")
        .and_then(|v| v.as_array())
        .or_else(|| root.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in arr {
        let id = item
            .get("id")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(lg) = id {
            if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(lg)) {
                out.push(lg.to_string());
            }
        }
    }
    Ok(out)
}

/// Fetches the authenticated GGG account profile (`GET https://api.pathofexile.com/profile`).
pub async fn fetch_oauth_profile(
    client: &reqwest::Client,
    access_token: &str,
) -> Result<GggAccountProfile> {
    let resp = client
        .get(format!("{GGG_OAUTH_API_BASE}/profile"))
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .bearer_auth(access_token)
        .send()
        .await
        .context("Failed reaching GGG OAuth /profile")?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("GGG OAuth /profile returned HTTP {}", status.as_u16());
    }
    serde_json::from_str(&text).context("Invalid JSON from GGG OAuth /profile")
}

/// Fetches account-available PoE 2 leagues (`GET https://api.pathofexile.com/account/leagues/poe2`).
pub async fn fetch_oauth_poe2_account_leagues(
    client: &reqwest::Client,
    access_token: &str,
) -> Result<Vec<String>> {
    let resp = client
        .get(format!("{GGG_OAUTH_API_BASE}/account/leagues/poe2"))
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .bearer_auth(access_token)
        .send()
        .await
        .context("Failed reaching GGG OAuth /account/leagues/poe2")?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!(
            "GGG OAuth /account/leagues/poe2 returned HTTP {}",
            status.as_u16()
        );
    }
    parse_oauth_poe2_account_leagues_json(&text)
}

/// Fetches all Path of Exile 2 characters on the authenticated account
/// (`GET https://api.pathofexile.com/character/poe2`).
pub async fn fetch_oauth_poe2_characters(
    client: &reqwest::Client,
    access_token: &str,
) -> Result<Vec<CharacterSummary>> {
    let resp = client
        .get(format!("{GGG_OAUTH_API_BASE}/character/poe2"))
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .bearer_auth(access_token)
        .send()
        .await
        .context("Failed reaching GGG OAuth /character/poe2")?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!(
            "GGG OAuth /character/poe2 returned HTTP {}",
            status.as_u16()
        );
    }
    parse_oauth_poe2_characters_json(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_trade2_and_oauth_poe2_leagues_and_prioritizes_character_leagues() {
        let trade_json = r#"{"result":[
            {"id":"Dawn of the Hunt","realm":"poe2","text":"Dawn of the Hunt"},
            {"id":"Standard","realm":"poe2","text":"Standard"},
            {"id":"Hardcore","realm":"poe2","text":"Hardcore"}
        ]}"#;
        let trade_leagues = parse_trade2_leagues_json(trade_json).unwrap();
        assert_eq!(
            trade_leagues,
            vec!["Dawn of the Hunt", "Standard", "Hardcore"]
        );

        let chars_json = r#"{"characters":[
            {"name":"SparkMage","realm":"poe2","class":"Stormweaver","league":"Standard","level":91},
            {"name":"HuntressOne","realm":"poe2","class":"Amazon","league":"Dawn of the Hunt","level":88},
            {"name":"MonkTwo","realm":"poe2","class":"Invoker","league":"Dawn of the Hunt","level":95}
        ]}"#;
        let chars = parse_oauth_poe2_characters_json(chars_json).unwrap();
        assert_eq!(chars.len(), 3);
        assert_eq!(chars[0].name, "MonkTwo");
        assert_eq!(chars[0].level, 95);

        let acct_leagues = parse_oauth_poe2_account_leagues_json(
            r#"{"leagues":[{"id":"Dawn of the Hunt"},{"id":"SSF Dawn of the Hunt"},{"id":"Standard"},{"id":"Hardcore"}]}"#,
        )
        .unwrap();
        assert_eq!(acct_leagues.len(), 4);

        let catalog = Poe2LeagueCatalog {
            current_challenge: Some("Dawn of the Hunt".into()),
            all_leagues: trade_leagues,
        };
        let sorted = build_poe2_sorted_league_list(&catalog, &chars, &acct_leagues, "Standard");
        // Character leagues come first (challenge league with characters before Standard), then remaining leagues
        assert_eq!(sorted[0], "Dawn of the Hunt");
        assert_eq!(sorted[1], "Standard");
        assert!(sorted.contains(&"SSF Dawn of the Hunt".to_string()));
        assert!(sorted.contains(&"Hardcore".to_string()));
    }

    #[test]
    fn poe2_ninja_index_parser_ignores_private_build_leagues() {
        let index_json = r#"{
            "economyLeagues": [
                {"name": "Standard", "displayName": "Standard"},
                {"name": "Hardcore", "displayName": "Hardcore"}
            ],
            "buildLeagues": [
                {"name": "PoEasy Eve of Exile Full Release (PL88735)", "displayName": "PoEasy Eve of Exile Full Release (PL88735)"},
                {"name": "DESAFIO DOS NOOBS (PL88716)", "displayName": "DESAFIO DOS NOOBS (PL88716)"}
            ]
        }"#;
        let leagues = parse_poe2_ninja_index_leagues(index_json).unwrap();
        assert_eq!(leagues, vec!["Standard", "Hardcore"]);
        assert!(is_private_poe2_league(
            "PoEasy Eve of Exile Full Release (PL88735)"
        ));
        assert!(!is_private_poe2_league("Forbidden Rites"));
    }
}
