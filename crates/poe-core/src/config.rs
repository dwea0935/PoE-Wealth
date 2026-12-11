use crate::i18n::AppLanguage;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyRatePair {
    /// Pay / source currency on the left (e.g. "Chaos Orb", "Divine Orb", "Exalted Orb")
    pub base: String,
    /// Target currency on the right (`X base -> 1 quote`, e.g. "Divine Orb", "Mirror of Kalandra")
    pub quote: String,
}

pub fn default_currency_rate_pairs() -> Vec<CurrencyRatePair> {
    vec![
        CurrencyRatePair {
            base: "Chaos Orb".to_string(),
            quote: "Divine Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Divine Orb".to_string(),
            quote: "Mirror of Kalandra".to_string(),
        },
        CurrencyRatePair {
            base: "Divine Orb".to_string(),
            quote: "Hinekora's Lock".to_string(),
        },
    ]
}

pub fn default_poe2_currency_rate_pairs() -> Vec<CurrencyRatePair> {
    vec![
        CurrencyRatePair {
            base: "Exalted Orb".to_string(),
            quote: "Divine Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Exalted Orb".to_string(),
            quote: "Chaos Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Divine Orb".to_string(),
            quote: "Mirror of Kalandra".to_string(),
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub account_name: String,
    pub character_name: String,
    pub league: String,
    #[serde(default = "default_realm")]
    pub realm: String,
    /// Optional explicit path to Path of Exile's `Client.txt`; auto-detected when empty.
    #[serde(default)]
    pub client_log_path: String,
    /// Legacy flag kept for config backwards compatibility; queried tabs are controlled by `tracked_tab_ids`.
    #[serde(default)]
    pub sync_all_tabs: bool,
    /// Authoritative list of checked stash tab IDs (controlled via `Stash & Bag` checkboxes)
    /// that are actually queried from GGG and included in valuation.
    #[serde(default)]
    pub tracked_tab_ids: Vec<String>,
    /// Legacy view filter kept for backwards config deserialization (superseded by `tracked_tab_ids`).
    #[serde(default)]
    pub stash_view_tab_ids: Option<Vec<String>>,
    /// Minimum item total value in Chaos to include in totals/tables (filters out 0.1c noise).
    #[serde(default = "default_min_chaos")]
    pub min_item_chaos: f64,
    /// Automatically take a full-economy snapshot every N minutes (`0` = manual only, default `30`).
    #[serde(default = "default_auto_snapshot_mins")]
    pub auto_snapshot_mins: u32,
    /// Automatically refresh economy prices every N minutes (`0` = manual only, default `15`).
    #[serde(default = "default_auto_price_refresh_mins")]
    pub auto_price_refresh_mins: u32,
    /// Include equipped gear on character in net worth (default `false` — tracks liquid stash).
    #[serde(default)]
    pub include_equipped_gear: bool,
    /// Configurable currency conversion pairs displayed on the Overview Rates card (1 to 3 pairs).
    #[serde(default = "default_currency_rate_pairs")]
    pub currency_rate_pairs: Vec<CurrencyRatePair>,
    /// Active Path of Exile 2 league (`"Standard"` until discovered or selected).
    #[serde(default = "default_poe2_league")]
    pub poe2_league: String,
    /// Active Path of Exile 2 character name.
    #[serde(default)]
    pub poe2_character_name: String,
    /// Optional explicit path to Path of Exile 2's `Client.txt`; auto-detected when empty.
    #[serde(default)]
    pub poe2_client_log_path: String,
    /// Configurable PoE 2 currency conversion pairs shown on the PoE 2 Overview Rates card (1 to 3 pairs).
    #[serde(default = "default_poe2_currency_rate_pairs")]
    pub poe2_currency_rate_pairs: Vec<CurrencyRatePair>,
    /// Tracks one-time migration of saved rate pairs from legacy right-to-left (`quote_per_base`)
    /// ordering to left-to-right (`pay_base -> 1 target_quote`) ordering.
    #[serde(default)]
    pub currency_rate_pairs_v2: bool,
    /// Opt-in startup check against `poewealth.cc/api/latest.json` for newer releases (default `false`).
    #[serde(default)]
    pub auto_check_updates: bool,
    /// Active UI language (`en`, `uk`, `ru`; default `en`).
    #[serde(default)]
    pub language: AppLanguage,
}

fn default_poe2_league() -> String {
    "Standard".to_string()
}

fn default_realm() -> String {
    "pc".to_string()
}

fn default_min_chaos() -> f64 {
    1.0
}

fn default_auto_snapshot_mins() -> u32 {
    30
}

fn default_auto_price_refresh_mins() -> u32 {
    15
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            account_name: String::new(),
            character_name: String::new(),
            league: detect_default_league().unwrap_or_else(|| "Covens".to_string()),
            realm: default_realm(),
            client_log_path: guess_client_log_path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            sync_all_tabs: false,
            tracked_tab_ids: Vec::new(),
            stash_view_tab_ids: None,
            min_item_chaos: default_min_chaos(),
            auto_snapshot_mins: default_auto_snapshot_mins(),
            auto_price_refresh_mins: default_auto_price_refresh_mins(),
            include_equipped_gear: false,
            currency_rate_pairs: default_currency_rate_pairs(),
            poe2_league: default_poe2_league(),
            poe2_character_name: String::new(),
            poe2_client_log_path: guess_poe2_client_log_path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            poe2_currency_rate_pairs: default_poe2_currency_rate_pairs(),
            currency_rate_pairs_v2: true,
            auto_check_updates: false,
            language: AppLanguage::English,
        }
    }
}

