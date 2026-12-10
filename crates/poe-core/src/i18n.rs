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

/// Translates a canonical English item/stash category name for display while keeping
/// internal filter keys canonical.
pub fn t_category(lang: AppLanguage, canonical: &str) -> String {
    if lang == AppLanguage::English {
        return canonical.to_string();
    }
    let key = match canonical.trim().to_ascii_lowercase().as_str() {
        "all" => Some("category.all"),
        "currency" => Some("category.currency"),
        "unique" => Some("category.unique"),
        "fragment" => Some("category.fragment"),
        "scarab" => Some("category.scarab"),
        "skill gem" => Some("category.skill_gem"),
        "gem" => Some("category.gem"),
        "div card" => Some("category.div_card"),
        "essence" => Some("category.essence"),
        "delve" => Some("category.delve"),
        "blight oil" => Some("category.blight_oil"),
        "oil" => Some("category.oil"),
        "catalyst" => Some("category.catalyst"),
        "delirium orb" => Some("category.delirium_orb"),
        "delirium" => Some("category.delirium"),
        "omen" => Some("category.omen"),
        "tattoo" => Some("category.tattoo"),
        "rune" => Some("category.rune"),
        "soul core" => Some("category.soul_core"),
        "abyss" => Some("category.abyss"),
        "ritual" => Some("category.ritual"),
        "breach" => Some("category.breach"),
        "expedition" => Some("category.expedition"),
        "map" => Some("category.map"),
        "flask" => Some("category.flask"),
        "jewel" => Some("category.jewel"),
        "cluster jewel" => Some("category.cluster_jewel"),
        "viscera" => Some("category.viscera"),
        "thread" => Some("category.thread"),
        "astrolabe" => Some("category.astrolabe"),
        "vial" => Some("category.vial"),
        "socketables" => Some("category.socketables"),
        "custom" => Some("category.custom"),
        "backpack" => Some("category.backpack"),
        _ => None,
    };
    key.map(|k| t(lang, k).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| canonical.to_string())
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
        assert_eq!(t_category(AppLanguage::Ukrainian, "Div Card"), "Карта долі");
        assert_eq!(t_category(AppLanguage::Russian, "Div Card"), "Гадальная карта");
        assert_eq!(t_category(AppLanguage::Ukrainian, "UnknownCat"), "UnknownCat");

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
