//! AV-safe release update checker and Linux SHA-256 atomic self-updater.
//!
//! Security & AV posture:
//! - Both OSes only fetch public release metadata (`poewealth.cc/api/latest.json` with
//!   fallback to GitHub Releases API) when explicitly triggered or opted into in Settings.
//! - On Windows, `poe-wealth.exe` NEVER downloads archives/executables or overwrites itself
//!   (eliminating dropper/self-modifying AV heuristics); instead it guides the user to
//!   browser download or `winget upgrade Dwea.PoEWealth`.
//! - On Linux, the user can trigger an atomic self-update that downloads the official
//!   `.tar.gz` over HTTPS (`rustls`), verifies BOTH the archive SHA-256 and the extracted
//!   `poe-wealth` ELF binary SHA-256, `chmod 0755`, and atomically renames over the running
//!   executable path.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

use crate::app_info::{APP_VERSION, USER_AGENT};

pub const LATEST_JSON_URL: &str = "https://poewealth.cc/api/latest.json";
pub const GITHUB_LATEST_API_URL: &str =
    "https://api.github.com/repos/dwea0935/PoE-Wealth/releases/latest";
pub const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/dwea0935/PoE-Wealth/releases/latest";
pub const WINGET_PACKAGE_ID: &str = "Dwea.PoEWealth";
pub const WINGET_UPGRADE_CMD: &str = "winget upgrade Dwea.PoEWealth";

#[cfg(target_os = "linux")]
const MAX_UPDATE_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
#[cfg(any(target_os = "linux", test))]
const MAX_EXTRACTED_BIN_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdateInfo {
    pub version: String,
    pub tag: String,
    pub title: String,
    pub published_at: String,
    pub release_url: String,
    pub checksums_url: String,
    pub highlights: Vec<String>,
    pub windows_url: String,
    pub windows_sha256: Option<String>,
    pub windows_exe_sha256: Option<String>,
    pub linux_url: String,
    pub linux_sha256: Option<String>,
    pub linux_bin_sha256: Option<String>,
}

impl AvailableUpdateInfo {
    /// Returns the primary browser download URL for the current platform.
    pub fn platform_download_url(&self) -> &str {
        #[cfg(target_os = "windows")]
        let preferred = self.windows_url.as_str();
        #[cfg(not(target_os = "windows"))]
        let preferred = self.linux_url.as_str();

        if !preferred.is_empty() {
            preferred
        } else if !self.release_url.is_empty() {
            &self.release_url
        } else {
            GITHUB_RELEASES_PAGE_URL
        }
    }

    /// Returns the verified archive SHA-256 for the current platform, if published.
    pub fn platform_archive_sha256(&self) -> Option<&str> {
        #[cfg(target_os = "windows")]
        {
            self.windows_sha256.as_deref()
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.linux_sha256.as_deref()
        }
    }

    /// Returns the verified extracted binary SHA-256 for the current platform, if published.
    pub fn platform_binary_sha256(&self) -> Option<&str> {
        #[cfg(target_os = "windows")]
        {
            self.windows_exe_sha256.as_deref()
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.linux_bin_sha256.as_deref()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateInstallStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_at: String,
    },
    Available(Box<AvailableUpdateInfo>),
    Installing {
        version: String,
        stage: String,
    },
    ReadyToRestart {
        version: String,
        exe_path: PathBuf,
    },
    Error(String),
}

impl UpdateInstallStatus {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Installing { .. })
    }

    pub fn available_info(&self) -> Option<&AvailableUpdateInfo> {
        match self {
            Self::Available(info) => Some(info),
            _ => None,
        }
    }
}

