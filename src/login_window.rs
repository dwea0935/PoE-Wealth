#[cfg(target_os = "linux")]
use std::cell::Cell;
use std::io::Write;
#[cfg(target_os = "linux")]
use std::rc::Rc;

#[cfg(target_os = "linux")]
use gtk4::gdk;
#[cfg(target_os = "linux")]
use gtk4::gio;
#[cfg(target_os = "linux")]
use gtk4::glib;
#[cfg(target_os = "linux")]
use gtk4::prelude::*;
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use webkit6::prelude::*;
#[cfg(target_os = "linux")]
use webkit6::{LoadEvent, NetworkSession, WebView};

pub const AUTH_LINE_PREFIX: &str = "POE_WEALTH_AUTH:";
const POE_LOGIN_URL: &str = "https://www.pathofexile.com/login";
const POE_ACCOUNT_URL: &str = "https://www.pathofexile.com/my-account";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebLoginResult {
    pub poesessid: String,
    pub account_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DomProbe {
    #[serde(rename = "loggedIn")]
    logged_in: bool,
    account: String,
}

const AUTH_PROBE_JS: &str = r##"(() => {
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

fn is_poe_host(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    lower.starts_with("https://www.pathofexile.com")
        || lower.starts_with("https://pathofexile.com")
}

fn is_login_or_auth_path(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    lower.contains("/login") || lower.contains("/oauth") || lower.contains("/logout")
}

/// Runs an isolated, ephemeral GTK4 + WebKitGTK login window on Linux.
/// Never writes cookies to disk; emits a single `POE_WEALTH_AUTH:<json>` line
/// over the private stdout pipe to the parent `poe-wealth` process and exits.
#[cfg(target_os = "linux")]
pub fn run_login_window() -> anyhow::Result<()> {
    let app = gtk4::Application::builder()
        .application_id("local.poe.wealth.login")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_activate(|app| {
        if let Some(settings) = gtk4::Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(true);
        }

        let css = gtk4::CssProvider::new();
        css.load_from_data(
            r#"
            window {
                background-color: #0b0d11;
                color: #eceff4;
            }
            .login-bar {
                background-color: #101319;
                border-bottom: 1px solid #232936;
                padding: 10px 14px;
            }
            .login-title {
                color: #d4a95b;
                font-weight: 600;
                font-size: 12px;
            }
            .login-status {
                color: #94a0b4;
                font-size: 12px;
            }
            .login-btn {
                background-color: #151921;
                color: #eceff4;
                border: 1px solid #384154;
                border-radius: 5px;
                padding: 4px 10px;
                font-size: 12px;
            }
            .login-btn:hover {
                background-color: #1d222e;
            }
            "#,
        );
        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &css,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        // Ephemeral session: cookies exist in RAM during login and vanish on window close.
        let session = NetworkSession::new_ephemeral();
        let webview = WebView::builder().network_session(&session).build();
        webview.set_hexpand(true);
        webview.set_vexpand(true);
        if let Some(s) = webkit6::prelude::WebViewExt::settings(&webview) {
            s.set_enable_javascript(true);
            s.set_javascript_can_open_windows_automatically(true);
        }

        // Support Steam / Epic / Microsoft OAuth popups sharing the same ephemeral session.
        let app_for_popup = app.clone();
        webview.connect_create(move |parent_view, _nav| {
            let popup_view = WebView::builder().related_view(parent_view).build();
            popup_view.set_hexpand(true);
            popup_view.set_vexpand(true);
            let popup_win = gtk4::ApplicationWindow::builder()
                .application(&app_for_popup)
                .title("Sign in")
                .default_width(640)
                .default_height(720)
                .child(&popup_view)
                .build();
            let win_show = popup_win.clone();
            popup_view.connect_ready_to_show(move |_| {
                win_show.present();
            });
            let win_close = popup_win;
            popup_view.connect_close(move |_| {
                win_close.close();
            });
            popup_view.upcast::<gtk4::Widget>()
        });

        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        bar.add_css_class("login-bar");

        let badge = gtk4::Label::new(Some("POE WEALTH"));
        badge.add_css_class("login-title");

        let status_lbl = gtk4::Label::new(Some(
            "Sign in with Steam, Epic, or Path of Exile credentials. Window closes automatically once authenticated.",
        ));
        status_lbl.add_css_class("login-status");
        status_lbl.set_hexpand(true);
        status_lbl.set_halign(gtk4::Align::Start);
        status_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);

        let check_btn = gtk4::Button::with_label("Verify Login");
        check_btn.add_css_class("login-btn");

        let cancel_btn = gtk4::Button::with_label("Cancel");
        cancel_btn.add_css_class("login-btn");

        bar.append(&badge);
        bar.append(&status_lbl);
        bar.append(&check_btn);
        bar.append(&cancel_btn);

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.append(&bar);
        root.append(&webview);

        let window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title("Sign in to Path of Exile")
            .default_width(980)
            .default_height(740)
            .child(&root)
            .build();

        let emitted = Rc::new(Cell::new(false));

        let run_probe = {
            let webview = webview.clone();
            let window = window.clone();
            let app = app.clone();
            let emitted = emitted.clone();

            move |manual: bool| {
                if emitted.get() {
                    return;
                }
                let uri = webview
                    .uri()
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                if !is_poe_host(&uri) {
                    if manual {
                        status_lbl.set_text(
                            "Complete sign-in and wait until redirected back to pathofexile.com.",
                        );
                    }
                    return;
                }
                if !manual && is_login_or_auth_path(&uri) {
                    return;
                }

                let session_c = session.clone();
                let window_c = window.clone();
                let app_c = app.clone();
                let emitted_c = emitted.clone();
                let status_c = status_lbl.clone();

                webview.evaluate_javascript(
                    AUTH_PROBE_JS,
                    None,
                    None,
                    gio::Cancellable::NONE,
                    move |eval_res| {
                        if emitted_c.get() {
                            return;
                        }
                        let probe = eval_res
                            .ok()
                            .filter(|v| v.is_string())
                            .and_then(|v| serde_json::from_str::<DomProbe>(&v.to_str()).ok());

                        let Some(probe) = probe else {
                            return;
                        };
                        if !probe.logged_in {
                            if manual {
                                status_c.set_text(
                                    "Not signed in yet. Finish Path of Exile login first.",
                                );
                            }
                            return;
                        }

                        status_c.set_text("Authenticated — capturing session cookie...");
                        let account_name = (!probe.account.trim().is_empty())
                            .then(|| probe.account.trim().to_string());

                        if let Some(cm) = session_c.cookie_manager() {
                            let window_done = window_c.clone();
                            let app_done = app_c.clone();
                            let emitted_done = emitted_c.clone();
                            let status_done = status_c.clone();
                            cm.cookies(
                                "https://www.pathofexile.com/",
                                gio::Cancellable::NONE,
                                move |cookies_res| {
                                    if emitted_done.get() {
                                        return;
                                    }
                                    let Ok(mut cookies) = cookies_res else {
                                        status_done.set_text(
                                            "Could not read browser cookies. Try Verify Login again.",
                                        );
                                        return;
                                    };
                                    let found = cookies.iter_mut().find_map(|c| {
                                        let name = c.name()?;
                                        if name.as_str() == "POESESSID" {
                                            let val = c.value()?.to_string();
                                            if !val.trim().is_empty() {
                                                return Some(val);
                                            }
                                        }
                                        None
                                    });

                                    if let Some(poesessid) = found {
                                        emitted_done.set(true);
                                        let payload = WebLoginResult {
                                            poesessid,
                                            account_name,
                                        };
                                        if let Ok(json) = serde_json::to_string(&payload) {
                                            let mut out = std::io::stdout().lock();
                                            let _ = writeln!(out, "{AUTH_LINE_PREFIX}{json}");
                                            let _ = out.flush();
                                        }
                                        window_done.close();
                                        app_done.quit();
                                    } else if manual {
                                        status_done.set_text(
                                            "Signed in, but POESESSID cookie was not found yet. Reloading account page...",
                                        );
                                    }
                                },
                            );
                        }
                    },
                );
            }
        };

        let probe_on_load = run_probe.clone();
        webview.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Finished {
                probe_on_load(false);
            }
        });

        let probe_on_btn = run_probe.clone();
        let webview_btn = webview.clone();
        check_btn.connect_clicked(move |_| {
            let uri = webview_btn.uri().map(|u| u.to_string()).unwrap_or_default();
            if is_poe_host(&uri) && !is_login_or_auth_path(&uri) {
                probe_on_btn(true);
            } else {
                webview_btn.load_uri(POE_ACCOUNT_URL);
            }
        });

        let win_cancel = window.clone();
        let app_cancel = app.clone();
        cancel_btn.connect_clicked(move |_| {
            win_cancel.close();
            app_cancel.quit();
        });

        // Lightweight periodic check only while on an authenticated pathofexile.com page
        // (handles SPA/client-side transitions after OAuth redirects).
        let probe_timer = run_probe;
        let emitted_timer = emitted;
        glib::timeout_add_local(std::time::Duration::from_millis(1200), move || {
            if emitted_timer.get() {
                return glib::ControlFlow::Break;
            }
            probe_timer(false);
            glib::ControlFlow::Continue
        });

        webview.load_uri(POE_LOGIN_URL);
        window.present();
    });

    // Pass empty argv so GTK4 does not reject our `--login-window` flag.
    app.run_with_args::<&str>(&[]);
    Ok(())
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

    let event_loop = EventLoopBuilder::<LoginEvent>::with_user_event().build();
    let proxy_load = event_loop.create_proxy();
    let proxy_ipc = event_loop.create_proxy();
    let proxy_tick = event_loop.create_proxy();

    let win_icon = {
        const PNG_BYTES: &[u8] = include_bytes!("../assets/poe-wealth-64.png");
        image::load_from_memory(PNG_BYTES)
            .ok()
            .and_then(|img| {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                Icon::from_rgba(rgba.into_raw(), w, h).ok()
            })
    };

    let window = WindowBuilder::new()
        .with_title("Sign in to Path of Exile — PoE Wealth")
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
        .map_err(|e| anyhow::anyhow!("Failed initializing Microsoft Edge WebView2: {e}"))?;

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
                let _ = std::fs::remove_dir_all(&profile_dir);
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(LoginEvent::PageFinished(url)) if !emitted => {
                trigger_probe(&webview, &url);
            }
            Event::UserEvent(LoginEvent::Tick) if !emitted => {
                if let Ok(url) = webview.url() {
                    trigger_probe(&webview, &url);
                }
            }
            Event::UserEvent(LoginEvent::ProbePayload(raw)) if !emitted => {
                let Ok(probe) = serde_json::from_str::<DomProbe>(&raw) else {
                    return;
                };
                if !probe.logged_in {
                    return;
                }

                let mut found_sess: Option<String> = None;
                for cookie_url in ["https://www.pathofexile.com", "https://pathofexile.com"] {
                    if let Ok(cookies) = webview.cookies_for_url(cookie_url) {
                        if let Some(c) = cookies.into_iter().find(|c| {
                            c.name() == "POESESSID" && !c.value().trim().is_empty()
                        }) {
                            found_sess = Some(c.value().trim().to_string());
                            break;
                        }
                    }
                }

                let Some(poesessid) = found_sess else {
                    if !navigated_to_account {
                        navigated_to_account = true;
                        let _ = webview.load_url(POE_ACCOUNT_URL);
                    }
                    return;
                };

                let account = probe.account.trim().to_string();
                if account.is_empty() && !navigated_to_account {
                    navigated_to_account = true;
                    let _ = webview.load_url(POE_ACCOUNT_URL);
                    return;
                }

                emitted = true;
                let payload = WebLoginResult {
                    poesessid,
                    account_name: (!account.is_empty()).then_some(account),
                };
                if let Ok(json) = serde_json::to_string(&payload) {
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "{AUTH_LINE_PREFIX}{json}");
                    let _ = out.flush();
                }
                let _ = std::fs::remove_dir_all(&profile_dir);
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}

