use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Compiled-in official GGG OAuth 2.1 Public Client ID for `poe-wealth`.
/// Empty until Grinding Gear Games issues the approved production Client ID.
pub const OFFICIAL_OAUTH_CLIENT_ID: &str = "";

pub const GGG_OAUTH_AUTHORIZE_URL: &str = "https://www.pathofexile.com/oauth/authorize";
pub const GGG_OAUTH_TOKEN_URL: &str = "https://www.pathofexile.com/oauth/token";

/// Official GGG OAuth 2.1 scopes powering unified PoE 1 + PoE 2 profile, leagues, and characters.
pub const GGG_OAUTH_SCOPES: &str = "account:profile account:leagues account:characters";

/// Returns the compiled-in official GGG OAuth 2.1 Public Client ID (empty until configured).
pub fn effective_client_id() -> String {
    OFFICIAL_OAUTH_CLIENT_ID.trim().to_string()
}

/// Persisted GGG OAuth 2.1 token bundle stored atomically with `0o600` owner-only permissions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthTokenBundle {
    pub client_id: String,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    pub expires_at: DateTime<Utc>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_uuid: String,
}

impl OAuthTokenBundle {
    pub fn is_access_valid(&self) -> bool {
        !self.access_token.trim().is_empty()
            && self.expires_at > Utc::now() + Duration::seconds(60)
    }

    pub fn can_refresh(&self) -> bool {
        !self.refresh_token.trim().is_empty() && !self.client_id.trim().is_empty()
    }
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    sub: Option<String>,
}

/// Pure-Rust FIPS 180-4 SHA-256 (zero external crypto crates, preserving pure-libc single binary).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// RFC 4648 URL-safe Base64 encoder without `=` padding (required by RFC 7636 PKCE).
pub fn encode_base64url_nopad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3f] as char);
        }
    }
    out
}

/// Fills `buf` with cryptographically strong OS entropy (`/dev/urandom` on Unix, `RtlGenRandom` on Windows).
fn fill_os_random(buf: &mut [u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut f = std::fs::File::open("/dev/urandom")
            .context("Failed opening /dev/urandom for OAuth PKCE entropy")?;
        f.read_exact(buf)
            .context("Failed reading OS entropy for OAuth PKCE")?;
        Ok(())
    }
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            fn SystemFunction036(random_buffer: *mut u8, random_buffer_length: u32) -> u8;
        }
        let ok = unsafe { SystemFunction036(buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            bail!("OS CSPRNG (SystemFunction036) failed generating OAuth PKCE entropy");
        }
        Ok(())
    }
}

/// Computes an RFC 7636 S256 PKCE `code_challenge` for `code_verifier`.
pub fn pkce_s256_challenge(code_verifier: &str) -> String {
    encode_base64url_nopad(&sha256(code_verifier.as_bytes()))
}

/// Builds the full GGG OAuth 2.1 PKCE authorization URL.
pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> String {
    format!(
        "{GGG_OAUTH_AUTHORIZE_URL}?client_id={}&response_type=code&scope={}&state={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256",
        urlencoding::encode(client_id),
        urlencoding::encode(GGG_OAUTH_SCOPES),
        urlencoding::encode(state),
        urlencoding::encode(redirect_uri),
        urlencoding::encode(code_challenge),
    )
}

/// Parses `(code, state, error)` from the first line of an HTTP GET loopback callback request.
pub fn parse_oauth_callback_request(
    http_req: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let first_line = http_req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = match path.split_once('?') {
        Some((_, q)) => q,
        None => return (None, None, None),
    };
    let mut code = None;
    let mut state = None;
    let mut err = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let dec = urlencoding::decode(v)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| v.to_string());
        match k {
            "code" => code = Some(dec),
            "state" => state = Some(dec),
            "error" | "error_description" if err.is_none() => err = Some(dec),
            _ => {}
        }
    }
    (code, state, err)
}

fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn open_system_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("Failed launching system browser via xdg-open")?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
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
            bail!("Failed launching system browser on Windows (ShellExecuteW code {rc})");
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .context("Failed launching system browser on macOS")?;
        Ok(())
    }
}

