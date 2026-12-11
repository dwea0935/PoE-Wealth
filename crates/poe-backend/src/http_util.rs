//! Shared HTTP, GGG OAuth, GGG Trade rate-limited transport, URL normalization,
//! and single-flight async disk-cache helpers used across PoE 1 and PoE 2 backend clients.

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

use crate::app_info::{APP_VERSION, GGG_USER_AGENT, USER_AGENT};
use crate::config::{atomic_write_cache_bytes, leagues_cache_path};
use crate::rate_limit::GggRateLimiter;
use poe_core::league::POEWEALTH_ECONOMY_API_BASE;

pub const CLIENT_VERSION_HEADER: &str = "X-PoEWealth-Version";

static ECONOMY_UPGRADE_REQUIRED: OnceLock<parking_lot::Mutex<Option<String>>> = OnceLock::new();

/// Records that `poewealth.cc` requires a newer client version (`min_ver`) for live economy sync.
/// Once set, live economy callers stop polling and never fall back to hammering `poe.ninja`.
pub fn record_economy_upgrade_required(min_ver: &str) {
    let clean = min_ver.trim().trim_start_matches('v').to_string();
    let slot = ECONOMY_UPGRADE_REQUIRED.get_or_init(|| parking_lot::Mutex::new(None));
    *slot.lock() = Some(if clean.is_empty() {
        "latest".to_string()
    } else {
        clean
    });
}

/// Checks a server-advertised `min_supported_version` against the compiled `APP_VERSION`
/// and trips the upgrade gate if this binary is older than the baseline.
pub fn enforce_min_supported_version(min_ver: Option<&str>) -> bool {
    let Some(min_s) = min_ver.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if crate::updater::is_newer_version(min_s, APP_VERSION) {
        record_economy_upgrade_required(min_s);
        true
    } else {
        false
    }
}

/// Returns `Some(min_version)` if `poewealth.cc` has flagged this client build as obsolete.
pub fn economy_upgrade_required() -> Option<String> {
    ECONOMY_UPGRADE_REQUIRED
        .get()
        .and_then(|m| m.lock().clone())
}

pub fn economy_upgrade_required_error(min_ver: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "Update required: PoE Wealth v{min_ver}+ is required for live market prices. Open Settings -> Check for Updates."
    )
}

/// Normalizes a PoE CDN asset URL (handling protocol-relative, root-relative, and bare paths).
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

/// Fetches a JSON response body from a GGG OAuth 2.1 endpoint (`api.pathofexile.com`).
pub async fn get_oauth_text(
    client: &reqwest::Client,
    url: &str,
    access_token: &str,
    label: &str,
) -> Result<String> {
    let resp = client
        .get(url)
        .header("User-Agent", GGG_USER_AGENT)
        .timeout(Duration::from_secs(15))
        .bearer_auth(access_token)
        .send()
        .await
        .with_context(|| format!("Failed reaching {label}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("{label} returned HTTP {}", status.as_u16());
    }
    Ok(text)
}

/// Fetches and deserializes a JSON payload from a GGG OAuth 2.1 endpoint.
pub async fn get_oauth_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    access_token: &str,
    label: &str,
) -> Result<T> {
    let text = get_oauth_text(client, url, access_token, label).await?;
    serde_json::from_str(&text).with_context(|| format!("Invalid JSON from {label}"))
}

/// Performs a GGG Trade POST request paced through `limiter`, recording dynamic rate-limit headers.
pub async fn trade_post_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    limiter: &GggRateLimiter,
    url: &str,
    payload: &serde_json::Value,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    label: &str,
) -> Result<T> {
    if !limiter.acquire_cancellable(cancel).await {
        bail!("Cancelled");
    }
    let resp = client
        .post(url)
        .header("User-Agent", GGG_USER_AGENT)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .timeout(timeout)
        .json(payload)
        .send()
        .await
        .with_context(|| format!("{label} request failed"))?;
    let status = resp.status();
    limiter.record_response_headers(resp.headers(), status.as_u16());
    if status.as_u16() == 429 {
        let wait_s = limiter.snapshot().waiting_secs.ceil() as u64;
        if wait_s > 0 {
            bail!("{label} rate limited (429, wait {wait_s}s)");
        }
        bail!("{label} rate limited (429)");
    }
    if !status.is_success() {
        let txt = resp.text().await.unwrap_or_default();
        bail!(
            "{label} HTTP {status}: {}",
            txt.chars().take(160).collect::<String>()
        );
    }
    resp.json::<T>()
        .await
        .with_context(|| format!("Invalid {label} JSON"))
}

