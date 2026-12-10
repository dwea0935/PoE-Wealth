use std::io::Write;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod linux_webview;

const AUTH_LINE_PREFIX: &str = "POE_WEALTH_AUTH:";
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) const POE_LOGIN_URL: &str = "https://www.pathofexile.com/login";
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) const POE_ACCOUNT_URL: &str = "https://www.pathofexile.com/my-account";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebLoginResult {
    pub poesessid: String,
    pub account_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DomProbe {
    #[serde(rename = "loggedIn")]
    pub(crate) logged_in: bool,
    pub(crate) account: String,
}

pub(crate) const AUTH_PROBE_JS: &str = r##"(() => {
  const hasLogout = !!document.querySelector('a[href*="/logout"]');
  const viewProf = document.querySelector('a[href*="/account/view-profile/"]');
  const hasStatus = !!document.querySelector('.loggedInStatus');
  let account = "";
  if (viewProf) {
    const txt = (viewProf.textContent || "").trim();
    if (txt.includes("#")) {
      account = txt;
    } else {
      const m = (viewProf.getAttribute("href") || "").match(/\/account\/view-profile\/([^/?#]+)/);
      if (m) {
        let decoded = decodeURIComponent(m[1]);
        const idx = decoded.lastIndexOf("-");
        if (idx > 0 && /^\d+$/.test(decoded.slice(idx + 1))) {
          decoded = decoded.slice(0, idx) + "#" + decoded.slice(idx + 1);
        }
        account = decoded;
      }
    }
  }
  return JSON.stringify({ loggedIn: hasLogout || !!viewProf || hasStatus, account });
})()"##;

fn has_host_boundary(rest: &str) -> bool {
    matches!(rest.as_bytes().first(), None | Some(b'/' | b'?' | b'#' | b':'))
}

pub fn is_poe_host(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    lower
        .strip_prefix("https://www.pathofexile.com")
        .is_some_and(has_host_boundary)
        || lower
            .strip_prefix("https://pathofexile.com")
            .is_some_and(has_host_boundary)
}

pub(crate) fn is_login_or_auth_path(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    lower.contains("/login") || lower.contains("/oauth") || lower.contains("/logout")
}

pub(crate) fn emit_login_result(payload: &WebLoginResult) {
    if let Ok(json) = serde_json::to_string(payload) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{AUTH_LINE_PREFIX}{json}");
        let _ = out.flush();
    }
}

pub(crate) enum CaptureStep {
    Wait,
    NavigateAccount(#[cfg_attr(not(target_os = "linux"), allow(dead_code))] &'static str),
    Complete(WebLoginResult),
}

/// Shared session-capture state machine used by WebKitGTK, WebView2, and Chromium CDP backends.
pub(crate) fn decide_capture_step(
    poesessid: Option<String>,
    account_raw: &str,
    navigated_to_account: &mut bool,
    force_manual_nav: bool,
) -> CaptureStep {
    let Some(poesessid) = poesessid else {
        if !*navigated_to_account || force_manual_nav {
            *navigated_to_account = true;
            return CaptureStep::NavigateAccount(
                "Signed in, loading account profile to capture session...",
            );
        }
        return CaptureStep::Wait;
    };
    let account = account_raw.trim();
    if account.is_empty() && !*navigated_to_account {
        *navigated_to_account = true;
        return CaptureStep::NavigateAccount(
            "Authenticated, resolving Path of Exile account name...",
        );
    }
    CaptureStep::Complete(WebLoginResult {
        poesessid,
        account_name: (!account.is_empty()).then(|| account.to_string()),
    })
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
struct TempProfileGuard {
    dir: std::path::PathBuf,
    retries: usize,
    delay_ms: u64,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl TempProfileGuard {
    fn new(dir: std::path::PathBuf, retries: usize, delay_ms: u64) -> Self {
        Self {
            dir,
            retries,
            delay_ms,
        }
    }

    fn cleanup(&self) {
        for _ in 0..self.retries {
            if !self.dir.exists() || std::fs::remove_dir_all(&self.dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(self.delay_ms));
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Drop for TempProfileGuard {
    fn drop(&mut self) {
        self.cleanup();
    }
}

// ---------------------------------------------------------------------------
// Windows Native MSVC Embedded WebView2 Sign-In Window (`tao` + `wry`)
// Uses Microsoft's official WebView2 COM runtime in incognito mode (zero CDP,
// zero browser CLI flags, zero external DLLs via `WebView2LoaderStatic.lib`).
// ---------------------------------------------------------------------------
#[cfg(all(target_os = "windows", target_env = "msvc"))]
pub fn run_login_window() -> anyhow::Result<()> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon, Theme, WindowBuilder};
    use wry::{PageLoadEvent, WebContext, WebViewBuilder};

    #[derive(Debug)]
    enum LoginEvent {
        PageFinished(String),
        ProbePayload(String),
        Tick,
    }

    let profile_dir = std::env::temp_dir().join(format!(
        "poe-wealth-webview2-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&profile_dir);
    let profile_guard = TempProfileGuard::new(profile_dir.clone(), 10, 80);

    let event_loop = EventLoopBuilder::<LoginEvent>::with_user_event().build();
    let proxy_load = event_loop.create_proxy();
    let proxy_ipc = event_loop.create_proxy();
    let proxy_tick = event_loop.create_proxy();

    let win_icon = {
        const PNG_BYTES: &[u8] = include_bytes!("../../../../assets/poe-wealth-64.png");
        image::load_from_memory(PNG_BYTES).ok().and_then(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            Icon::from_rgba(rgba.into_raw(), w, h).ok()
        })
    };

    let window = WindowBuilder::new()
        .with_title("Sign in to Path of Exile - PoE Wealth")
        .with_inner_size(LogicalSize::new(980.0, 740.0))
        .with_theme(Some(Theme::Dark))
        .with_window_icon(win_icon)
        .build(&event_loop)
        .map_err(|e| anyhow::anyhow!("Failed creating WebView2 login window: {e}"))?;

    let mut web_context = WebContext::new(Some(profile_dir.clone()));
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(POE_LOGIN_URL)
        .with_incognito(true)
        .with_background_color((11, 13, 17, 255))
        .with_on_page_load_handler(move |ev, url| {
            if matches!(ev, PageLoadEvent::Finished) {
                let _ = proxy_load.send_event(LoginEvent::PageFinished(url));
            }
        })
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(LoginEvent::ProbePayload(req.into_body()));
        })
        .build(&window)
        .map_err(|e| {
            profile_guard.cleanup();
            anyhow::anyhow!("Failed initializing Microsoft Edge WebView2: {e}")
        })?;

    // Lightweight periodic probe so SPA/OAuth redirects after Steam/Epic login are caught cleanly
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            if proxy_tick.send_event(LoginEvent::Tick).is_err() {
                break;
            }
        }
    });

    let probe_script = format!("try {{ window.ipc.postMessage({AUTH_PROBE_JS}); }} catch (_) {{}}");
    let mut emitted = false;
    let mut navigated_to_account = false;
    let mut webview_opt = Some(webview);
    let mut web_context_opt = Some(web_context);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_window = &window;

        let trigger_probe = |wv: &wry::WebView, url: &str| {
            if is_poe_host(url) && !is_login_or_auth_path(url) {
                let _ = wv.evaluate_script(&probe_script);
            }
        };

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Drop WebView2 controller & context BEFORE deleting profile_dir so
                // `msedgewebview2.exe` releases its exclusive Win32 locks cleanly.
                drop(webview_opt.take());
                drop(web_context_opt.take());
                profile_guard.cleanup();
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => {
                drop(webview_opt.take());
                drop(web_context_opt.take());
                profile_guard.cleanup();
            }
            Event::UserEvent(LoginEvent::PageFinished(url)) if !emitted => {
                if let Some(ref wv) = webview_opt {
                    trigger_probe(wv, &url);
                }
            }
            Event::UserEvent(LoginEvent::Tick) if !emitted => {
                if let Some(ref wv) = webview_opt {
                    if let Ok(url) = wv.url() {
                        trigger_probe(wv, &url);
                    }
                }
            }
            Event::UserEvent(LoginEvent::ProbePayload(raw)) if !emitted => {
                let Ok(probe) = serde_json::from_str::<DomProbe>(&raw) else {
                    return;
                };
                if !probe.logged_in {
                    return;
                }
                let Some(ref wv) = webview_opt else {
                    return;
                };

                let mut found_sess: Option<String> = None;
                for cookie_url in ["https://www.pathofexile.com", "https://pathofexile.com"] {
                    if let Ok(cookies) = wv.cookies_for_url(cookie_url) {
                        if let Some(c) = cookies
                            .into_iter()
                            .find(|c| c.name() == "POESESSID" && !c.value().trim().is_empty())
                        {
                            found_sess = Some(c.value().trim().to_string());
                            break;
                        }
                    }
                }

                match decide_capture_step(found_sess, &probe.account, &mut navigated_to_account, false) {
                    CaptureStep::Wait => {}
                    CaptureStep::NavigateAccount(_) => {
                        let _ = wv.load_url(POE_ACCOUNT_URL);
                    }
                    CaptureStep::Complete(result) => {
                        emitted = true;
                        emit_login_result(&result);
                        drop(webview_opt.take());
                        drop(web_context_opt.take());
                        profile_guard.cleanup();
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            _ => {}
        }
    })
}

// ---------------------------------------------------------------------------
// Zero-Dependency Isolated Ephemeral Chromium/Edge/Brave Sign-In Fallback
// Used on Linux when `poe-wealth-login` (`libwebkitgtk-6.0.so.4`) is unavailable
// on minimal KDE/Hyprland/Sway distros, and on Windows MinGW cross-builds.
// ---------------------------------------------------------------------------
#[cfg(any(
    target_os = "linux",
    all(target_os = "windows", not(target_env = "msvc")),
    test
))]
mod chromium_cdp {
    use super::*;
    use std::io::Read;
    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    use std::io::Write;
    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    use std::net::TcpStream;