/// Executes the complete GGG OAuth 2.1 PKCE loopback authorization flow:
/// 1. Generates OS-random PKCE `code_verifier` (S256) and CSRF `state`.
/// 2. Starts a temporary `127.0.0.1` loopback HTTP callback listener.
/// 3. Opens the official `pathofexile.com/oauth/authorize` page in the user's browser.
/// 4. Validates `state` on callback and exchanges `code` at `pathofexile.com/oauth/token`.
pub async fn run_ggg_oauth_pkce_flow(
    client: &reqwest::Client,
    client_id: &str,
    cancel: Arc<AtomicBool>,
) -> Result<OAuthTokenBundle> {
    let cid = client_id.trim();
    if cid.is_empty() {
        bail!("Configure a GGG OAuth 2.1 Client ID first.");
    }

    let mut verifier_raw = [0u8; 32];
    let mut state_raw = [0u8; 16];
    fill_os_random(&mut verifier_raw)?;
    fill_os_random(&mut state_raw)?;
    let code_verifier = encode_base64url_nopad(&verifier_raw);
    let code_challenge = pkce_s256_challenge(&code_verifier);
    let expected_state = encode_base64url_nopad(&state_raw);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed binding localhost OAuth callback listener")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://localhost:{port}");
    let auth_url = build_authorize_url(cid, &redirect_uri, &expected_state, &code_challenge);
    open_system_browser(&auth_url)?;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);
    let auth_code = loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("OAuth sign-in cancelled.");
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            bail!("OAuth sign-in timed out after 3 minutes.");
        }
        let wait = (deadline - now).min(std::time::Duration::from_millis(350));
        match tokio::time::timeout(wait, listener.accept()).await {
            Err(_) => continue,
            Ok(Err(e)) => bail!("OAuth loopback accept error: {e}"),
            Ok(Ok((mut stream, _))) => {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req_text = String::from_utf8_lossy(&buf[..n]);
                let (code_opt, state_opt, err_opt) = parse_oauth_callback_request(&req_text);

                // Ignore browser favicon/preflight requests that carry no OAuth query parameters
                if code_opt.is_none() && err_opt.is_none() {
                    let _ = stream
                        .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }

                let (status_line, body_msg) = if let Some(ref e) = err_opt {
                    let safe_err = html_escape(e);
                    (
                        "HTTP/1.1 400 Bad Request",
                        format!("Path of Exile authorization failed: {safe_err}. You can close this tab."),
                    )
                } else if state_opt.as_deref() != Some(expected_state.as_str()) {
                    (
                        "HTTP/1.1 400 Bad Request",
                        "OAuth state verification failed. Please retry from PoE Wealth."
                            .to_string(),
                    )
                } else {
                    (
                        "HTTP/1.1 200 OK",
                        "Connected to PoE Wealth. You can close this browser tab and return to the app."
                            .to_string(),
                    )
                };
                let html = format!(
                    "<!doctype html><html><head><meta charset=\"utf-8\"><title>PoE Wealth</title>\
                     <style>body{{background:#0d0f14;color:#e6e1d6;font-family:sans-serif;display:flex;\
                     align-items:center;justify-content:center;height:100vh;margin:0;}}\
                     .box{{border:1px solid #8a6d3b;background:#141821;padding:24px 32px;border-radius:6px;\
                     max-width:460px;text-align:center;}}h2{{color:#d4a95b;margin:0 0 10px 0;}}</style>\
                     </head><body><div class=\"box\"><h2>PoE Wealth</h2><p>{body_msg}</p></div></body></html>"
                );
                let resp = format!(
                    "{status_line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;

                if let Some(err) = err_opt {
                    bail!("GGG OAuth authorization denied: {err}");
                }
                if state_opt.as_deref() != Some(expected_state.as_str()) {
                    bail!("GGG OAuth state mismatch (possible CSRF); sign-in aborted.");
                }
                break code_opt.ok_or_else(|| anyhow!("Missing authorization code in callback"))?;
            }
        }
    };

    exchange_oauth_code(client, cid, &auth_code, &redirect_uri, &code_verifier).await
}