/// Performs a GGG Trade GET request paced through `limiter`, returning raw response text.
pub async fn trade_get_text(
    client: &reqwest::Client,
    limiter: &GggRateLimiter,
    url: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    label: &str,
) -> Result<String> {
    if !limiter.acquire_cancellable(cancel).await {
        bail!("Cancelled");
    }
    let resp = client
        .get(url)
        .header("User-Agent", GGG_USER_AGENT)
        .header("Accept", "application/json")
        .timeout(timeout)
        .send()
        .await
        .with_context(|| format!("{label} request failed"))?;
    let status = resp.status();
    limiter.record_response_headers(resp.headers(), status.as_u16());
    if status.as_u16() == 429 {
        let wait_s = limiter.snapshot().waiting_secs.ceil() as u64;
        if wait_s > 0 {
            bail!("{label} rate limited (429, wait {wait_s}s)");
        }
        bail!("{label} rate limited (429)");
    }
    if !status.is_success() {
        bail!("{label} HTTP {status}");
    }
    resp.text()
        .await
        .with_context(|| format!("Failed reading {label} body"))
}

/// Performs a GGG Trade GET request paced through `limiter` and deserializes JSON.
pub async fn trade_get_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    limiter: &GggRateLimiter,
    url: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    label: &str,
) -> Result<T> {
    let body = trade_get_text(client, limiter, url, timeout, cancel, label).await?;
    serde_json::from_str(&body).with_context(|| format!("Invalid {label} JSON"))
}

/// Atomically writes serialized JSON bytes to `path` on a blocking thread (best-effort).
pub async fn write_cache_json_async<T: Serialize>(path: PathBuf, value: &T) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = atomic_write_cache_bytes(&path, &bytes);
        })
        .await;
    }
}

/// Reads and deserializes a JSON file synchronously (returning `None` on missing/corrupt files).
pub fn read_cache_json_sync<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Atomically writes a JSON file synchronously (best-effort).
pub fn write_cache_json_sync<T: Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        let _ = atomic_write_cache_bytes(path, &bytes);
    }
}

/// Single-flight in-memory + disk JSON cache used for Trade stats, Trade items, and Unique roll tables.
pub struct AsyncDiskCache<T> {
    slot: Arc<RwLock<Option<Arc<T>>>>,
    fetch_lock: Arc<Mutex<()>>,
}

impl<T> Clone for AsyncDiskCache<T> {
    fn clone(&self) -> Self {
        Self {
            slot: Arc::clone(&self.slot),
            fetch_lock: Arc::clone(&self.fetch_lock),
        }
    }
}