pub fn home_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(p) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            return PathBuf::from(p);
        }
        if let (Some(drv), Some(path)) = (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH")) {
            let mut combined = drv;
            combined.push(path);
            return PathBuf::from(combined);
        }
        std::env::temp_dir()
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
    }
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
        base.join("poe-wealth")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".config"));
        base.join("poe-wealth")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn session_key_path() -> PathBuf {
    app_data_dir().join("session.key")
}

pub fn oauth_tokens_path() -> PathBuf {
    app_data_dir().join("oauth-tokens.json")
}

pub fn screenshot_consent_path() -> PathBuf {
    app_data_dir().join("screenshot-consent.json")
}

pub const SCREENSHOT_CONSENT_PHRASE: &str =
    "I agree to allow PoE Wealth to read screenshots I provide";

/// Checks whether the user typed the required screenshot consent phrase in any supported
/// language (Unicode case-insensitive, tolerating extra whitespace and an optional trailing period).
pub fn screenshot_consent_matches(typed: &str) -> bool {
    let normalized = typed
        .trim()
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if normalized == SCREENSHOT_CONSENT_PHRASE.to_lowercase() {
        return true;
    }
    crate::i18n::all_screenshot_consent_phrases()
        .iter()
        .any(|phrase| normalized == phrase.to_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotConsent {
    pub schema_version: u32,
    pub accepted: bool,
    pub statement: String,
    pub accepted_at: String,
    pub app_version: String,
    pub scope: String,
    /// Opt-in flag granting PoE Wealth permission to launch an interactive OS screen-region
    /// capture when the user explicitly clicks `Capture Area`. Defaults to `false` for
    /// backwards compatibility with existing `screenshot-consent.json` files.
    #[serde(default)]
    pub screen_capture_allowed: bool,
}

/// Loads the user's persisted offline screenshot-import consent artifact from the config directory.
pub fn load_screenshot_consent() -> Option<ScreenshotConsent> {
    let raw = std::fs::read_to_string(screenshot_consent_path()).ok()?;
    let consent: ScreenshotConsent = serde_json::from_str(&raw).ok()?;
    if consent.accepted && screenshot_consent_matches(&consent.statement) {
        Some(consent)
    } else {
        None
    }
}

/// Persists the user's explicit screenshot-import consent artifact atomically alongside
/// `session.key` and `poe-wealth.db` with owner-only (`0o600`) permissions.
pub fn save_screenshot_consent(typed_statement: &str) -> Result<ScreenshotConsent> {
    if !screenshot_consent_matches(typed_statement) {
        anyhow::bail!("Please type the exact consent phrase to enable screenshot import.");
    }
    let consent = ScreenshotConsent {
        schema_version: 1,
        accepted: true,
        statement: SCREENSHOT_CONSENT_PHRASE.to_string(),
        accepted_at: chrono::Utc::now().to_rfc3339(),
        app_version: crate::app_info::APP_VERSION.to_string(),
        scope: "user_provided_screenshots_only_offline_local_processing".to_string(),
        screen_capture_allowed: false,
    };
    let json = serde_json::to_string_pretty(&consent)?;
    atomic_write_bytes(&screenshot_consent_path(), json.as_bytes(), true)?;
    Ok(consent)
}

/// Updates the interactive screen-region capture permission flag inside an already-accepted
/// `screenshot-consent.json` artifact atomically (`0o600`).
pub fn set_screen_capture_consent(allowed: bool) -> Result<ScreenshotConsent> {
    let mut consent = load_screenshot_consent().ok_or_else(|| {
        anyhow::anyhow!("Offline screenshot consent must be accepted before enabling Capture Area.")
    })?;
    consent.screen_capture_allowed = allowed;
    consent.scope = if allowed {
        "user_provided_screenshots_and_interactive_region_capture_offline_local_processing"
            .to_string()
    } else {
        "user_provided_screenshots_only_offline_local_processing".to_string()
    };
    let json = serde_json::to_string_pretty(&consent)?;
    atomic_write_bytes(&screenshot_consent_path(), json.as_bytes(), true)?;
    Ok(consent)
}

/// Revokes screenshot import consent by removing `screenshot-consent.json` from disk.
pub fn revoke_screenshot_consent() -> Result<()> {
    let path = screenshot_consent_path();
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

pub fn database_path() -> PathBuf {
    app_data_dir().join("poe-wealth.db")
}

pub fn window_ini_path() -> PathBuf {
    app_data_dir().join("config.ini")
}

pub fn icons_cache_dir() -> PathBuf {
    app_data_dir().join("icons")
}

pub fn trade_stats_cache_path() -> PathBuf {
    app_data_dir().join("trade-stats-cache.json")
}

pub fn trade_items_cache_path() -> PathBuf {
    app_data_dir().join("trade-items-cache.json")
}

pub fn unique_rolls_cache_path() -> PathBuf {
    app_data_dir().join("unique-rolls-cache.json")
}

pub const CANONICAL_TAB_KEYS: [&str; 6] = [
    "overview",
    "stash",
    "goals",
    "snapshots",
    "character",
    "settings",
];

pub fn default_tab_order() -> Vec<String> {
    CANONICAL_TAB_KEYS.iter().map(|s| (*s).to_string()).collect()
}

/// Ensures `tab_order` always contains every canonical tab key exactly once,
/// preserving user-chosen order while safely dropping unknown keys and appending any new ones.
pub fn normalize_tab_order(raw: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(CANONICAL_TAB_KEYS.len());
    for item in raw {
        let k = item.trim().to_ascii_lowercase();
        let canonical = match k.as_str() {
            "inventory" => "stash",
            other => other,
        };
        if CANONICAL_TAB_KEYS.contains(&canonical) && !out.iter().any(|x| x == canonical) {
            out.push(canonical.to_string());
        }
    }
    for key in CANONICAL_TAB_KEYS {
        if !out.iter().any(|x| x == key) {
            out.push(key.to_string());
        }
    }
    out
}

pub const DEFAULT_WINDOW_WIDTH: f32 = 1480.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 940.0;
pub const MIN_WINDOW_WIDTH: f32 = 1240.0;
pub const MIN_WINDOW_HEIGHT: f32 = 860.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    #[default]
    Poe1,
    Poe2,
}

impl GameMode {
    pub fn as_str(self) -> &'static str {
        match self {
            GameMode::Poe1 => "poe1",
            GameMode::Poe2 => "poe2",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "poe2" | "poe 2" | "2" => GameMode::Poe2,
            _ => GameMode::Poe1,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            GameMode::Poe1 => "PoE 1",
            GameMode::Poe2 => "PoE 2",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowGeometry {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
    pub tab_order: Vec<String>,
    pub game_mode: GameMode,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            x: None,
            y: None,
            maximized: false,
            tab_order: default_tab_order(),
            game_mode: GameMode::Poe1,
        }
    }
}

fn parse_finite_f32(val: &str) -> Option<f32> {
    val.parse::<f32>().ok().filter(|n| n.is_finite())
}

pub fn parse_window_ini(raw: &str) -> WindowGeometry {
    let mut g = WindowGeometry::default();
    let mut in_window = true;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(sec) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_window = sec.trim().eq_ignore_ascii_case("window");
            continue;
        }
        if !in_window {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let val = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "width" => {
                if let Some(n) = parse_finite_f32(val) {
                    g.width = n.clamp(MIN_WINDOW_WIDTH, 16384.0);
                }
            }
            "height" => {
                if let Some(n) = parse_finite_f32(val) {
                    g.height = n.clamp(MIN_WINDOW_HEIGHT, 16384.0);
                }
            }
            "x" => {
                g.x = parse_finite_f32(val).filter(|n| (-16384.0..=16384.0).contains(n));
            }
            "y" => {
                g.y = parse_finite_f32(val).filter(|n| (-16384.0..=16384.0).contains(n));
            }
            "maximized" => {
                g.maximized = matches!(val.to_ascii_lowercase().as_str(), "true" | "1" | "yes");
            }
            "tab_order" => {
                let parts: Vec<String> = val
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                g.tab_order = normalize_tab_order(&parts);
            }
            "game_mode" => {
                g.game_mode = GameMode::from_str_lossy(val);
            }
            _ => {}
        }
    }
    g
}