async fn exchange_oauth_code(
    client: &reqwest::Client,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<OAuthTokenBundle> {
    let resp = client
        .post(GGG_OAUTH_TOKEN_URL)
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(20))
        .form(&[
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("scope", GGG_OAUTH_SCOPES),
            ("code_verifier", code_verifier),
        ])
        .send()
        .await
        .context("Failed reaching GGG OAuth token endpoint")?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!(
            "GGG OAuth token exchange failed (HTTP {}): {}",
            status.as_u16(),
            text.chars().take(180).collect::<String>()
        );
    }
    let parsed: TokenEndpointResponse =
        serde_json::from_str(&text).context("Invalid JSON from GGG OAuth token endpoint")?;
    let ttl = parsed.expires_in.unwrap_or(3600).max(60);
    Ok(OAuthTokenBundle {
        client_id: client_id.to_string(),
        access_token: parsed.access_token,
        refresh_token: parsed.refresh_token.unwrap_or_default(),
        expires_at: Utc::now() + Duration::seconds(ttl),
        scope: parsed.scope.unwrap_or_else(|| GGG_OAUTH_SCOPES.to_string()),
        account_name: parsed.username.unwrap_or_default(),
        account_uuid: parsed.sub.unwrap_or_default(),
    })
}

/// Refreshes an expired GGG OAuth 2.1 access token using the stored `refresh_token`.
pub async fn refresh_oauth_token(
    client: &reqwest::Client,
    bundle: &OAuthTokenBundle,
) -> Result<OAuthTokenBundle> {
    if !bundle.can_refresh() {
        bail!("OAuth refresh token unavailable; sign in again.");
    }
    let resp = client
        .post(GGG_OAUTH_TOKEN_URL)
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .timeout(std::time::Duration::from_secs(20))
        .form(&[
            ("client_id", bundle.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", bundle.refresh_token.as_str()),
        ])
        .send()
        .await
        .context("Failed reaching GGG OAuth refresh endpoint")?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!(
            "GGG OAuth token refresh failed (HTTP {}): {}",
            status.as_u16(),
            text.chars().take(180).collect::<String>()
        );
    }
    let parsed: TokenEndpointResponse =
        serde_json::from_str(&text).context("Invalid JSON from GGG OAuth refresh endpoint")?;
    let ttl = parsed.expires_in.unwrap_or(3600).max(60);
    Ok(OAuthTokenBundle {
        client_id: bundle.client_id.clone(),
        access_token: parsed.access_token,
        refresh_token: parsed
            .refresh_token
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| bundle.refresh_token.clone()),
        expires_at: Utc::now() + Duration::seconds(ttl),
        scope: parsed.scope.unwrap_or_else(|| bundle.scope.clone()),
        account_name: parsed
            .username
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| bundle.account_name.clone()),
        account_uuid: parsed
            .sub
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| bundle.account_uuid.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_and_pkce_s256_match_official_nist_and_rfc7636_vectors() {
        // NIST FIPS 180-4 test vector for "abc"
        let digest = sha256(b"abc");
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // RFC 7636 Appendix B official PKCE S256 test vector
        assert_eq!(
            pkce_s256_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn parses_oauth_callback_query_and_builds_authorize_url() {
        let url = build_authorize_url(
            "poe-wealth-client",
            "http://localhost:45123",
            "st_9988",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        );
        assert!(url.starts_with(GGG_OAUTH_AUTHORIZE_URL));
        assert!(url.contains("client_id=poe-wealth-client"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("account%3Acharacters"));

        let req = "GET /?code=abc123&state=st_9988 HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let (code, state, err) = parse_oauth_callback_request(req);
        assert_eq!(code.as_deref(), Some("abc123"));
        assert_eq!(state.as_deref(), Some("st_9988"));
        assert!(err.is_none());

        let err_req = "GET /?error=access_denied&state=st_9988 HTTP/1.1\r\n\r\n";
        let (code2, state2, err2) = parse_oauth_callback_request(err_req);
        assert!(code2.is_none());
        assert_eq!(state2.as_deref(), Some("st_9988"));
        assert_eq!(err2.as_deref(), Some("access_denied"));
    }

    #[test]
    fn html_escape_neutralizes_special_characters() {
        assert_eq!(
            html_escape("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
        );
    }
}