// ---------------------------------------------------------------------------
// Windows MinGW-w64 Fallback Sign-In Window (Microsoft Edge / Chrome / Brave)
// Used only when cross-compiling via `x86_64-pc-windows-gnu` (MSVC uses native WebView2 above).
// ---------------------------------------------------------------------------
#[cfg(any(all(target_os = "windows", not(target_env = "msvc")), test))]
mod win_cdp {
    use super::*;
    use std::io::Read;
    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
    use std::io::Write;
    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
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

    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
    pub struct LoopbackWs {
        stream: TcpStream,
        next_id: u64,
    }

    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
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

            // Read HTTP 101 handshake headers byte-by-byte so we never over-read frame bytes
            let mut hdr_buf = Vec::with_capacity(256);
            let mut b = [0u8; 1];
            loop {
                stream.read_exact(&mut b)?;
                hdr_buf.push(b[0]);
                if hdr_buf.ends_with(b"\r\n\r\n") || hdr_buf.len() > 8192 {
                    break;
                }
            }
            let hdr_str = String::from_utf8_lossy(&hdr_buf);
            if !hdr_str.contains("101") {
                anyhow::bail!("CDP WebSocket upgrade failed: {hdr_str}");
            }
            Ok(Self { stream, next_id: 1 })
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
            self.stream.write_all(&frame)?;
            self.stream.flush()?;