pub fn format_window_ini(g: &WindowGeometry) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(160);
    let _ = writeln!(out, "[window]");
    let _ = writeln!(out, "width={}", g.width.round() as i32);
    let _ = writeln!(out, "height={}", g.height.round() as i32);
    if let Some(x) = g.x {
        let _ = writeln!(out, "x={}", x.round() as i32);
    }
    if let Some(y) = g.y {
        let _ = writeln!(out, "y={}", y.round() as i32);
    }
    let _ = writeln!(out, "maximized={}", g.maximized);
    let _ = writeln!(
        out,
        "tab_order={}",
        normalize_tab_order(&g.tab_order).join(",")
    );
    let _ = writeln!(out, "game_mode={}", g.game_mode.as_str());
    out
}

pub fn load_window_ini() -> WindowGeometry {
    std::fs::read_to_string(window_ini_path())
        .map(|raw| parse_window_ini(&raw))
        .unwrap_or_default()
}

/// Writes `bytes` to a sibling temp file (created with `0o600` mode from birth on Unix when
/// Atomically writes `bytes` to `path` via a unique sibling `.tmp` file + `rename` so crashes
/// or concurrent writes never leave truncated or corrupted files.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8], owner_only_0600: bool) -> Result<()> {
    atomic_write_impl(path, bytes, owner_only_0600, true)
}

