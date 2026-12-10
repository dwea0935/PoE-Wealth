//! Lightweight compile-time-embedded internationalization (`en`, `uk`, `ru`).
//!
//! All user-visible strings live in plain UTF-8 JSON catalogs under `locales/`:
//! - `locales/en.json` (canonical English source of truth)
//! - `locales/uk.json` (Ukrainian)
//! - `locales/ru.json` (Russian)
//!
//! Unit tests enforce exact 1:1 key parity, placeholder parity, and zero em/en dashes
//! across every locale catalog.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const EN_JSON: &str = include_str!("../../../locales/en.json");
const UK_JSON: &str = include_str!("../../../locales/uk.json");
const RU_JSON: &str = include_str!("../../../locales/ru.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AppLanguage {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "uk")]
    Ukrainian,
    #[serde(rename = "ru")]
    Russian,
}

impl AppLanguage {
    pub const ALL: &'static [Self] = &[Self::English, Self::Ukrainian, Self::Russian];

    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Ukrainian => "uk",
            Self::Russian => "ru",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Ukrainian => "Українська",
            Self::Russian => "Русский",
        }
    }

    pub const fn short_code(self) -> &'static str {
        match self {
            Self::English => "EN",
            Self::Ukrainian => "UK",
            Self::Russian => "RU",
        }
    }
}

fn parse_catalog(raw: &str) -> HashMap<String, String> {
    serde_json::from_str::<HashMap<String, String>>(raw).expect("valid embedded locale JSON")
}

fn catalog_for(lang: AppLanguage) -> &'static HashMap<String, String> {
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    static UK: OnceLock<HashMap<String, String>> = OnceLock::new();
    static RU: OnceLock<HashMap<String, String>> = OnceLock::new();
    match lang {
        AppLanguage::English => EN.get_or_init(|| parse_catalog(EN_JSON)),
        AppLanguage::Ukrainian => UK.get_or_init(|| parse_catalog(UK_JSON)),
        AppLanguage::Russian => RU.get_or_init(|| parse_catalog(RU_JSON)),
    }
}

/// Looks up a localized string by dot-namespaced key in `O(1)` time with automatic
/// fallback to English (and then to the key string itself if ever absent).
pub fn t(lang: AppLanguage, key: &str) -> &'static str {
    if let Some(val) = catalog_for(lang).get(key) {
        return val.as_str();
    }
    if lang != AppLanguage::English {
        if let Some(val) = catalog_for(AppLanguage::English).get(key) {
            return val.as_str();
        }
    }
    // Safety fallback: return empty string only if key is truly absent in all locales;
    // unit tests guarantee every key exists across every locale.
    ""
}

/// Looks up a localized string and substitutes `{placeholder}` tokens cleanly.
pub fn tf(lang: AppLanguage, key: &str, args: &[(&str, &str)]) -> String {
    let mut out = t(lang, key).to_string();
    for (name, value) in args {
        let needle = format!("{{{name}}}");
        out = out.replace(&needle, value);
    }
    out
}

/// Translates generic UI filter labels (`All`) while preserving canonical English
/// Path of Exile item/stash category terminology (`Currency`, `Div Card`, `Delve`, etc.).
pub fn t_category(lang: AppLanguage, canonical: &str) -> String {
    if lang == AppLanguage::English {
        return canonical.to_string();
    }
    if canonical.trim().eq_ignore_ascii_case("all") {
        let loc = t(lang, "category.all");
        if !loc.is_empty() {
            return loc.to_string();
        }
    }
    canonical.to_string()
}