    pub fn ws_encode_masked_text_frame(payload: &[u8], mask_key: [u8; 4]) -> Vec<u8> {
        let len = payload.len();
        let mut frame = Vec::with_capacity(len + 14);
        frame.push(0x81); // FIN | Text opcode
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else if len <= 0xFFFF {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask_key);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask_key[i & 3]);
        }
        frame
    }

    pub fn ws_read_frame<R: Read>(reader: &mut R) -> anyhow::Result<(u8, Vec<u8>)> {
        let mut hdr = [0u8; 2];
        reader.read_exact(&mut hdr)?;
        let opcode = hdr[0] & 0x0F;
        let masked = (hdr[1] & 0x80) != 0;
        let len7 = hdr[1] & 0x7F;
        let payload_len: usize = match len7 {
            0..=125 => len7 as usize,
            126 => {
                let mut ext = [0u8; 2];
                reader.read_exact(&mut ext)?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                reader.read_exact(&mut ext)?;
                u64::from_be_bytes(ext) as usize
            }
            _ => unreachable!(),
        };
        if payload_len > 8 * 1024 * 1024 {
            anyhow::bail!("WebSocket frame exceeds 8 MiB limit");
        }
        let mut mask = [0u8; 4];
        if masked {
            reader.read_exact(&mut mask)?;
        }
        let mut data = vec![0u8; payload_len];
        reader.read_exact(&mut data)?;
        if masked {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
        }
        Ok((opcode, data))
    }

    pub fn extract_ws_path(ws_url: &str) -> Option<&str> {
        let rest = ws_url.strip_prefix("ws://")?;
        let slash = rest.find('/')?;
        Some(&rest[slash..])
    }

    pub fn extract_dom_probe_from_cdp(msg: &serde_json::Value) -> Option<DomProbe> {
        let raw_str = msg
            .get("result")?
            .get("result")?
            .get("value")?
            .as_str()?;
        serde_json::from_str::<DomProbe>(raw_str).ok()
    }

    pub fn extract_poesessid_from_cdp(msg: &serde_json::Value) -> Option<String> {
        let cookies = msg.get("result")?.get("cookies")?.as_array()?;
        for c in cookies {
            let name = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let domain = c
                .get("domain")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let val = c.get("value").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name == "POESESSID"
                && !val.is_empty()
                && (domain.is_empty() || domain.contains("pathofexile.com"))
            {
                return Some(val.to_string());
            }
        }
        None
    }

    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    pub struct LoopbackWs {
        reader: std::io::BufReader<TcpStream>,
        next_id: u64,
    }

    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    impl LoopbackWs {
        pub fn connect(port: u16, path: &str) -> anyhow::Result<Self> {
            let mut stream = TcpStream::connect(("127.0.0.1", port))?;
            stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
            stream.set_write_timeout(Some(std::time::Duration::from_secs(3)))?;
            let req = format!(
                "GET {path} HTTP/1.1\r\n\
                 Host: 127.0.0.1:{port}\r\n\
                 Upgrade: websocket\r\n\
                 Connection: Upgrade\r\n\
                 Sec-WebSocket-Key: cG9lLXdlYWx0aC1sb2dpbg==\r\n\
                 Sec-WebSocket-Version: 13\r\n\r\n"
            );
            stream.write_all(req.as_bytes())?;
            stream.flush()?;

            // Keep the BufReader on LoopbackWs so any coalesced WebSocket frame bytes
            // already read into its buffer after the HTTP 101 headers are never discarded.
            let mut reader = std::io::BufReader::new(stream);
            let mut hdr_buf = Vec::with_capacity(256);
            loop {
                let mut line = Vec::new();
                let n = std::io::BufRead::read_until(&mut reader, b'\n', &mut line)?;
                if n == 0 {
                    break;
                }
                hdr_buf.extend_from_slice(&line);
                if hdr_buf.ends_with(b"\r\n\r\n") || hdr_buf.len() > 8192 {
                    break;
                }
            }
            let hdr_str = String::from_utf8_lossy(&hdr_buf);
            if !hdr_str.contains("101") {
                anyhow::bail!("CDP WebSocket upgrade failed: {hdr_str}");
            }
            Ok(Self { reader, next_id: 1 })
        }

        pub fn call(
            &mut self,
            method: &str,
            params: serde_json::Value,
        ) -> anyhow::Result<serde_json::Value> {
            let id = self.next_id;
            self.next_id += 1;
            let req = serde_json::json!({
                "id": id,
                "method": method,
                "params": params,
            });
            let body = serde_json::to_vec(&req)?;
            let mask = [
                (id & 0xFF) as u8 ^ 0x5A,
                ((id >> 8) & 0xFF) as u8 ^ 0xA5,
                0x3C,
                0xC3,
            ];
            let frame = ws_encode_masked_text_frame(&body, mask);
            self.reader.get_mut().write_all(&frame)?;
            self.reader.get_mut().flush()?;

            for _ in 0..32 {
                let (opcode, data) = ws_read_frame(&mut self.reader)?;
                match opcode {
                    0x1 => {
                        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&data) {
                            if val.get("id").and_then(|v| v.as_u64()) == Some(id) {
                                return Ok(val);
                            }
                        }
                    }
                    0x8 => anyhow::bail!("CDP WebSocket closed"),
                    0x9 => {
                        let mut pong = Vec::with_capacity(data.len() + 14);
                        pong.push(0x8A);
                        pong.push(0x80 | (data.len().min(125) as u8));
                        pong.extend_from_slice(&[0u8; 4]);
                        pong.extend_from_slice(&data[..data.len().min(125)]);
                        let _ = self.reader.get_mut().write_all(&pong);
                    }
                    _ => {}
                }
            }
            anyhow::bail!("Timed out waiting for CDP response id={id}")
        }
    }

    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    pub fn http_get_localhost_json(port: u16, path: &str) -> anyhow::Result<serde_json::Value> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(std::time::Duration::from_millis(1200)))?;
        stream.set_write_timeout(Some(std::time::Duration::from_millis(1200)))?;
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(req.as_bytes())?;
        stream.flush()?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw)?;
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| anyhow::anyhow!("Invalid HTTP response from CDP"))?;
        let body = &raw[split + 4..];
        Ok(serde_json::from_slice(body)?)
    }

    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
    pub fn find_chromium_browser() -> Option<std::path::PathBuf> {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles(x86)", "ProgramFiles", "LocalAppData"] {
            if let Some(root) = std::env::var_os(env_key) {
                let p = std::path::PathBuf::from(root);
                candidates.push(
                    p.join("Microsoft")
                        .join("Edge")
                        .join("Application")
                        .join("msedge.exe"),
                );
                candidates.push(
                    p.join("Google")
                        .join("Chrome")
                        .join("Application")
                        .join("chrome.exe"),
                );
                candidates.push(
                    p.join("BraveSoftware")
                        .join("Brave-Browser")
                        .join("Application")
                        .join("brave.exe"),
                );
            }
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    #[cfg(target_os = "linux")]
    pub fn find_chromium_browser() -> Option<std::path::PathBuf> {
        let names = [
            "chromium",
            "chromium-browser",
            "google-chrome-stable",
            "google-chrome",
            "brave-browser",
            "brave",
            "microsoft-edge-stable",
            "microsoft-edge",
            "vivaldi-stable",
            "vivaldi",
            "thorium-browser",
            "opera",
        ];
        if let Some(path_os) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_os) {
                for name in names {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        for dir in ["/usr/bin", "/usr/local/bin", "/snap/bin"] {
            for name in names {
                let candidate = std::path::Path::new(dir).join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        let flatpak_ids = [
            "org.chromium.Chromium",
            "com.brave.Browser",
            "com.google.Chrome",
            "com.microsoft.Edge",
            "com.vivaldi.Vivaldi",
        ];
        let mut flatpak_dirs = vec![std::path::PathBuf::from("/var/lib/flatpak/exports/bin")];
        if let Some(home) = std::env::var_os("HOME") {
            flatpak_dirs.push(
                std::path::PathBuf::from(home).join(".local/share/flatpak/exports/bin"),
            );
        }
        for dir in flatpak_dirs {
            for id in flatpak_ids {
                let candidate = dir.join(id);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

#[cfg(any(
    target_os = "linux",
    all(target_os = "windows", not(target_env = "msvc"))
))]
pub fn run_login_window() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        if linux_webview::try_run_webkit_login()? {
            return Ok(());
        }
    }

    #[cfg(target_os = "windows")]
    use std::os::windows::process::CommandExt;

    let browser = chromium_cdp::find_chromium_browser().ok_or_else(|| {
        #[cfg(target_os = "linux")]
        {
            anyhow::anyhow!(
                "No WebKitGTK runtime (6.0 / 5.0 / 4.1 / 4.0) or Chromium/Brave/Chrome/Edge browser found. Install `webkit2gtk-4.1` / `webkitgtk-6.0` or paste POESESSID manually in Settings."
            )
        }
        #[cfg(not(target_os = "linux"))]
        {
            anyhow::anyhow!(
                "No Chromium browser (Microsoft Edge, Chrome, or Brave) found. Paste POESESSID manually in Settings."
            )
        }
    })?;

    // Reserve a free ephemeral localhost port for isolated CDP communication
    let port = {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.local_addr()?.port()
    };

    let profile_dir = std::env::temp_dir().join(format!(
        "poe-wealth-login-{}-{}",
        std::process::id(),
        port
    ));
    std::fs::create_dir_all(&profile_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&profile_dir, std::fs::Permissions::from_mode(0o700));
    }
    let _profile_guard = TempProfileGuard::new(profile_dir.clone(), 8, 120);

    let mut cmd = std::process::Command::new(&browser);
    cmd.arg(format!("--app={POE_LOGIN_URL}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg(format!("--remote-debugging-port={port}"))
        .arg("--window-size=980,740")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-extensions")
        .arg("--disable-sync")
        .arg("--disable-background-networking")
        .arg("--new-window")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Ensure the isolated Chromium grandchild dies automatically if the helper is killed.
        unsafe {
            cmd.pre_exec(|| {
                let _ = libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
    struct ChildKillGuard(std::process::Child);
    impl Drop for ChildKillGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    // Declared AFTER `_profile_guard` so the browser exits and releases file locks before temp profile cleanup.
    let mut child_guard = ChildKillGuard(cmd.spawn()?);

    let mut ever_connected = false;
    let mut disconnected_ticks = 0u32;
    let mut navigated_to_account = false;
    let mut cached_ws: Option<(String, chromium_cdp::LoopbackWs)> = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);

    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(500));

        if let Ok(Some(_)) = child_guard.0.try_wait() {
            break;
        }

        let targets = match chromium_cdp::http_get_localhost_json(port, "/json/list") {
            Ok(val) => {
                ever_connected = true;
                disconnected_ticks = 0;
                val
            }
            Err(_) => {
                cached_ws = None;
                if ever_connected {
                    disconnected_ticks += 1;
                    if disconnected_ticks >= 3 {
                        break;
                    }
                }
                continue;
            }
        };

        let Some(arr) = targets.as_array() else {
            continue;
        };

        let page_target = arr.iter().find(|t| {
            let kind = t.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let url = t.get("url").and_then(|v| v.as_str()).unwrap_or("");
            kind == "page" && is_poe_host(url) && !is_login_or_auth_path(url)
        });
        let Some(target) = page_target else {
            cached_ws = None;
            continue;
        };
        let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(ws_path) = chromium_cdp::extract_ws_path(ws_url) else {
            continue;
        };

        // Reuse the open loopback WebSocket across ticks while the target path stays unchanged.
        if cached_ws
            .as_ref()
            .is_none_or(|(p, _)| p.as_str() != ws_path)
        {
            match chromium_cdp::LoopbackWs::connect(port, ws_path) {
                Ok(ws) => cached_ws = Some((ws_path.to_string(), ws)),
                Err(_) => {
                    cached_ws = None;
                    continue;
                }
            }
        }
        let Some((_, ws)) = cached_ws.as_mut() else {
            continue;
        };
        let eval_res = ws.call(
            "Runtime.evaluate",
            serde_json::json!({
                "expression": AUTH_PROBE_JS,
                "returnByValue": true,
            }),
        );
        let Ok(eval_json) = eval_res else {
            cached_ws = None;
            continue;
        };
        let Some(probe) = chromium_cdp::extract_dom_probe_from_cdp(&eval_json) else {
            continue;
        };
        if !probe.logged_in {
            continue;
        }

        let mut sess_opt = ws
            .call(
                "Network.getCookies",
                serde_json::json!({
                    "urls": ["https://www.pathofexile.com", "https://pathofexile.com"]
                }),
            )
            .ok()
            .and_then(|v| chromium_cdp::extract_poesessid_from_cdp(&v));

        if sess_opt.is_none() {
            sess_opt = ws
                .call("Storage.getCookies", serde_json::json!({}))
                .ok()
                .and_then(|v| chromium_cdp::extract_poesessid_from_cdp(&v));
        }

        let had_sess = sess_opt.is_some();
        match decide_capture_step(sess_opt, &probe.account, &mut navigated_to_account, false) {
            CaptureStep::Wait => continue,
            CaptureStep::NavigateAccount(_) => {
                let _ = ws.call(
                    "Page.navigate",
                    serde_json::json!({ "url": POE_ACCOUNT_URL }),
                );
                if had_sess {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                }
                continue;
            }
            CaptureStep::Complete(result) => {
                // Gracefully close the isolated browser window before emitting auth result
                let _ = ws.call("Browser.close", serde_json::json!({}));
                std::thread::sleep(std::time::Duration::from_millis(180));
                drop(cached_ws);
                drop(child_guard);
                emit_login_result(&result);
                return Ok(());
            }
        }
    }

    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn run_login_window() -> anyhow::Result<()> {
    anyhow::bail!("Interactive sign-in window is not supported on this platform.")
}

/// Parses a `POE_WEALTH_AUTH:<json>` line from the login subprocess stdout without ever logging secrets.
pub fn parse_login_stdout(stdout: &str) -> Option<WebLoginResult> {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(AUTH_LINE_PREFIX))
        .and_then(|json| serde_json::from_str::<WebLoginResult>(json).ok())
        .filter(|r| !r.poesessid.trim().is_empty())
}

pub fn extract_subprocess_error(stderr: &str, exit_code: Option<i32>) -> String {
    if let Some(err_line) = stderr
        .lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("Error:").map(str::trim))
        .filter(|l| !l.is_empty())
    {
        return err_line.to_string();
    }
    if let Some(last_line) = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
    {
        return last_line.to_string();
    }
    match exit_code {
        Some(code) => format!("Sign-in helper exited unexpectedly (code {code})."),
        None => "Sign-in helper terminated unexpectedly.".to_string(),
    }
}

async fn run_login_command(
    mut cmd: tokio::process::Command,
) -> std::io::Result<std::process::Output> {
    cmd.kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.output().await
}

/// Launches the isolated sign-in window subprocess (`poe-wealth --login-window` — zero external
/// helper binaries on both Linux and Windows!).
pub async fn spawn_and_await_login_window() -> Result<Option<WebLoginResult>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Could not locate executable: {e}"))?;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("--login-window");
    match run_login_command(cmd).await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(res) = parse_login_stdout(&stdout) {
                Ok(Some(res))
            } else if out.status.success() {
                Ok(None)
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr);
                Err(extract_subprocess_error(&stderr, out.status.code()))
            }
        }
        Err(e) => Err(format!("Failed to open sign-in window: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_auth_pipe_output_and_ignores_noise() {
        let raw = "some harmless toolkit line\nPOE_WEALTH_AUTH:{\"poesessid\":\"abcdef0123456789\",\"account_name\":\"Exile#1234\"}\n";
        let res = parse_login_stdout(raw).expect("parsed");
        assert_eq!(res.poesessid, "abcdef0123456789");
        assert_eq!(res.account_name.as_deref(), Some("Exile#1234"));

        assert!(parse_login_stdout("cancelled\n").is_none());
        assert!(parse_login_stdout("POE_WEALTH_AUTH:{\"poesessid\":\"   \"}\n").is_none());
    }

    #[test]
    fn extracts_clean_error_message_from_subprocess_stderr() {
        assert_eq!(
            extract_subprocess_error(
                "Error: Failed initializing Microsoft Edge WebView2: runtime not found\n",
                Some(1)
            ),
            "Failed initializing Microsoft Edge WebView2: runtime not found"
        );
        assert_eq!(
            extract_subprocess_error(
                "poe-wealth-login: error while loading shared libraries: libwebkitgtk-6.0.so.4: cannot open shared object file\n",
                Some(127)
            ),
            "poe-wealth-login: error while loading shared libraries: libwebkitgtk-6.0.so.4: cannot open shared object file"
        );
    }

    #[test]
    fn poe_host_boundary_rejects_lookalike_domains() {
        assert!(is_poe_host("https://www.pathofexile.com"));
        assert!(is_poe_host("https://www.pathofexile.com/my-account"));
        assert!(is_poe_host("https://pathofexile.com/"));
        assert!(is_poe_host("https://pathofexile.com?foo=1"));
        assert!(!is_poe_host("https://pathofexile.community/login"));
        assert!(!is_poe_host("https://www.pathofexile.com.evil.example/"));
    }

    #[test]
    fn windows_cdp_websocket_framing_and_cookie_extraction_work() {
        let payload = br#"{"id":1,"method":"Network.getCookies"}"#;
        let frame = chromium_cdp::ws_encode_masked_text_frame(payload, [0x12, 0x34, 0x56, 0x78]);
        let mut cursor = std::io::Cursor::new(frame);
        let (opcode, decoded) = chromium_cdp::ws_read_frame(&mut cursor).unwrap();
        assert_eq!(opcode, 0x1);
        assert_eq!(decoded, payload);

        assert_eq!(
            chromium_cdp::extract_ws_path("ws://127.0.0.1:51234/devtools/page/ABC123"),
            Some("/devtools/page/ABC123")
        );

        let cookie_resp = serde_json::json!({
            "id": 2,
            "result": {
                "cookies": [
                    {"name": "cf_clearance", "domain": ".pathofexile.com", "value": "ignore"},
                    {"name": "POESESSID", "domain": ".pathofexile.com", "value": "0123456789abcdef0123456789abcdef"}
                ]
            }
        });
        assert_eq!(
            chromium_cdp::extract_poesessid_from_cdp(&cookie_resp).as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );

        let dom_resp = serde_json::json!({
            "id": 1,
            "result": {
                "result": {
                    "type": "string",
                    "value": "{\"loggedIn\":true,\"account\":\"Exile#4242\"}"
                }
            }
        });
        let probe = chromium_cdp::extract_dom_probe_from_cdp(&dom_resp).unwrap();
        assert!(probe.logged_in);
        assert_eq!(probe.account, "Exile#4242");
    }

    #[cfg(any(
        target_os = "linux",
        all(target_os = "windows", not(target_env = "msvc"))
    ))]
    #[test]
    fn loopback_ws_preserves_frame_coalesced_with_101_headers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = sock.read(&mut req_buf);
            // Coalesce the HTTP 101 response and an unsolicited event frame in one TCP write.
            let event = br#"{"method":"Network.loadingFinished"}"#;
            let mut coalesced = Vec::from(
                b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
                    .as_slice(),
            );
            coalesced.push(0x81);
            coalesced.push(event.len() as u8);
            coalesced.extend_from_slice(event);
            sock.write_all(&coalesced).unwrap();
            sock.flush().unwrap();

            // Read the client's masked RPC request and send matching id=1 reply.
            let (_op, _req) = chromium_cdp::ws_read_frame(&mut sock).unwrap();
            let reply = br#"{"id":1,"result":{"ok":true}}"#;
            let mut out = vec![0x81, reply.len() as u8];
            out.extend_from_slice(reply);
            sock.write_all(&out).unwrap();
            sock.flush().unwrap();
        });

        let mut ws = chromium_cdp::LoopbackWs::connect(port, "/devtools/page/TEST").unwrap();
        let resp = ws.call("Test.ping", serde_json::json!({})).unwrap();
        assert_eq!(resp["result"]["ok"], serde_json::json!(true));
        server.join().unwrap();
    }
}