/// Atomically writes disposable cache bytes (`prices_*.json`, `trade_*.json`, icon blobs) via a
/// unique sibling `.tmp` file + `rename` without forcing an extra synchronous `fsync` barrier.
pub fn atomic_write_cache_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    atomic_write_impl(path, bytes, false, false)
}

fn atomic_write_impl(
    path: &Path,
    bytes: &[u8],
    owner_only_0600: bool,
    sync_disk: bool,
) -> Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);
    #[cfg(not(unix))]
    let _ = owner_only_0600;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Failed creating {}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("poe-wealth.cfg");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(if owner_only_0600 { 0o600 } else { 0o644 });
        }
        let mut f = opts.open(&tmp_path)?;
        #[cfg(unix)]
        if owner_only_0600 {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)?;
        f.flush()?;
        if sync_disk {
            let _ = f.sync_data();
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(rename_err) = std::fs::rename(&tmp_path, path) {
        #[cfg(target_os = "windows")]
        {
            let _ = std::fs::remove_file(path);
            if std::fs::rename(&tmp_path, path).is_ok() {
                return Ok(());
            }
        }
        let _ = std::fs::remove_file(&tmp_path);
        return Err(rename_err.into());
    }

    Ok(())
}

pub fn save_window_ini(g: &WindowGeometry) -> Result<()> {
    let text = format_window_ini(g);
    atomic_write_bytes(&window_ini_path(), text.as_bytes(), false)
}

pub fn history_path() -> PathBuf {
    app_data_dir().join("net_worth_history.jsonl")
}

