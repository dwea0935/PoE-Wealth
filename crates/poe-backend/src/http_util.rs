//! Shared HTTP, GGG OAuth, GGG Trade rate-limited transport, URL normalization,
//! and single-flight async disk-cache helpers used across PoE 1 and PoE 2 backend clients.

use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

use crate::app_info::GGG_USER_AGENT;
use crate::config::atomic_write_cache_bytes;
use crate::rate_limit::GggRateLimiter;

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
