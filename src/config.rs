use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyRatePair {
    /// Currency being valued (e.g. "Divine Orb", "Mirror of Kalandra", "Hinekora's Lock")
    pub base: String,
    /// Currency to convert into (e.g. "Chaos Orb", "Divine Orb")
    pub quote: String,
}

pub fn default_currency_rate_pairs() -> Vec<CurrencyRatePair> {
    vec![
        CurrencyRatePair {
            base: "Divine Orb".to_string(),
            quote: "Chaos Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Mirror of Kalandra".to_string(),
            quote: "Divine Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Hinekora's Lock".to_string(),
            quote: "Divine Orb".to_string(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// Automatically sync all non-hidden, non-Folder stash tabs on "Sync Stash" (default true).
    #[serde(default = "default_true")]
    pub sync_all_tabs: bool,
    /// Tracked stash tab IDs used when `sync_all_tabs` is false.
    #[serde(default)]
    pub tracked_tab_ids: Vec<String>,
    /// Checked stash tab IDs displayed inside the `Stash & Bag` view (`None` = all tabs checked).
    /// Completely independent of `Overview` Top Holdings and global Net Worth.
    #[serde(default)]
    pub stash_view_tab_ids: Option<Vec<String>>,
    /// Minimum item total value in Chaos to include in totals/tables (filters out 0.1c noise).
    #[serde(default = "default_min_chaos")]
    pub min_item_chaos: f64,
    /// Automatically take a full-economy snapshot every N minutes (`0` = manual only, default `10`).
    #[serde(default = "default_auto_snapshot_mins")]
    pub auto_snapshot_mins: u32,
    /// Automatically refresh `poe.ninja` prices every N minutes (`0` = manual only, default `5`).
    #[serde(default = "default_auto_price_refresh_mins")]
    pub auto_price_refresh_mins: u32,
    /// Include equipped gear on character in net worth (default `false` — tracks liquid stash).
    #[serde(default)]
    pub include_equipped_gear: bool,
    /// Configurable currency conversion pairs displayed on the Overview Rates card (1 to 3 pairs).
    #[serde(default = "default_currency_rate_pairs")]
    pub currency_rate_pairs: Vec<CurrencyRatePair>,
}

fn default_realm() -> String {
    "pc".to_string()
}

fn default_min_chaos() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_auto_snapshot_mins() -> u32 {
    10
}

fn default_auto_price_refresh_mins() -> u32 {
    5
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
            sync_all_tabs: true,
            tracked_tab_ids: Vec::new(),
            stash_view_tab_ids: None,
            min_item_chaos: default_min_chaos(),
            auto_snapshot_mins: default_auto_snapshot_mins(),
            auto_price_refresh_mins: default_auto_price_refresh_mins(),
            include_equipped_gear: false,
            currency_rate_pairs: default_currency_rate_pairs(),
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("poe-wealth")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn session_key_path() -> PathBuf {
    app_data_dir().join("session.key")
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

#[derive(Debug, Clone, PartialEq)]
pub struct WindowGeometry {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: 1180.0,
            height: 740.0,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

pub fn parse_window_ini(raw: &str) -> WindowGeometry {
    let mut g = WindowGeometry::default();
    let mut in_window = true;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let sec = &trimmed[1..trimmed.len() - 1];
            in_window = sec.trim().eq_ignore_ascii_case("window");
            continue;
        }
        if !in_window {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "width" => {
                if let Ok(n) = val.parse::<f32>() {
                    if n.is_finite() {
                        g.width = n.clamp(860.0, 16384.0);
                    }
                }
            }
            "height" => {
                if let Ok(n) = val.parse::<f32>() {
                    if n.is_finite() {
                        g.height = n.clamp(560.0, 16384.0);
                    }
                }
            }
            "x" => {
                if let Ok(n) = val.parse::<f32>() {
                    if n.is_finite() && (-16384.0..=16384.0).contains(&n) {
                        g.x = Some(n);
                    }
                }
            }
            "y" => {
                if let Ok(n) = val.parse::<f32>() {
                    if n.is_finite() && (-16384.0..=16384.0).contains(&n) {
                        g.y = Some(n);
                    }
                }
            }
            "maximized" => {
                g.maximized = matches!(val.to_ascii_lowercase().as_str(), "true" | "1" | "yes");
            }
            _ => {}
        }
    }
    g
}

pub fn format_window_ini(g: &WindowGeometry) -> String {
    let mut out = String::from("[window]\n");
    out.push_str(&format!("width={}\n", g.width.round() as i32));
    out.push_str(&format!("height={}\n", g.height.round() as i32));
    if let Some(x) = g.x {
        out.push_str(&format!("x={}\n", x.round() as i32));
    }
    if let Some(y) = g.y {
        out.push_str(&format!("y={}\n", y.round() as i32));
    }
    out.push_str(&format!("maximized={}\n", g.maximized));
    out
}

pub fn load_window_ini() -> WindowGeometry {
    std::fs::read_to_string(window_ini_path())
        .map(|raw| parse_window_ini(&raw))
        .unwrap_or_default()
}

pub fn save_window_ini(g: &WindowGeometry) -> Result<()> {
    let dir = app_data_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("Failed creating {}", dir.display()))?;
    std::fs::write(window_ini_path(), format_window_ini(g))?;
    Ok(())
}

pub fn history_path() -> PathBuf {
    app_data_dir().join("net_worth_history.jsonl")
}

pub fn price_cache_path(league: &str) -> PathBuf {
    let safe: String = league
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    app_data_dir().join(format!("prices_{safe}.json"))
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let mut cfg = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
        .unwrap_or_default();

    if cfg.client_log_path.trim().is_empty() {
        if let Some(found) = guess_client_log_path() {
            cfg.client_log_path = found.to_string_lossy().into_owned();
        }
    }
    if cfg.league.trim().is_empty() {
        cfg.league = detect_default_league().unwrap_or_else(|| "Covens".to_string());
    }
    cfg
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let dir = app_data_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("Failed creating {}", dir.display()))?;
    let json = serde_json::to_string_pretty(cfg)?;
    std::fs::write(config_path(), json)?;
    Ok(())
}

/// Loads `POESESSID` from a dedicated `0600` file (kept out of `config.json` and never logged).
pub fn load_poesessid() -> String {
    std::fs::read_to_string(session_key_path())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// Persists `POESESSID` with owner-only (`0o600`) permissions on Unix.
pub fn save_poesessid(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    let dir = app_data_dir();
    std::fs::create_dir_all(&dir)?;
    let path = session_key_path();
    if trimmed.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    std::fs::write(&path, trimmed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Reads the user's current `leagueId` from Awakened PoE Trade's local config if present (read-only).
fn detect_default_league() -> Option<String> {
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
    let vdf_candidates = [
        home.join(".local/share/Steam/steamapps/libraryfolders.vdf"),
        home.join(".steam/steam/steamapps/libraryfolders.vdf"),
        home.join(
            ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/libraryfolders.vdf",
        ),
    ];

    let mut libs = Vec::new();
    for vdf_path in vdf_candidates {
        if let Ok(contents) = std::fs::read_to_string(&vdf_path) {
            for lib in parse_library_folders_vdf(&contents) {
                if !libs.contains(&lib) {
                    libs.push(lib);
                }
            }
        }
    }

    for root in [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ] {
        if !libs.contains(&root) {
            libs.push(root);
        }
    }
    libs
}

pub fn guess_client_log_path() -> Option<PathBuf> {
    let home = home_dir();
    let mut candidates: Vec<PathBuf> = discover_steam_libraries(&home)
        .into_iter()
        .map(|lib| lib.join("steamapps/common/Path of Exile/logs/Client.txt"))
        .collect();
    candidates.push(home.join(
        ".wine/drive_c/Program Files (x86)/Grinding Gear Games/Path of Exile/logs/Client.txt",
    ));

    let mut best: Option<(PathBuf, SystemTime)> = None;
    for path in candidates {
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                match &best {
                    Some((_, bt)) if mtime <= *bt => {}
                    _ => best = Some((path, mtime)),
                }
            }
        }
    }
    best.map(|(p, _)| p)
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
        };
        let ini = format_window_ini(&geom);
        let parsed = parse_window_ini(&ini);
        assert_eq!(parsed, geom);

        // Enforces minimum bounds on corrupt/tiny sizes
        let clamped = parse_window_ini("[window]\nwidth=100\nheight=50\nmaximized=false\n");
        assert_eq!(clamped.width, 860.0);
        assert_eq!(clamped.height, 560.0);
        assert!(clamped.x.is_none());
        assert!(!clamped.maximized);
    }
}