fn sanitize_league_cache_key(league: &str) -> String {
    league
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

pub fn price_cache_path(league: &str) -> PathBuf {
    app_data_dir().join(format!("prices_{}.json", sanitize_league_cache_key(league)))
}

pub fn poe2_price_cache_path(league: &str) -> PathBuf {
    app_data_dir().join(format!(
        "poe2_prices_{}.json",
        sanitize_league_cache_key(league)
    ))
}

pub fn leagues_cache_path() -> PathBuf {
    app_data_dir().join("leagues_cache.json")
}

pub fn poe2_static_cache_path() -> PathBuf {
    app_data_dir().join("poe2_static_cache.json")
}

/// Parses `config.json` and migrates legacy v1 (`target -> pay`) currency rate pairs once into
/// left-to-right (`pay -> target`) order without ever inverting newly defaulted lists.
pub fn parse_and_migrate_config_json(raw: &str) -> Option<(AppConfig, bool)> {
    let raw_val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let mut cfg: AppConfig = serde_json::from_value(raw_val.clone()).ok()?;
    let mut migrated = false;
    if !cfg.currency_rate_pairs_v2 {
        let obj = raw_val.as_object();
        if obj.is_some_and(|m| m.contains_key("currencyRatePairs")) {
            for p in &mut cfg.currency_rate_pairs {
                std::mem::swap(&mut p.base, &mut p.quote);
            }
        }
        if obj.is_some_and(|m| m.contains_key("poe2CurrencyRatePairs")) {
            for p in &mut cfg.poe2_currency_rate_pairs {
                std::mem::swap(&mut p.base, &mut p.quote);
            }
        }
        cfg.currency_rate_pairs_v2 = true;
        migrated = true;
    }
    Some((cfg, migrated))
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let (mut cfg, migrated) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| parse_and_migrate_config_json(&s))
        .unwrap_or_else(|| (AppConfig::default(), false));

    if cfg.client_log_path.trim().is_empty() {
        if let Some(found) = guess_client_log_path() {
            cfg.client_log_path = found.to_string_lossy().into_owned();
        }
    }
    if cfg.poe2_client_log_path.trim().is_empty() {
        if let Some(found) = guess_poe2_client_log_path() {
            cfg.poe2_client_log_path = found.to_string_lossy().into_owned();
        }
    }
    if cfg.league.trim().is_empty() {
        cfg.league = detect_default_league().unwrap_or_else(|| "Covens".to_string());
    }
    if cfg.poe2_league.trim().is_empty() {
        cfg.poe2_league = default_poe2_league();
    }
    if migrated {
        let _ = save_config(&cfg);
    }
    cfg
}

/// Loads persisted GGG OAuth 2.1 tokens from a dedicated `0o600` file (never logged).
pub fn load_oauth_tokens() -> Option<crate::models::auth::OAuthTokenBundle> {
    let raw = std::fs::read_to_string(oauth_tokens_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Persists GGG OAuth 2.1 tokens atomically with owner-only (`0o600`) permissions.
pub fn save_oauth_tokens(bundle: Option<&crate::models::auth::OAuthTokenBundle>) -> Result<()> {
    let path = oauth_tokens_path();
    match bundle {
        None => {
            let _ = std::fs::remove_file(&path);
            Ok(())
        }
        Some(b) => {
            let json = serde_json::to_string_pretty(b)?;
            atomic_write_bytes(&path, json.as_bytes(), true)
        }
    }
}

/// Best-effort cross-platform auto-detection of Path of Exile 2's `logs/Client.txt`.
pub fn guess_poe2_client_log_path() -> Option<PathBuf> {
    guess_game_client_log_path("Path of Exile 2", false)
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let json = serde_json::to_string_pretty(cfg)?;
    atomic_write_bytes(&config_path(), json.as_bytes(), false)
}

/// Loads `POESESSID` from a dedicated `0600` file (kept out of `config.json` and never logged).
pub fn load_poesessid() -> String {
    std::fs::read_to_string(session_key_path())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Persists `POESESSID` atomically with owner-only (`0o600`) permissions from birth on Unix.
pub fn save_poesessid(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    let path = session_key_path();
    if trimmed.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    atomic_write_bytes(&path, trimmed.as_bytes(), true)
}

/// Reads the user's current `leagueId` from Awakened PoE Trade's local config if present (read-only).
fn detect_default_league() -> Option<String> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let apt_cfg = base
        .join("awakened-poe-trade")
        .join("apt-data")
        .join("config.json");
    let raw = std::fs::read_to_string(apt_cfg).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let league = val.get("leagueId")?.as_str()?.trim();
    if league.is_empty() {
        None
    } else {
        Some(league.to_string())
    }
}

pub fn parse_library_folders_vdf(vdf_text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in vdf_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("\"path\"") {
            let val = rest.trim();
            if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
                let raw = val[1..val.len() - 1].replace("\\\\", "\\");
                let pb = PathBuf::from(raw);
                if !paths.contains(&pb) {
                    paths.push(pb);
                }
            }
        }
    }
    paths
}

