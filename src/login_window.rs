use std::cell::Cell;
use std::io::Write;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use serde::{Deserialize, Serialize};
use webkit6::prelude::*;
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

/// Runs an isolated, ephemeral GTK4 + WebKitGTK login window.
/// Never writes cookies to disk; emits a single `POE_WEALTH_AUTH:<json>` line
/// over the private stdout pipe to the parent `poe-wealth` process and exits.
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
            let win_close = popup_win.clone();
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
            let session = session.clone();
            let window = window.clone();
            let app = app.clone();
            let emitted = emitted.clone();
            let status_lbl = status_lbl.clone();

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
        let probe_timer = run_probe.clone();
        let emitted_timer = emitted.clone();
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
}