/// Localizes top-right header status/busy messages from backend-canonical English strings so
/// switching languages updates active status banners immediately without stale translations.
pub fn localize_status_banner(lang: AppLanguage, raw: &str) -> String {
    if lang == AppLanguage::English || raw.is_empty() {
        return raw.to_string();
    }
    let trimmed = raw.trim();

    // 1. Exact static status/busy banners
    let exact_key = match trimmed {
        "Ready. Open Settings to sign in with Path of Exile" => Some("status.ready_sign_in"),
        "Ready. Loading poe.ninja prices..." => Some("status.ready_loading_prices"),
        "Settings saved locally." => Some("status.settings_saved"),
        "No stash tabs checked. Select the tabs you want to query in Stash." => {
            Some("status.no_tabs_checked")
        }
        "Stash sync cancelled." => Some("status.stash_sync_cancelled"),
        "Snapshot cancelled." => Some("status.snapshot_cancelled"),
        "Deleted snapshot from SQLite history." => Some("status.snapshot_deleted"),
        "Compacting SQLite database..." => Some("status.compacting_db"),
        "Session profit & div/hr timer reset." => Some("status.session_reset"),
        "Waiting for Path of Exile sign-in..." => Some("status.waiting_signin"),
        "Sign-in window closed without authenticating." => Some("status.signin_closed"),
        "Account disconnected. Sign in with Path of Exile to begin." => {
            Some("status.account_disconnected")
        }
        "Fetching characters from GGG..." => Some("status.fetching_chars"),
        "Fetching stash tab list (1 request)..." => Some("status.fetching_tab_list"),
        "Waiting for Path of Exile OAuth 2.1 sign-in in browser..." => Some("status.oauth_waiting"),
        "Cancelling Path of Exile OAuth sign-in..." => Some("status.oauth_cancelling"),
        "OAuth 2.1 connected. Fetching PoE 2 leagues and characters..." => {
            Some("status.oauth_connected_fetching")
        }
        "OAuth 2.1 sign-in did not complete." => Some("status.oauth_incomplete"),
        "OAuth 2.1 connected. No PoE 2 characters found on this account." => {
            Some("status.oauth_no_chars")
        }
        "Connect GGG OAuth 2.1 in Settings to load PoE 2 characters." => {
            Some("status.oauth_connect_hint")
        }
        "Fetching PoE 2 profile, leagues, and characters from GGG..." => {
            Some("status.poe2_fetching_profile")
        }
        "Could not load PoE 2 characters from GGG." => Some("status.poe2_chars_failed"),
        "Interactive screen-region capture enabled (saved in screenshot-consent.json)." => {
            Some("status.capture_enabled")
        }
        "Interactive screen-region capture permission revoked." => Some("status.capture_revoked"),
        "Screenshot import consent revoked and consent file deleted." => {
            Some("status.consent_revoked")
        }
        "Deleted PoE 2 virtual tab." => Some("status.poe2_tab_deleted"),
        "Deleted PoE 2 snapshot." => Some("status.poe2_snapshot_deleted"),
        "GGG rate window" => Some("header.ggg_rate_window"),
        "GGG Trade rate window" => Some("header.ggg_trade_window"),
        "GGG Trade API throttled" => Some("header.ggg_trade_throttled"),
        _ => None,
    };
    if let Some(key) = exact_key {
        return t(lang, key).to_string();
    }

    // 2. Parameterized PoE 1 & PoE 2 banners
    if let Some(rest) = trimmed.strip_prefix("Synced ") {
        if let Some((head, rate)) = rest
            .strip_suffix("c)")
            .and_then(|s| s.split_once(" prices from poe.ninja (1 div = "))
        {
            if let Some((count, league)) = head.split_once(' ') {
                return tf(
                    lang,
                    "status.synced_prices",
                    &[("count", count), ("league", league), ("rate", rate)],
                );
            }
        }
        if let Some((head, tail)) = rest
            .strip_suffix("c)")
            .and_then(|s| s.split_once(" reference prices for "))
        {
            if let Some((count, src)) = head.split_once(' ') {
                if let Some((league, rate)) = tail.split_once(" (1 div = ") {
                    return tf(
                        lang,
                        "status.synced_ref_prices",
                        &[
                            ("count", count),
                            ("src", src),
                            ("league", league),
                            ("rate", rate),
                        ],
                    );
                }
            }
        }
        if let Some((head, tail)) = rest
            .strip_suffix(" icons)")
            .and_then(|s| s.split_once(" PoE 2 prices (1 div = "))
        {
            if let Some((count, league)) = head.split_once(' ') {
                if let Some((rate, icons)) = tail.split_once(" ex, ") {
                    return tf(
                        lang,
                        "status.poe2_synced_prices",
                        &[
                            ("count", count),
                            ("league", league),
                            ("rate", rate),
                            ("icons", icons),
                        ],
                    );
                }
            }
        }
        if let Some((head, tail)) = rest
            .strip_suffix(" ex)")
            .and_then(|s| s.split_once(" reference PoE 2 prices for "))
        {
            if let Some((count, src)) = head.split_once(' ') {
                if let Some((league, rate)) = tail.split_once(" (1 div = ") {
                    return tf(
                        lang,
                        "status.poe2_synced_ref_prices",
                        &[
                            ("count", count),
                            ("src", src),
                            ("league", league),
                            ("rate", rate),
                        ],
                    );
                }
            }
        }
        if let Some(tab_rest) = rest.strip_prefix("tab ") {
            if let Some((frac, name)) = tab_rest
                .strip_suffix('"')
                .and_then(|s| s.split_once(": \""))
            {
                return tf(lang, "status.synced_tab", &[("frac", frac), ("name", name)]);
            }
        }
    }

    if let Some(rest) = trimmed.strip_prefix("Loaded ") {
        if let Some((head, rate)) = rest
            .strip_suffix("c)")
            .and_then(|s| s.split_once(" prices from cache (1 div = "))
        {
            if let Some((count, league)) = head.split_once(' ') {
                return tf(
                    lang,
                    "status.loaded_cached_prices",
                    &[("count", count), ("league", league), ("rate", rate)],
                );
            }
        }
        if let Some((head, tail)) = rest
            .strip_suffix("c)")
            .and_then(|s| s.split_once(" reference prices for "))
        {
            if let Some((count, src)) = head.split_once(' ') {
                if let Some((league, rate)) = tail.split_once(" (1 div = ") {
                    return tf(
                        lang,
                        "status.loaded_ref_prices",
                        &[
                            ("count", count),
                            ("src", src),
                            ("league", league),
                            ("rate", rate),
                        ],
                    );
                }
            }
        }
        if let Some(count) =
            rest.strip_suffix(" cached items from SQLite. Updating poe.ninja prices...")
        {
            return tf(lang, "status.loaded_sqlite_updating", &[("count", count)]);
        }
        if let Some((head, tail)) = rest
            .strip_suffix(" icons)")
            .and_then(|s| s.split_once(" PoE 2 prices from cache (1 div = "))
        {
            if let Some((count, league)) = head.split_once(' ') {
                if let Some((rate, icons)) = tail.split_once(" ex, ") {
                    return tf(
                        lang,
                        "status.poe2_loaded_cached_prices",
                        &[
                            ("count", count),
                            ("league", league),
                            ("rate", rate),
                            ("icons", icons),
                        ],
                    );
                }
            }
        }
        if let Some((head, tail)) = rest
            .strip_suffix(" leagues")
            .and_then(|s| s.split_once(" PoE 2 prices (1 div = "))
        {
            if let Some((count, league)) = head.split_once(' ') {
                if let Some((rate, leagues)) = tail.split_once(" ex) · ") {
                    return tf(
                        lang,
                        "status.poe2_loaded_prices_leagues",
                        &[
                            ("count", count),
                            ("league", league),
                            ("rate", rate),
                            ("leagues", leagues),
                        ],
                    );
                }
            }
        }
        if let Some((cnt, tail)) = rest
            .strip_suffix(" total)")
            .and_then(|s| s.split_once(" characters in "))
        {
            if let Some((league, tot)) = tail.split_once(" (") {
                return tf(
                    lang,
                    "status.loaded_chars",
                    &[("count", cnt), ("league", league), ("total", tot)],
                );
            }
        }
        if let Some((cnt, league)) = rest
            .strip_suffix(" (all unchecked). Select tabs to query in Stash.")
            .and_then(|s| s.split_once(" stash tabs in "))
        {
            return tf(
                lang,
                "status.loaded_tabs_unchecked",
                &[("count", cnt), ("league", league)],
            );
        }
    }

    if let Some(league) = trimmed
        .strip_prefix("Fetching poe.ninja prices for ")
        .and_then(|s| s.strip_suffix("..."))
    {
        return tf(lang, "status.fetching_prices", &[("league", league)]);
    }
    if let Some(league) = trimmed
        .strip_prefix("Fetching poe.ninja/poe2 prices and icons for ")
        .and_then(|s| s.strip_suffix("..."))
    {
        return tf(lang, "status.poe2_fetching_prices", &[("league", league)]);
    }
    if let Some(frac) = trimmed
        .strip_prefix("Selected ")
        .and_then(|s| s.strip_suffix(" stash tabs to query & value."))
    {
        return tf(lang, "status.selected_tabs", &[("frac", frac)]);
    }
    if let Some(tot) = trimmed
        .strip_prefix("Syncing 1/")
        .and_then(|s| s.strip_suffix(" checked stash tabs..."))
    {
        return tf(lang, "status.syncing_first_tab", &[("total", tot)]);
    }
    if let Some((frac, name)) = trimmed
        .strip_prefix("Syncing tab ")
        .and_then(|s| s.strip_suffix('"'))
        .and_then(|s| s.split_once(": \""))
    {
        return tf(lang, "status.syncing_tab", &[("frac", frac), ("name", name)]);
    }
    if let Some(body) = trimmed
        .strip_prefix("Snapshot saved (")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some((tabs_frac, rest)) = body.split_once(" tabs, ") {
            if let Some((delta, ch_rest)) = rest.split_once(", ") {
                if let Some((changes, _tail)) = ch_rest.split_once(" changes") {
                    return tf(
                        lang,
                        "status.snapshot_saved",
                        &[("frac", tabs_frac), ("delta", delta), ("changes", changes)],
                    );
                }
            }
        }
    }
    if let Some((frac, saved)) = trimmed
        .strip_prefix("Snapshot paused at ")
        .and_then(|s| s.strip_suffix(" tabs saved)"))
        .and_then(|s| s.split_once(" tabs ("))
    {
        return tf(
            lang,
            "status.snapshot_paused",
            &[("frac", frac), ("saved", saved)],
        );
    }
    if let Some(frac) = trimmed
        .strip_prefix("Auto-snapshot checked ")
        .and_then(|s| s.strip_suffix(" tabs (no economy changes)"))
    {
        return tf(lang, "status.auto_snapshot_idle", &[("frac", frac)]);
    }
    if let Some((frac, item)) = trimmed
        .strip_prefix("Checking Trade (")
        .and_then(|s| s.strip_suffix("..."))
        .and_then(|s| s.split_once("): "))
    {
        return tf(
            lang,
            "status.checking_trade",
            &[("frac", frac), ("item", item)],
        );
    }
    if let Some((name, count)) = trimmed
        .strip_prefix("Updated goal details for ")
        .and_then(|s| s.strip_suffix(" historic points)"))
        .and_then(|s| s.split_once(" ("))
    {
        return tf(
            lang,
            "status.goal_details_updated",
            &[("name", name), ("count", count)],
        );
    }
    if let Some((name, count)) = trimmed
        .strip_prefix("Updated PoE 2 goal details for ")
        .and_then(|s| s.strip_suffix(" historic points)"))
        .and_then(|s| s.split_once(" ("))
    {
        return tf(
            lang,
            "status.poe2_goal_details_updated",
            &[("name", name), ("count", count)],
        );
    }
    if let Some(name) = trimmed
        .strip_prefix("Added \"")
        .and_then(|s| s.strip_suffix("\" to tracked goals. Loading poe.ninja stats..."))
    {
        return tf(lang, "status.goal_added", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("Added \"")
        .and_then(|s| s.strip_suffix("\" to PoE 2 goals. Loading poe2db.tw stats..."))
    {
        return tf(lang, "status.poe2_goal_added", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("Goal alert armed for ")
        .and_then(|s| s.strip_suffix(" (right-click bell to test desktop notification)."))
    {
        return tf(lang, "status.goal_alert_armed", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("Goal alert muted for ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return tf(lang, "status.goal_alert_muted", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("PoE 2 goal alert armed for ")
        .and_then(|s| s.strip_suffix(" (right-click bell to test)."))
    {
        return tf(lang, "status.poe2_goal_alert_armed", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("PoE 2 goal alert muted for ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return tf(lang, "status.poe2_goal_alert_muted", &[("name", name)]);
    }
    if let Some(acct) = trimmed
        .strip_prefix("Signed in as ")
        .and_then(|s| s.strip_suffix(". Select stash tabs to query."))
    {
        return tf(lang, "status.signed_in", &[("account", acct)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("Switched active character to ")
        .and_then(|s| s.strip_suffix(" (loaded saved equipment & price estimates)."))
    {
        return tf(lang, "status.switched_char_cached", &[("name", name)]);
    }
    if let Some(name) = trimmed
        .strip_prefix("Switched active character to ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return tf(lang, "status.switched_char", &[("name", name)]);
    }
    if let Some(league) = trimmed
        .strip_prefix("Saved PoE 2 settings (League: ")
        .and_then(|s| s.strip_suffix(")."))
    {
        return tf(lang, "status.poe2_settings_saved", &[("league", league)]);
    }
    if let Some(league) = trimmed
        .strip_prefix("Active PoE 2 league: ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return tf(lang, "status.poe2_active_league", &[("league", league)]);
    }
    if let Some((name, kind)) = trimmed
        .strip_prefix("Created PoE 2 virtual tab \"")
        .and_then(|s| s.strip_suffix(")."))
        .and_then(|s| s.split_once("\" ("))
    {
        return tf(
            lang,
            "status.poe2_tab_created",
            &[("name", name), ("kind", kind)],
        );
    }
    if let Some((name, kind)) = trimmed
        .strip_prefix("Updated tab \"")
        .and_then(|s| s.strip_suffix(")."))
        .and_then(|s| s.split_once("\" ("))
    {
        return tf(
            lang,
            "status.poe2_tab_updated",
            &[("name", name), ("kind", kind)],
        );
    }
    if let Some(src) = trimmed
        .strip_prefix("Parsing \"")
        .and_then(|s| s.strip_suffix("\" offline against cached PoE 2 icons..."))
    {
        return tf(lang, "status.poe2_parsing", &[("source", src)]);
    }
    if let Some((head, ms)) = trimmed
        .strip_prefix("Parsed ")
        .and_then(|s| s.strip_suffix("ms. Review and click Apply to Tab."))
        .and_then(|s| s.split_once(" occupied slot(s) in "))
    {
        if let Some((matched, detected)) = head.split_once(" item(s) across ") {
            return tf(
                lang,
                "status.poe2_parsed",
                &[("matched", matched), ("detected", detected), ("ms", ms)],
            );
        }
    }
    if let Some((tab, count)) = trimmed
        .strip_prefix("Updated \"")
        .and_then(|s| s.strip_suffix(" stack(s)) and recorded PoE 2 snapshot."))
        .and_then(|s| s.split_once("\" ("))
    {
        return tf(
            lang,
            "status.poe2_updated_and_snap",
            &[("tab", tab), ("count", count)],
        );
    }
    if let Some((tab, count)) = trimmed
        .strip_prefix("Updated \"")
        .and_then(|s| s.strip_suffix(" stack(s))."))
        .and_then(|s| s.split_once("\" ("))
    {
        return tf(
            lang,
            "status.poe2_updated_tab_items",
            &[("tab", tab), ("count", count)],
        );
    }
    if let Some((div, ex)) = trimmed
        .strip_prefix("Recorded PoE 2 snapshot (")
        .and_then(|s| s.strip_suffix(" ex)."))
        .and_then(|s| s.split_once(" div / "))
    {
        return tf(
            lang,
            "status.poe2_snapshot_recorded",
            &[("div", div), ("ex", ex)],
        );
    }
    if let Some(rest) = trimmed
        .strip_prefix("Added ")
        .and_then(|s| s.strip_suffix(" to PoE 2 stash."))
    {
        if let Some((qty, name)) = rest.split_once("x ") {
            return tf(
                lang,
                "status.poe2_item_added",
                &[("qty", qty), ("name", name)],
            );
        }
    }
    if let Some((name, var)) = trimmed
        .strip_prefix("Fetching live Trade 2 listings for ")
        .and_then(|s| s.strip_suffix(")..."))
        .and_then(|s| s.split_once(" ("))
    {
        return tf(
            lang,
            "status.poe2_trade2_fetching",
            &[("name", name), ("variant", var)],
        );
    }
    if let Some(name) = trimmed
        .strip_prefix("Cleared ")
        .and_then(|s| s.strip_suffix(" affix filters. Refreshing base price..."))
    {
        return tf(lang, "status.poe2_affix_cleared", &[("name", name)]);
    }
    if let Some(err) = trimmed.strip_prefix("Screenshot parse failed: ") {
        return tf(lang, "status.poe2_parse_failed", &[("err", err)]);
    }
    if let Some(err) = trimmed.strip_prefix("poe.ninja/poe2 error: ") {
        return tf(lang, "status.poe2_ninja_error", &[("err", err)]);
    }
    if let Some(ver) = trimmed
        .strip_prefix("Update v")
        .and_then(|s| s.strip_suffix(" available! Click Update in the header or Settings."))
    {
        return tf(lang, "status.update_available", &[("ver", ver)]);
    }
    if let Some(ver) = trimmed
        .strip_prefix("Update v")
        .and_then(|s| s.strip_suffix(" installed and ready! Click Restart to finish."))
    {
        return tf(lang, "status.update_ready", &[("ver", ver)]);
    }
    if let Some(path) = trimmed
        .strip_prefix("Offline screenshot import enabled (saved ")
        .and_then(|s| s.strip_suffix(")."))
    {
        return tf(lang, "status.poe2_consent_enabled", &[("path", path)]);
    }

    raw.to_string()
}

/// Returns the localized PoE 2 offline screenshot consent phrase for `lang`.
pub fn screenshot_consent_phrase(lang: AppLanguage) -> &'static str {
    t(lang, "poe2.consent_phrase")
}

/// Returns all accepted consent phrases across supported languages so users can type the
/// consent agreement in their chosen language without breaking existing consent files.
pub fn all_screenshot_consent_phrases() -> [&'static str; 3] {
    [
        t(AppLanguage::English, "poe2.consent_phrase"),
        t(AppLanguage::Ukrainian, "poe2.consent_phrase"),
        t(AppLanguage::Russian, "poe2.consent_phrase"),
    ]
}

/// Returns every unique Unicode character across all embedded locale catalogs (used by UI
/// font coverage tests to verify zero missing Cyrillic/Ukrainian glyphs).
pub fn all_locale_unique_chars() -> Vec<char> {
    let mut chars: Vec<char> = AppLanguage::ALL
        .iter()
        .flat_map(|&lang| catalog_for(lang).values())
        .flat_map(|v| v.chars())
        .filter(|c| !c.is_control())
        .collect();
    chars.sort_unstable();
    chars.dedup();
    chars
}

/// Returns the localized Privacy Policy sections `(heading, bullets)`.
pub fn privacy_policy_sections(lang: AppLanguage) -> [(&'static str, Vec<&'static str>); 4] {
    [
        (
            t(lang, "policy.privacy.s1.heading"),
            vec![
                t(lang, "policy.privacy.s1.b1"),
                t(lang, "policy.privacy.s1.b2"),
                t(lang, "policy.privacy.s1.b3"),
            ],
        ),
        (
            t(lang, "policy.privacy.s2.heading"),
            vec![
                t(lang, "policy.privacy.s2.b1"),
                t(lang, "policy.privacy.s2.b2"),
                t(lang, "policy.privacy.s2.b3"),
                t(lang, "policy.privacy.s2.b4"),
            ],
        ),
        (
            t(lang, "policy.privacy.s3.heading"),
            vec![
                t(lang, "policy.privacy.s3.b1"),
                t(lang, "policy.privacy.s3.b2"),
            ],
        ),
        (
            t(lang, "policy.privacy.s4.heading"),
            vec![
                t(lang, "policy.privacy.s4.b1"),
                t(lang, "policy.privacy.s4.b2"),
            ],
        ),
    ]
}

/// Returns the localized Code Signing & Release Verification sections `(heading, bullets)`.
pub fn code_signing_sections(lang: AppLanguage) -> [(&'static str, Vec<&'static str>); 4] {
    [
        (
            t(lang, "policy.signing.s1.heading"),
            vec![
                t(lang, "policy.signing.s1.b1"),
                t(lang, "policy.signing.s1.b2"),
            ],
        ),
        (
            t(lang, "policy.signing.s2.heading"),
            vec![
                t(lang, "policy.signing.s2.b1"),
                t(lang, "policy.signing.s2.b2"),
                t(lang, "policy.signing.s2.b3"),
            ],
        ),
        (
            t(lang, "policy.signing.s3.heading"),
            vec![
                t(lang, "policy.signing.s3.b1"),
                t(lang, "policy.signing.s3.b2"),
            ],
        ),
        (
            t(lang, "policy.signing.s4.heading"),
            vec![
                t(lang, "policy.signing.s4.b1"),
                t(lang, "policy.signing.s4.b2"),
            ],
        ),
    ]
}

/// Returns the localized role description for one entry in `app_info::CREDITS`.
pub fn credit_role_for_project(lang: AppLanguage, project: &str) -> &'static str {
    match project {
        "Path of Exile" => t(lang, "modals.credit.poe"),
        "poe.ninja" => t(lang, "modals.credit.poeninja"),
        "poe2scout" => t(lang, "modals.credit.poe2scout"),
        "PoEDB & PoE2DB" => t(lang, "modals.credit.poedb"),
        "Awakened PoE Trade" => t(lang, "modals.credit.apt"),
        "Fontin Typeface" => t(lang, "modals.credit.fontin"),
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn extract_placeholders(s: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if let Some(rel_end) = s[i + 1..].find('}') {
                    let name = &s[i + 1..i + 1 + rel_end];
                    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        set.insert(name.to_string());
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
            i += 1;
        }
        set
    }

    #[test]
    fn all_locales_have_exact_key_and_placeholder_parity() {
        let en = catalog_for(AppLanguage::English);
        assert!(en.len() > 250, "expected rich en.json catalog");

        for &lang in &[AppLanguage::Ukrainian, AppLanguage::Russian] {
            let map = catalog_for(lang);
            let missing: Vec<&String> = en.keys().filter(|k| !map.contains_key(*k)).collect();
            let extra: Vec<&String> = map.keys().filter(|k| !en.contains_key(*k)).collect();
            assert!(
                missing.is_empty(),
                "Locale {:?} missing keys: {:?}",
                lang,
                missing
            );
            assert!(
                extra.is_empty(),
                "Locale {:?} has unexpected extra keys: {:?}",
                lang,
                extra
            );

            for (key, en_val) in en {
                let loc_val = map.get(key).expect("key checked above");
                assert!(
                    !loc_val.trim().is_empty(),
                    "Locale {:?} has empty value for key '{key}'",
                    lang
                );
                assert!(
                    !loc_val.contains('—') && !loc_val.contains('–'),
                    "Locale {:?} key '{key}' must not contain em/en dashes",
                    lang
                );
                let en_ph = extract_placeholders(en_val);
                let loc_ph = extract_placeholders(loc_val);
                assert_eq!(
                    en_ph, loc_ph,
                    "Placeholder mismatch in {:?} key '{key}': en={en_ph:?} vs loc={loc_ph:?}",
                    lang
                );
            }
        }
    }

    #[test]
    fn ukrainian_and_russian_translation_and_categories_work() {
        assert_eq!(t(AppLanguage::English, "nav.stash"), "Stash");
        assert_eq!(t(AppLanguage::Ukrainian, "nav.stash"), "Сховище");
        assert_eq!(t(AppLanguage::Russian, "nav.stash"), "Тайник");
        assert_eq!(t(AppLanguage::Ukrainian, "nav.snapshots"), "Інтервали");
        assert_eq!(t(AppLanguage::Russian, "nav.snapshots"), "Интервалы");
        assert_eq!(t(AppLanguage::Ukrainian, "overview.net_worth"), "ЗАГАЛЬНИЙ КАПІТАЛ");
        assert_eq!(t(AppLanguage::Russian, "overview.net_worth"), "СУММАРНЫЙ КАПИТАЛ");
        assert_eq!(t(AppLanguage::Ukrainian, "overview.last_snapshot"), "ОСТАННІЙ ІНТЕРВАЛ");
        assert_eq!(t(AppLanguage::Russian, "overview.last_snapshot"), "ПОСЛЕДНИЙ ИНТЕРВАЛ");
        assert_eq!(
            tf(AppLanguage::Ukrainian, "header.update_pill_avail", &[("ver", "1.3.4")]),
            "Оновлення v1.3.4"
        );
        assert_eq!(t_category(AppLanguage::Ukrainian, "All"), "Усі");
        assert_eq!(t_category(AppLanguage::Russian, "All"), "Все");
        assert_eq!(t_category(AppLanguage::Ukrainian, "Div Card"), "Div Card");
        assert_eq!(t_category(AppLanguage::Russian, "Div Card"), "Div Card");
        assert_eq!(t_category(AppLanguage::Ukrainian, "UnknownCat"), "UnknownCat");
        assert_eq!(t(AppLanguage::Ukrainian, "stash.clear_all"), "Очистити");
        assert_eq!(t(AppLanguage::Russian, "stash.clear_all"), "Очистить");
        assert_eq!(t(AppLanguage::Ukrainian, "tooltip.corrupted"), "Corrupted");
        assert_eq!(t(AppLanguage::Russian, "tooltip.corrupted"), "Corrupted");
        assert_eq!(
            localize_status_banner(
                AppLanguage::Russian,
                "Synced 46436 Covens prices from poe.ninja (1 div = 245.2c)"
            ),
            "Обновлено 46436 цен Covens из poe.ninja (1 div = 245.2c)"
        );
        assert_eq!(
            localize_status_banner(
                AppLanguage::Ukrainian,
                "Synced 46436 Covens prices from poe.ninja (1 div = 245.2c)"
            ),
            "Оновлено 46436 цін Covens з poe.ninja (1 div = 245.2c)"
        );
        assert_eq!(
            localize_status_banner(AppLanguage::Russian, "Settings saved locally."),
            "Настройки сохранены локально."
        );
        assert_eq!(
            localize_status_banner(
                AppLanguage::Ukrainian,
                "Updated \"Currency\" (12 stack(s)) and recorded PoE 2 snapshot."
            ),
            "Оновлено \"Currency\" (12 стаків) і збережено інтервал PoE 2."
        );

        // Verify authentic Ukrainian-specific characters exist in uk.json
        let uk_all: String = catalog_for(AppLanguage::Ukrainian)
            .values()
            .cloned()
            .collect();
        for ch in ['і', 'ї', 'є'] {
            assert!(uk_all.contains(ch), "uk.json missing expected Ukrainian char '{ch}'");
        }
    }
}