fn discover_steam_libraries(home: &Path) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    let default_roots: Vec<PathBuf> = {
        let _ = home;
        let mut roots = Vec::new();
        for env_key in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(pf) = std::env::var_os(env_key) {
                roots.push(PathBuf::from(pf).join("Steam"));
            }
        }
        for drive in ['C', 'D', 'E', 'F'] {
            roots.push(PathBuf::from(format!("{drive}:\\Program Files (x86)\\Steam")));
            roots.push(PathBuf::from(format!("{drive}:\\Steam")));
            roots.push(PathBuf::from(format!("{drive}:\\SteamLibrary")));
        }
        roots
    };
    #[cfg(not(target_os = "windows"))]
    let default_roots: Vec<PathBuf> = vec![
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];

    let mut libs = Vec::new();
    for root in &default_roots {
        let vdf_path = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(contents) = std::fs::read_to_string(&vdf_path) {
            for lib in parse_library_folders_vdf(&contents) {
                if !libs.contains(&lib) {
                    libs.push(lib);
                }
            }
        }
    }
    for root in default_roots {
        if !libs.contains(&root) {
            libs.push(root);
        }
    }
    libs
}

fn guess_game_client_log_path(game_dir: &str, include_poe1_extras: bool) -> Option<PathBuf> {
    let home = home_dir();
    let mut candidates: Vec<PathBuf> = discover_steam_libraries(&home)
        .into_iter()
        .map(|lib| {
            lib.join("steamapps")
                .join("common")
                .join(game_dir)
                .join("logs")
                .join("Client.txt")
        })
        .collect();

    #[cfg(target_os = "windows")]
    {
        for env_key in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(pf) = std::env::var_os(env_key) {
                let pf_path = PathBuf::from(pf);
                candidates.push(
                    pf_path
                        .join("Grinding Gear Games")
                        .join(game_dir)
                        .join("logs")
                        .join("Client.txt"),
                );
                if include_poe1_extras {
                    candidates.push(
                        pf_path
                            .join("Epic Games")
                            .join("PathOfExile")
                            .join("logs")
                            .join("Client.txt"),
                    );
                }
            }
        }
        for drive in ['C', 'D', 'E', 'F', 'G'] {
            for rel in [
                format!("Program Files (x86)\\Grinding Gear Games\\{game_dir}"),
                format!("Program Files\\Grinding Gear Games\\{game_dir}"),
                format!("Grinding Gear Games\\{game_dir}"),
                format!("Games\\{game_dir}"),
                game_dir.to_string(),
            ] {
                candidates.push(PathBuf::from(format!("{drive}:\\{rel}\\logs\\Client.txt")));
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    if include_poe1_extras {
        candidates.push(home.join(format!(
            ".wine/drive_c/Program Files (x86)/Grinding Gear Games/{game_dir}/logs/Client.txt"
        )));
    }

    let mut best: Option<(PathBuf, SystemTime)> = None;
    for path in candidates {
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(_, bt)| mtime > *bt) {
                    best = Some((path, mtime));
                }
            }
        }
    }
    best.map(|(p, _)| p)
}