            for _ in 0..32 {
                let (opcode, data) = ws_read_frame(&mut self.stream)?;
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
                        // Reply to Ping with Pong
                        let mut pong = Vec::with_capacity(data.len() + 14);
                        pong.push(0x8A);
                        pong.push(0x80 | (data.len().min(125) as u8));
                        pong.extend_from_slice(&[0u8; 4]);
                        pong.extend_from_slice(&data[..data.len().min(125)]);
                        let _ = self.stream.write_all(&pong);
                    }
                    _ => {}
                }
            }
            anyhow::bail!("Timed out waiting for CDP response id={id}")
        }
    }

    #[cfg(all(target_os = "windows", not(target_env = "msvc")))]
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
                candidates.push(p.join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
                candidates.push(p.join("Google").join("Chrome").join("Application").join("chrome.exe"));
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
}

#[cfg(all(target_os = "windows", not(target_env = "msvc")))]
pub fn run_login_window() -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;

    let browser = win_cdp::find_chromium_browser().ok_or_else(|| {
        anyhow::anyhow!(
            "No Chromium browser (Microsoft Edge, Chrome, or Brave) found. Paste POESESSID manually in Settings."
        )
    })?;

    // Reserve a free ephemeral localhost port for isolated CDP communication
    let port = {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.local_addr()?.port()
    };

    struct TempProfileGuard(std::path::PathBuf);
    impl Drop for TempProfileGuard {
        fn drop(&mut self) {
            for _ in 0..6 {
                if !self.0.exists() || std::fs::remove_dir_all(&self.0).is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    }

    let profile_dir = std::env::temp_dir().join(format!(
        "poe-wealth-login-{}-{}",
        std::process::id(),
        port
    ));
    std::fs::create_dir_all(&profile_dir)?;
    let _profile_guard = TempProfileGuard(profile_dir.clone());

    let mut child = std::process::Command::new(&browser)
        .arg(format!("--app={POE_LOGIN_URL}"))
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
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()?;

    let mut ever_connected = false;
    let mut disconnected_ticks = 0u32;
    let mut navigated_to_account = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);

    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(500));

        if let Ok(Some(_)) = child.try_wait() {
            break;
        }

        let targets = match win_cdp::http_get_localhost_json(port, "/json/list") {
            Ok(val) => {
                ever_connected = true;
                disconnected_ticks = 0;
                val
            }
            Err(_) => {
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
            continue;
        };
        let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(ws_path) = win_cdp::extract_ws_path(ws_url) else {
            continue;
        };

        let Ok(mut ws) = win_cdp::LoopbackWs::connect(port, ws_path) else {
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
            continue;
        };
        let Some(probe) = win_cdp::extract_dom_probe_from_cdp(&eval_json) else {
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
            .and_then(|v| win_cdp::extract_poesessid_from_cdp(&v));

        if sess_opt.is_none() {
            sess_opt = ws
                .call("Storage.getCookies", serde_json::json!({}))
                .ok()
                .and_then(|v| win_cdp::extract_poesessid_from_cdp(&v));
        }

        let Some(poesessid) = sess_opt else {
            if !navigated_to_account {
                navigated_to_account = true;
                let _ = ws.call(
                    "Page.navigate",
                    serde_json::json!({ "url": POE_ACCOUNT_URL }),
                );
            }
            continue;
        };

        let account = probe.account.trim().to_string();
        if account.is_empty() && !navigated_to_account {
            navigated_to_account = true;
            let _ = ws.call(
                "Page.navigate",
                serde_json::json!({ "url": POE_ACCOUNT_URL }),
            );
            std::thread::sleep(std::time::Duration::from_millis(900));
            continue;
        }

        // Gracefully close the isolated browser window before emitting auth result
        let _ = ws.call("Browser.close", serde_json::json!({}));
        std::thread::sleep(std::time::Duration::from_millis(180));
        let _ = child.kill();
        let _ = child.wait();

        let payload = WebLoginResult {
            poesessid,
            account_name: (!account.is_empty()).then_some(account),
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{AUTH_LINE_PREFIX}{json}");
            let _ = out.flush();
        }
        return Ok(());
    }

    let _ = child.kill();
    let _ = child.wait();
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
    fn windows_cdp_websocket_framing_and_cookie_extraction_work() {
        let payload = br#"{"id":1,"method":"Network.getCookies"}"#;
        let frame = win_cdp::ws_encode_masked_text_frame(payload, [0x12, 0x34, 0x56, 0x78]);
        let mut cursor = std::io::Cursor::new(frame);
        let (opcode, decoded) = win_cdp::ws_read_frame(&mut cursor).unwrap();
        assert_eq!(opcode, 0x1);
        assert_eq!(decoded, payload);

        assert_eq!(
            win_cdp::extract_ws_path("ws://127.0.0.1:51234/devtools/page/ABC123"),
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
            win_cdp::extract_poesessid_from_cdp(&cookie_resp).as_deref(),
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
        let probe = win_cdp::extract_dom_probe_from_cdp(&dom_resp).unwrap();
        assert!(probe.logged_in);
        assert_eq!(probe.account, "Exile#4242");
    }
}