/// Parses a `vMAJOR.MINOR.PATCH` or `MAJOR.MINOR.PATCH` string into a numeric tuple.
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` strictly when `candidate` represents a higher release version than `current`.
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_semver(candidate), parse_semver(current)) {
        (Some(cand), Some(curr)) => cand > curr,
        _ => false,
    }
}

/// Validates that a download or release URL belongs strictly to the official GitHub repository.
pub fn is_trusted_release_url(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("https://github.com/dwea0935/PoE-Wealth/releases/")
        || u.starts_with("https://objects.githubusercontent.com/")
}

fn normalize_sha256(raw: Option<&str>) -> Option<String> {
    let hex = raw?.trim().to_ascii_lowercase();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    let digest = crate::oauth::sha256(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug, Deserialize)]
struct SiteLatestJson {
    #[serde(default)]
    version: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    release_url: String,
    #[serde(default)]
    checksums_url: String,
    #[serde(default)]
    windows: Option<SiteAsset>,
    #[serde(default)]
    linux: Option<SiteAsset>,
    #[serde(default)]
    checksums: Vec<SiteChecksum>,
    #[serde(default)]
    highlights: Vec<String>,
    #[serde(default)]
    min_supported_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SiteAsset {
    #[serde(default)]
    url: String,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SiteChecksum {
    #[serde(default)]
    file: String,
    #[serde(default)]
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseJson {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAssetJson>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetJson {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

pub(crate) fn parse_site_latest_json(raw: &str) -> Result<AvailableUpdateInfo> {
    let doc: SiteLatestJson =
        serde_json::from_str(raw).context("Invalid JSON from poewealth.cc/api/latest.json")?;
    let version = if !doc.version.trim().is_empty() {
        doc.version.trim().trim_start_matches(['v', 'V']).to_string()
    } else {
        doc.tag.trim().trim_start_matches(['v', 'V']).to_string()
    };
    if parse_semver(&version).is_none() {
        bail!("Release feed missing valid semantic version");
    }
    let tag = if doc.tag.trim().is_empty() {
        format!("v{version}")
    } else {
        doc.tag.trim().to_string()
    };
    let lookup_sum = |filename: &str| -> Option<String> {
        doc.checksums
            .iter()
            .find(|c| c.file.trim().eq_ignore_ascii_case(filename))
            .and_then(|c| normalize_sha256(Some(&c.sha256)))
    };
    let windows_url = doc
        .windows
        .as_ref()
        .map(|a| a.url.trim().to_string())
        .filter(|u| is_trusted_release_url(u))
        .unwrap_or_default();
    let linux_url = doc
        .linux
        .as_ref()
        .map(|a| a.url.trim().to_string())
        .filter(|u| is_trusted_release_url(u))
        .unwrap_or_default();
    let release_url = if is_trusted_release_url(&doc.release_url) {
        doc.release_url.trim().to_string()
    } else {
        format!("https://github.com/dwea0935/PoE-Wealth/releases/tag/{tag}")
    };
    let checksums_url = if is_trusted_release_url(&doc.checksums_url) {
        doc.checksums_url.trim().to_string()
    } else {
        format!("https://github.com/dwea0935/PoE-Wealth/releases/download/{tag}/SHA256SUMS.txt")
    };
    let title = if !doc.title.trim().is_empty() {
        doc.title.trim().to_string()
    } else {
        doc.name.trim().to_string()
    };

    Ok(AvailableUpdateInfo {
        version,
        tag,
        title,
        published_at: doc.published_at.trim().to_string(),
        release_url,
        checksums_url,
        highlights: doc
            .highlights
            .into_iter()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .take(6)
            .collect(),
        windows_url,
        windows_sha256: doc
            .windows
            .as_ref()
            .and_then(|a| normalize_sha256(a.sha256.as_deref()))
            .or_else(|| lookup_sum("poe-wealth-windows-x86_64.zip")),
        windows_exe_sha256: lookup_sum("poe-wealth.exe"),
        linux_url,
        linux_sha256: doc
            .linux
            .as_ref()
            .and_then(|a| normalize_sha256(a.sha256.as_deref()))
            .or_else(|| lookup_sum("poe-wealth-linux-x86_64.tar.gz")),
        linux_bin_sha256: lookup_sum("poe-wealth"),
    })
}

pub(crate) fn parse_sha256sums_text(text: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(file) = parts.next() else { continue };
        if let Some(norm) = normalize_sha256(Some(hash)) {
            let clean_name = file.trim_start_matches('*').trim().to_ascii_lowercase();
            if !clean_name.is_empty() {
                map.insert(clean_name, norm);
            }
        }
    }
    map
}

fn parse_highlights_from_markdown(body: &str) -> Vec<String> {
    let mut in_highlights = false;
    let mut out = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("### ") {
            in_highlights = trimmed.eq_ignore_ascii_case("### Highlights");
            continue;
        }
        if in_highlights {
            if let Some(bullet) = trimmed.strip_prefix("- ") {
                let b = bullet.trim();
                if !b.is_empty() {
                    out.push(b.to_string());
                    if out.len() >= 6 {
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Checks `poewealth.cc/api/latest.json` (with fallback to GitHub Releases API) and returns
/// `Ok(Some(info))` when a strictly newer version than `APP_VERSION` is published, or `Ok(None)`
/// when the running build is already up to date.
pub async fn check_for_updates(client: &reqwest::Client) -> Result<Option<AvailableUpdateInfo>> {
    let info = fetch_latest_release_info(client).await?;
    if is_newer_version(&info.version, APP_VERSION) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

pub async fn fetch_latest_release_info(client: &reqwest::Client) -> Result<AvailableUpdateInfo> {
    match fetch_from_site_feed(client).await {
        Ok(info) => Ok(info),
        Err(site_err) => fetch_from_github_api(client).await.with_context(|| {
            format!("Release check failed (poewealth.cc: {site_err}; GitHub API fallback failed)")
        }),
    }
}

static SITE_LATEST_CACHE: std::sync::OnceLock<
    parking_lot::Mutex<Option<(String, AvailableUpdateInfo)>>,
> = std::sync::OnceLock::new();

async fn fetch_from_site_feed(client: &reqwest::Client) -> Result<AvailableUpdateInfo> {
    let cache = SITE_LATEST_CACHE.get_or_init(|| parking_lot::Mutex::new(None));
    let prev_etag = cache.lock().as_ref().map(|(etag, _)| etag.clone());
    let mut req = client
        .get(LATEST_JSON_URL)
        .header("User-Agent", USER_AGENT)
        .header(crate::http_util::CLIENT_VERSION_HEADER, APP_VERSION)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(12));
    if let Some(ref tag) = prev_etag {
        req = req.header("If-None-Match", tag.as_str());
    }
    let resp = req
        .send()
        .await
        .context("Failed connecting to poewealth.cc/api/latest.json")?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        if let Some((_, info)) = cache.lock().clone() {
            return Ok(info);
        }
    }
    if !status.is_success() {
        bail!("poewealth.cc returned HTTP {}", status.as_u16());
    }
    let new_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp.text().await.context("Failed reading latest.json body")?;
    if let Ok(doc) = serde_json::from_str::<SiteLatestJson>(&body) {
        crate::http_util::enforce_min_supported_version(doc.min_supported_version.as_deref());
    }
    let info = parse_site_latest_json(&body)?;
    if let Some(tag) = new_etag {
        *cache.lock() = Some((tag, info.clone()));
    }
    Ok(info)
}

async fn fetch_from_github_api(client: &reqwest::Client) -> Result<AvailableUpdateInfo> {
    let resp = client
        .get(GITHUB_LATEST_API_URL)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .context("Failed connecting to GitHub Releases API")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("GitHub Releases API returned HTTP {}", status.as_u16());
    }
    let rel: GitHubReleaseJson = resp
        .json()
        .await
        .context("Invalid JSON from GitHub Releases API")?;
    let version = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    if parse_semver(&version).is_none() {
        bail!("GitHub latest release missing valid semantic version tag");
    }
    let tag = rel.tag_name.trim().to_string();
    let find_asset = |name: &str| -> String {
        rel.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| a.browser_download_url.trim().to_string())
            .filter(|u| is_trusted_release_url(u))
            .unwrap_or_default()
    };
    let windows_url = find_asset("poe-wealth-windows-x86_64.zip");
    let linux_url = find_asset("poe-wealth-linux-x86_64.tar.gz");
    let checksums_url = find_asset("SHA256SUMS.txt");

    let mut sums = std::collections::HashMap::new();
    if !checksums_url.is_empty() {
        if let Ok(sum_resp) = client
            .get(&checksums_url)
            .header("User-Agent", USER_AGENT)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            if sum_resp.status().is_success() {
                if let Ok(text) = sum_resp.text().await {
                    if text.len() <= 16 * 1024 {
                        sums = parse_sha256sums_text(&text);
                    }
                }
            }
        }
    }

    let release_url = if is_trusted_release_url(&rel.html_url) {
        rel.html_url.trim().to_string()
    } else {
        format!("https://github.com/dwea0935/PoE-Wealth/releases/tag/{tag}")
    };

    Ok(AvailableUpdateInfo {
        version,
        tag,
        title: rel.name.trim().to_string(),
        published_at: rel.published_at.trim().to_string(),
        release_url,
        checksums_url,
        highlights: parse_highlights_from_markdown(&rel.body),
        windows_url,
        windows_sha256: sums.get("poe-wealth-windows-x86_64.zip").cloned(),
        windows_exe_sha256: sums.get("poe-wealth.exe").cloned(),
        linux_url,
        linux_sha256: sums.get("poe-wealth-linux-x86_64.tar.gz").cloned(),
        linux_bin_sha256: sums.get("poe-wealth").cloned(),
    })
}

/// Opens the folder containing the currently running `poe-wealth` executable in the OS file manager.
pub fn open_app_install_folder() -> Result<()> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow!("Executable has no parent folder"))?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if rc <= 32 {
            bail!("Failed opening app folder in Explorer (ShellExecuteW code {rc})");
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .context("Failed opening app folder via xdg-open")?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = dir;
        bail!("Opening the install folder is not supported on this platform")
    }
}

/// Extracts a single regular file matching `target_name` (by basename) from a `.tar.gz` archive
/// using pure-Rust POSIX USTAR parsing with header checksum verification and strict size bounds.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn extract_tar_gz_member(tar_gz_bytes: &[u8], target_name: &str) -> Result<Vec<u8>> {
    use flate2::read::GzDecoder;
    use std::io::Read;

    let mut decoder = GzDecoder::new(tar_gz_bytes);
    let mut header = [0u8; 512];
    let mut next_long_name: Option<String> = None;

    loop {
        if !read_exact_or_eof(&mut decoder, &mut header)? {
            break;
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }
        verify_tar_header_checksum(&header)?;

        let size = parse_tar_size(&header[124..136])?;
        if size > MAX_EXTRACTED_BIN_BYTES as u64 {
            bail!("Archive member exceeds maximum permitted size ({size} bytes)");
        }
        let typeflag = header[156];
        let raw_name = match next_long_name.take() {
            Some(long) => long,
            None => parse_tar_path(&header),
        };
        let padded_len = (size as usize).div_ceil(512) * 512;

        if typeflag == b'L' {
            let mut name_buf = vec![0u8; size as usize];
            decoder
                .read_exact(&mut name_buf)
                .context("Unexpected EOF reading GNU long filename")?;
            skip_bytes(&mut decoder, padded_len - size as usize)?;
            let nul_trimmed = name_buf
                .split(|&b| b == 0)
                .next()
                .unwrap_or(&name_buf);
            next_long_name = Some(String::from_utf8_lossy(nul_trimmed).into_owned());
            continue;
        }

        let is_regular = typeflag == 0 || typeflag == b'0';
        let basename = raw_name
            .trim_start_matches("./")
            .rsplit('/')
            .next()
            .unwrap_or("");

        if is_regular && basename == target_name {
            let mut out = vec![0u8; size as usize];
            decoder
                .read_exact(&mut out)
                .context("Unexpected EOF reading release binary from tar.gz")?;
            return Ok(out);
        }

        skip_bytes(&mut decoder, padded_len)?;
    }

    bail!("Release archive did not contain '{target_name}'")
}

#[cfg(any(target_os = "linux", test))]
fn read_exact_or_eof<R: std::io::Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = reader
            .read(&mut buf[filled..])
            .context("Failed reading decompressed tar stream")?;
        if n == 0 {
            if filled == 0 {
                return Ok(false);
            }
            bail!("Truncated tar header in release archive");
        }
        filled += n;
    }
    Ok(true)
}

#[cfg(any(target_os = "linux", test))]
fn skip_bytes<R: std::io::Read>(reader: &mut R, mut count: usize) -> Result<()> {
    let mut scratch = [0u8; 8192];
    while count > 0 {
        let step = count.min(scratch.len());
        reader
            .read_exact(&mut scratch[..step])
            .context("Unexpected EOF skipping tar archive entry")?;
        count -= step;
    }
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn verify_tar_header_checksum(header: &[u8; 512]) -> Result<()> {
    let stored = parse_tar_octal(&header[148..156])?;
    let mut unsigned_sum: u64 = 0;
    let mut signed_sum: i64 = 0;
    for (idx, &byte) in header.iter().enumerate() {
        let effective = if (148..156).contains(&idx) { b' ' } else { byte };
        unsigned_sum += effective as u64;
        signed_sum += (effective as i8) as i64;
    }
    if stored != unsigned_sum && (stored as i64) != signed_sum {
        bail!("Corrupt tar header checksum in release archive");
    }
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn parse_tar_octal(field: &[u8]) -> Result<u64> {
    let s = std::str::from_utf8(field)
        .context("Non-UTF8 octal field in tar header")?
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).context("Invalid octal value in tar header")
}

#[cfg(any(target_os = "linux", test))]
fn parse_tar_size(field: &[u8]) -> Result<u64> {
    if field.first().copied().unwrap_or(0) & 0x80 != 0 {
        let mut val: u64 = 0;
        for &b in &field[1..] {
            val = (val << 8) | (b as u64);
        }
        return Ok(val);
    }
    parse_tar_octal(field)
}

#[cfg(any(target_os = "linux", test))]
fn parse_tar_path(header: &[u8; 512]) -> String {
    let cstr = |slice: &[u8]| -> String {
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        String::from_utf8_lossy(&slice[..end]).into_owned()
    };
    let name = cstr(&header[0..100]);
    let prefix = if &header[257..262] == b"ustar" {
        cstr(&header[345..500])
    } else {
        String::new()
    };
    if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    }
}

/// Downloads the official Linux `.tar.gz`, verifies cryptographic SHA-256 checksums for BOTH
/// the archive and extracted `poe-wealth` ELF binary, `chmod 0755`, and atomically renames over
/// the currently running executable path.
#[cfg(target_os = "linux")]
pub async fn install_linux_atomic_update(
    client: &reqwest::Client,
    info: &AvailableUpdateInfo,
) -> Result<(String, PathBuf)> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    if !is_trusted_release_url(&info.linux_url) {
        bail!("Refusing update: Linux download URL is missing or outside official GitHub Releases.");
    }
    let expected_archive_sha = info
        .linux_sha256
        .as_deref()
        .ok_or_else(|| anyhow!("Refusing update: official Linux archive SHA-256 checksum is unavailable."))?;

    let raw_exe = std::env::current_exe().context("Could not resolve current executable path")?;
    let exe_path = std::fs::canonicalize(&raw_exe).unwrap_or(raw_exe);
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| anyhow!("Current executable has no parent directory"))?;

    // Probe write permission before downloading so read-only installs (e.g. /usr/bin) fail fast.
    let probe_path = exe_dir.join(format!(".poe-wealth.update.probe.{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
    {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe_path);
        }
        Err(err) => {
            bail!(
                "Install folder ({}) is not writable ({err}). Download the release in your browser or update via your package manager.",
                exe_dir.display()
            );
        }
    }

    let mut resp = client
        .get(&info.linux_url)
        .header("User-Agent", USER_AGENT)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .context("Failed downloading Linux release archive")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("Release download returned HTTP {}", status.as_u16());
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_UPDATE_ARCHIVE_BYTES as u64 {
            bail!("Release archive exceeds 64 MiB safety limit ({len} bytes)");
        }
    }

    let mut archive_bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .context("Interrupted while downloading Linux release archive")?
    {
        if archive_bytes.len().saturating_add(chunk.len()) > MAX_UPDATE_ARCHIVE_BYTES {
            bail!("Release archive exceeded 64 MiB safety limit while streaming");
        }
        archive_bytes.extend_from_slice(&chunk);
    }

    let actual_archive_sha = sha256_hex(&archive_bytes);
    if !actual_archive_sha.eq_ignore_ascii_case(expected_archive_sha) {
        bail!(
            "Archive SHA-256 mismatch! Expected {}, got {}. Aborted without modifying your binary.",
            expected_archive_sha,
            actual_archive_sha
        );
    }

    let elf_bytes = extract_tar_gz_member(&archive_bytes, "poe-wealth")?;
    if !elf_bytes.starts_with(b"\x7fELF") {
        bail!("Extracted poe-wealth binary is not a valid Linux ELF executable.");
    }
    if let Some(expected_bin_sha) = info.linux_bin_sha256.as_deref() {
        let actual_bin_sha = sha256_hex(&elf_bytes);
        if !actual_bin_sha.eq_ignore_ascii_case(expected_bin_sha) {
            bail!(
                "Extracted binary SHA-256 mismatch! Expected {}, got {}. Aborted without modifying your binary.",
                expected_bin_sha,
                actual_bin_sha
            );
        }
    }

    let tmp_path = exe_dir.join(format!(".poe-wealth.update.{}.tmp", std::process::id()));
    let write_res = (|| -> Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .context("Failed creating temporary update binary")?;
        f.write_all(&elf_bytes)
            .context("Failed writing new executable bytes")?;
        f.sync_all().context("Failed syncing new executable to disk")?;
        drop(f);
        std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755))
            .context("Failed marking updated executable as 0755")?;
        std::fs::rename(&tmp_path, &exe_path)
            .context("Failed atomically replacing poe-wealth executable")?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok((info.version.clone(), exe_path))
}

/// Spawns the newly installed Linux executable so the caller can close the old window immediately.
#[cfg(target_os = "linux")]
pub fn restart_current_executable(exe_path: &std::path::Path) -> Result<()> {
    std::process::Command::new(exe_path)
        .spawn()
        .with_context(|| format!("Failed launching updated binary at {}", exe_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_work() {
        assert_eq!(parse_semver("1.3.0"), Some((1, 3, 0)));
        assert_eq!(parse_semver("v1.3.1"), Some((1, 3, 1)));
        assert_eq!(parse_semver("V2.0.0-beta.1"), Some((2, 0, 0)));
        assert_eq!(parse_semver("not-a-version"), None);

        assert!(is_newer_version("1.3.1", "1.3.0"));
        assert!(is_newer_version("v1.4.0", "1.3.9"));
        assert!(is_newer_version("2.0.0", "1.9.9"));
        assert!(!is_newer_version("1.3.0", "1.3.0"));
        assert!(!is_newer_version("1.2.99", "1.3.0"));
    }

    #[test]
    fn trusted_release_url_blocks_untrusted_hosts() {
        assert!(is_trusted_release_url(
            "https://github.com/dwea0935/PoE-Wealth/releases/download/v1.3.0/poe-wealth-linux-x86_64.tar.gz"
        ));
        assert!(!is_trusted_release_url(
            "https://evil.example.com/poe-wealth-linux-x86_64.tar.gz"
        ));
        assert!(!is_trusted_release_url(
            "http://github.com/dwea0935/PoE-Wealth/releases/tag/v1.3.0"
        ));
    }

    #[test]
    fn parse_site_latest_json_extracts_both_archive_and_binary_hashes() {
        let sample = r#"{
            "version": "1.3.1",
            "tag": "v1.3.1",
            "title": "In-App Updates & Capture Area",
            "published_at": "2026-12-11T10:00:00Z",
            "release_url": "https://github.com/dwea0935/PoE-Wealth/releases/tag/v1.3.1",
            "checksums_url": "https://github.com/dwea0935/PoE-Wealth/releases/download/v1.3.1/SHA256SUMS.txt",
            "windows": {
                "url": "https://github.com/dwea0935/PoE-Wealth/releases/download/v1.3.1/poe-wealth-windows-x86_64.zip",
                "sha256": "1d7d8827772966b97025840108eac5de14a5aebb2af0d13b0f003f7227691210"
            },
            "linux": {
                "url": "https://github.com/dwea0935/PoE-Wealth/releases/download/v1.3.1/poe-wealth-linux-x86_64.tar.gz",
                "sha256": "22892a1da0852ffa99346354384259b19f11829a56f25ab38b0acd06b45b7035"
            },
            "checksums": [
                {"file": "poe-wealth.exe", "sha256": "9693cceeee5f14029c4820373c1d4c27133c28c0f8bfa74b1008937b4864b8be"},
                {"file": "poe-wealth", "sha256": "20c4ffb2dc33e667b30926ad648099f0e9897df8846b1e4f8db4fa4834b00cc0"}
            ],
            "highlights": ["Added Capture Area", "Added AV-safe updater"]
        }"#;

        let info = parse_site_latest_json(sample).expect("parse latest.json");
        assert_eq!(info.version, "1.3.1");
        assert_eq!(info.tag, "v1.3.1");
        assert_eq!(
            info.linux_sha256.as_deref(),
            Some("22892a1da0852ffa99346354384259b19f11829a56f25ab38b0acd06b45b7035")
        );
        assert_eq!(
            info.linux_bin_sha256.as_deref(),
            Some("20c4ffb2dc33e667b30926ad648099f0e9897df8846b1e4f8db4fa4834b00cc0")
        );
        assert_eq!(
            info.windows_exe_sha256.as_deref(),
            Some("9693cceeee5f14029c4820373c1d4c27133c28c0f8bfa74b1008937b4864b8be")
        );
        assert_eq!(info.highlights.len(), 2);
    }

    #[test]
    fn extract_tar_gz_member_extracts_verified_elf_from_ustar_archive() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        fn push_tar_entry(tar: &mut Vec<u8>, name: &str, data: &[u8]) {
            let mut hdr = [0u8; 512];
            hdr[..name.len()].copy_from_slice(name.as_bytes());
            hdr[100..108].copy_from_slice(b"0000755\0");
            hdr[108..116].copy_from_slice(b"0000000\0");
            hdr[116..124].copy_from_slice(b"0000000\0");
            let size_oct = format!("{:011o}\0", data.len());
            hdr[124..136].copy_from_slice(size_oct.as_bytes());
            hdr[136..148].copy_from_slice(b"00000000000\0");
            hdr[148..156].copy_from_slice(b"        ");
            hdr[156] = b'0';
            hdr[257..263].copy_from_slice(b"ustar\0");
            hdr[263..265].copy_from_slice(b"00");
            let csum: u32 = hdr.iter().map(|&b| b as u32).sum();
            let csum_oct = format!("{csum:06o}\0 ");
            hdr[148..156].copy_from_slice(csum_oct.as_bytes());
            tar.extend_from_slice(&hdr);
            tar.extend_from_slice(data);
            let pad = (512 - (data.len() % 512)) % 512;
            tar.extend(std::iter::repeat_n(0u8, pad));
        }

        let mut tar = Vec::new();
        push_tar_entry(&mut tar, "README.txt", b"hello release");
        let fake_elf = b"\x7fELF\x02\x01\x01\x00poe-wealth-test-binary-payload";
        push_tar_entry(&mut tar, "./poe-wealth", fake_elf);
        tar.extend(std::iter::repeat_n(0u8, 1024));

        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&tar).expect("write tar");
        let gz = enc.finish().expect("finish gzip");

        let extracted = extract_tar_gz_member(&gz, "poe-wealth").expect("extract poe-wealth");
        assert_eq!(extracted.as_slice(), fake_elf);
        assert_eq!(sha256_hex(&extracted), sha256_hex(fake_elf));
    }
}