pub fn guess_client_log_path() -> Option<PathBuf> {
    guess_game_client_log_path("Path of Exile", true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_window_config_ini() {
        let geom = WindowGeometry {
            width: 1420.0,
            height: 880.0,
            x: Some(2560.0),
            y: Some(64.0),
            maximized: true,
            tab_order: vec![
                "stash".to_string(),
                "goals".to_string(),
                "overview".to_string(),
                "character".to_string(),
                "snapshots".to_string(),
                "settings".to_string(),
            ],
            game_mode: GameMode::Poe2,
        };
        let ini = format_window_ini(&geom);
        let parsed = parse_window_ini(&ini);
        assert_eq!(parsed, geom);

        // Enforces minimum bounds on corrupt/tiny sizes and normalizes partial/duplicate tab orders
        let clamped = parse_window_ini(
            "[window]\nwidth=100\nheight=50\nmaximized=false\ntab_order=goals,goals,bogus,stash\n",
        );
        assert_eq!(clamped.width, MIN_WINDOW_WIDTH);
        assert_eq!(clamped.height, MIN_WINDOW_HEIGHT);
        assert_eq!(clamped.game_mode, GameMode::Poe1);
        let def = WindowGeometry::default();
        assert_eq!(def.width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(def.height, DEFAULT_WINDOW_HEIGHT);
        assert!(clamped.x.is_none());
        assert!(!clamped.maximized);
        assert_eq!(
            clamped.tab_order,
            vec![
                "goals",
                "stash",
                "overview",
                "snapshots",
                "character",
                "settings"
            ]
        );
    }

    #[test]
    fn atomic_write_sets_owner_only_permissions_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!(
            "poe-wealth-cfg-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let target = dir.join("session.key");
        atomic_write_bytes(&target, b"secret-token-123", true).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "secret-token-123");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        atomic_write_bytes(&target, b"updated-token-456", true).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "updated-token-456");
        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(entries.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_currency_rate_pairs_once_to_left_to_right_order() {
        // 1. Legacy v1 config with both PoE 1 and PoE 2 pairs explicitly saved
        let legacy_both = r#"{
            "accountName": "Exile#1234",
            "characterName": "Hero",
            "league": "Covens",
            "currencyRatePairs": [
                {"base": "Divine Orb", "quote": "Chaos Orb"},
                {"base": "Mirror of Kalandra", "quote": "Divine Orb"},
                {"base": "Hinekora's Lock", "quote": "Divine Orb"}
            ],
            "poe2CurrencyRatePairs": [
                {"base": "Divine Orb", "quote": "Exalted Orb"},
                {"base": "Chaos Orb", "quote": "Exalted Orb"},
                {"base": "Mirror of Kalandra", "quote": "Divine Orb"}
            ]
        }"#;
        let (cfg, migrated) = parse_and_migrate_config_json(legacy_both).unwrap();
        assert!(migrated);
        assert!(cfg.currency_rate_pairs_v2);
        assert_eq!(cfg.currency_rate_pairs, default_currency_rate_pairs());
        assert_eq!(
            cfg.poe2_currency_rate_pairs,
            default_poe2_currency_rate_pairs()
        );

        // 2. Older PoE 1-only config lacking `poe2CurrencyRatePairs` must NOT invert new PoE 2 defaults
        let legacy_p1_only = r#"{
            "accountName": "Exile#1234",
            "characterName": "Hero",
            "league": "Covens",
            "currencyRatePairs": [
                {"base": "Divine Orb", "quote": "Chaos Orb"}
            ]
        }"#;
        let (cfg2, migrated2) = parse_and_migrate_config_json(legacy_p1_only).unwrap();
        assert!(migrated2);
        assert_eq!(cfg2.currency_rate_pairs[0].base, "Chaos Orb");
        assert_eq!(cfg2.currency_rate_pairs[0].quote, "Divine Orb");
        assert_eq!(
            cfg2.poe2_currency_rate_pairs,
            default_poe2_currency_rate_pairs()
        );

        // 3. Re-parsing a migrated v2 config is a no-op
        let v2_json = serde_json::to_string(&cfg).unwrap();
        let (cfg3, migrated3) = parse_and_migrate_config_json(&v2_json).unwrap();
        assert!(!migrated3);
        assert_eq!(cfg3.currency_rate_pairs, cfg.currency_rate_pairs);
        assert_eq!(cfg3.poe2_currency_rate_pairs, cfg.poe2_currency_rate_pairs);

        // 4. Screenshot consent phrase validation
        assert!(screenshot_consent_matches(SCREENSHOT_CONSENT_PHRASE));
        assert!(screenshot_consent_matches(
            "  i agree to allow poe wealth to read screenshots i provide. "
        ));
        assert!(!screenshot_consent_matches("I agree"));
    }
}