impl<T> Default for AsyncDiskCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> AsyncDiskCache<T> {
    pub fn new() -> Self {
        Self {
            slot: Arc::new(RwLock::new(None)),
            fetch_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Loads from memory, then disk via `try_parse_disk`, then async `fetch_fn` under a single-flight lock.
    /// Stores the fetched value in memory only when `should_cache(&val)` returns true.
    pub async fn get_or_load<DiskFn, FetchFn, Fut, ShouldCacheFn>(
        &self,
        cache_path: PathBuf,
        try_parse_disk: DiskFn,
        fetch_fn: FetchFn,
        should_cache: ShouldCacheFn,
    ) -> Result<Arc<T>>
    where
        DiskFn: FnOnce(&str) -> Option<T>,
        FetchFn: FnOnce(PathBuf) -> Fut,
        Fut: Future<Output = Result<T>>,
        ShouldCacheFn: FnOnce(&T) -> bool,
    {
        if let Some(existing) = self.slot.read().await.as_ref() {
            return Ok(Arc::clone(existing));
        }
        let _single = self.fetch_lock.lock().await;
        if let Some(existing) = self.slot.read().await.as_ref() {
            return Ok(Arc::clone(existing));
        }
        if let Ok(raw) = tokio::fs::read_to_string(&cache_path).await {
            if let Some(val) = try_parse_disk(&raw) {
                let arc_val = Arc::new(val);
                *self.slot.write().await = Some(Arc::clone(&arc_val));
                return Ok(arc_val);
            }
        }
        let fetched = fetch_fn(cache_path).await?;
        let cacheable = should_cache(&fetched);
        let arc_val = Arc::new(fetched);
        if cacheable {
            *self.slot.write().await = Some(Arc::clone(&arc_val));
        }
        Ok(arc_val)
    }
}

/// Outcome of a conditional HTTP `GET` carrying `If-None-Match` and `X-PoEWealth-Version`.
#[derive(Debug, Clone)]
pub enum ConditionalJson<T> {
    Fresh { value: T, etag: Option<String> },
    NotModified,
    UpgradeRequired { min_version: Option<String> },
}

/// Fetches JSON over HTTPS with `X-PoEWealth-Version` and optional `If-None-Match` (`ETag`).
/// Returns `Ok(ConditionalJson::NotModified)` on HTTP 304 without downloading a body, and
/// `Ok(ConditionalJson::UpgradeRequired)` on HTTP 426 so callers do not fall back to upstream.
pub async fn get_json_conditional<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    prev_etag: Option<&str>,
    timeout: Duration,
) -> Result<ConditionalJson<T>> {
    let mut req = client
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header(CLIENT_VERSION_HEADER, APP_VERSION)
        .header("Accept", "application/json")
        .timeout(timeout);
    if let Some(tag) = prev_etag.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("If-None-Match", tag);
    }
    let resp = req
        .send()
        .await
        .with_context(|| format!("HTTP GET failed for {url}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(ConditionalJson::NotModified);
    }
    if status == reqwest::StatusCode::UPGRADE_REQUIRED {
        let min_version = resp
            .headers()
            .get("x-min-supported-version")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        record_economy_upgrade_required(min_version.as_deref().unwrap_or("latest"));
        return Ok(ConditionalJson::UpgradeRequired { min_version });
    }
    if !status.is_success() {
        bail!("HTTP {} from {url}", status.as_u16());
    }
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let value = resp
        .json::<T>()
        .await
        .with_context(|| format!("Invalid JSON from {url}"))?;
    Ok(ConditionalJson::Fresh { value, etag })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EconomyLeaguesPoe1Wire {
    #[serde(default)]
    pub current_challenge: Option<String>,
    #[serde(default)]
    pub official_active: Vec<String>,
    #[serde(default)]
    pub ninja_economy: Vec<String>,
    #[serde(default)]
    pub ninja_old_economy: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EconomyLeaguesPoe2Wire {
    #[serde(default)]
    pub current_challenge: Option<String>,
    #[serde(default)]
    pub all_leagues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomyLeaguesBundle {
    #[serde(default)]
    pub schema_v: u8,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    #[serde(default)]
    pub poe1: EconomyLeaguesPoe1Wire,
    #[serde(default)]
    pub poe2: EconomyLeaguesPoe2Wire,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskLeaguesCache {
    fetched_at: DateTime<Utc>,
    #[serde(default)]
    etag: Option<String>,
    bundle: EconomyLeaguesBundle,
}

static LEAGUES_FETCH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

/// Loads or refreshes the unified PoE 1 + PoE 2 public league catalog from
/// `https://poewealth.cc/api/economy/v1/leagues` with a 20-minute local disk cache and `ETag`
/// revalidation (1 tiny single-flight call shared across both games).
pub async fn fetch_cached_leagues_bundle(
    client: &reqwest::Client,
) -> Option<EconomyLeaguesBundle> {
    let lock = LEAGUES_FETCH_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().await;

    let path = leagues_cache_path();
    let disk: Option<DiskLeaguesCache> = read_cache_json_sync(&path);
    if let Some(ref cached) = disk {
        enforce_min_supported_version(cached.bundle.min_supported_version.as_deref());
        let age_mins = Utc::now().signed_duration_since(cached.fetched_at).num_minutes();
        if (0..=20).contains(&age_mins) && !cached.bundle.poe1.ninja_economy.is_empty() {
            return Some(cached.bundle.clone());
        }
    }

    let url = format!("{POEWEALTH_ECONOMY_API_BASE}/leagues");
    let prev_etag = disk.as_ref().and_then(|d| d.etag.as_deref());
    match get_json_conditional::<EconomyLeaguesBundle>(
        client,
        &url,
        prev_etag,
        Duration::from_secs(12),
    )
    .await
    {
        Ok(ConditionalJson::Fresh { value, etag }) => {
            enforce_min_supported_version(value.min_supported_version.as_deref());
            let record = DiskLeaguesCache {
                fetched_at: Utc::now(),
                etag,
                bundle: value.clone(),
            };
            write_cache_json_async(path, &record).await;
            Some(value)
        }
        Ok(ConditionalJson::NotModified) => {
            if let Some(mut cached) = disk {
                enforce_min_supported_version(cached.bundle.min_supported_version.as_deref());
                cached.fetched_at = Utc::now();
                let bundle = cached.bundle.clone();
                write_cache_json_async(path, &cached).await;
                Some(bundle)
            } else {
                None
            }
        }
        Ok(ConditionalJson::UpgradeRequired { .. }) => disk.map(|d| d.bundle),
        Err(_) => disk.map(|d| d.bundle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn economy_leagues_bundle_parses_min_supported_version() {
        let raw = r#"{
            "schema_v": 1,
            "updated_at": "2026-12-11T15:00:00Z",
            "min_supported_version": "1.3.6",
            "poe1": {"current_challenge": "Covens", "official_active": [], "ninja_economy": ["Covens"], "ninja_old_economy": []},
            "poe2": {"current_challenge": null, "all_leagues": ["Standard"]}
        }"#;
        let bundle: EconomyLeaguesBundle = serde_json::from_str(raw).unwrap();
        assert_eq!(bundle.min_supported_version.as_deref(), Some("1.3.6"));
        assert_eq!(CLIENT_VERSION_HEADER, "X-PoEWealth-Version");
    }
}
