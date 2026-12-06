use anyhow::{Context, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::pricing::PriceEntry;
use crate::tracker::NetWorthPoint;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalHistoryPoint {
    pub timestamp: DateTime<Utc>,
    pub chaos_value: f64,
    pub listing_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackedGoal {
    pub id: i64,
    pub league: String,
    pub name: String,
    pub variant: String,
    pub raw_category: String,
    pub target_qty: u32,
    pub is_active_goal: bool,
    pub notify_on_reach: bool,
    pub notified_reached: bool,
    pub added_at: DateTime<Utc>,

    // Enriched item tooltip + historic price data from poe.ninja + PoEDB
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub properties: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub flavour_text: String,
    pub description: String,
    pub listing_count: u32,
    pub last_unit_chaos: f64,
    pub history: Vec<GoalHistoryPoint>,
}

impl TrackedGoal {
    /// Returns the canonical Path of Exile item frame class (`0`=Normal, `1`=Magic, `2`=Rare,
    /// `3`=Unique, `4`=Gem, `5`=Currency, `6`=Divination Card) reconciled against `raw_category`
    /// so Foil/Relic/Foulborn uniques reported by `poe.ninja` as `itemClass: 9/10` (e.g. Death's Door)
    /// always render with authentic Unique frame art and bronze-orange text.
    pub fn effective_item_class(&self) -> u8 {
        canonical_item_class(&self.raw_category, Some(self.item_class))
    }
}

#[derive(Debug, Clone)]
pub struct GoalDetailsPayload {
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub properties: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub flavour_text: String,
    pub description: String,
    pub listing_count: u32,
    pub last_unit_chaos: f64,
    pub history: Vec<GoalHistoryPoint>,
}

#[derive(Debug, Clone)]
pub struct GoalEtaEstimate {
    pub remaining_chaos: f64,
    pub progress_frac: f32,
    pub chaos_per_hour: Option<f64>,
    pub eta_hours: Option<f64>,
    pub basis_label: String,
}

/// Estimates how long it will take to reach `target_chaos` given your current budget,
/// preferring the active session's normalized 1-hour `Item Flow` rate and falling back to
/// a normalized trailing 60-minute window over recent SQLite snapshots (never extrapolating
/// short sub-hour snapshot gaps into unrealistic spikes).
pub fn estimate_goal_eta(
    target_chaos: f64,
    current_chaos: f64,
    snapshots: &[NetWorthPoint],
    session_chaos_per_hour: f64,
) -> GoalEtaEstimate {
    let target = target_chaos.max(1.0);
    let remaining = (target - current_chaos).max(0.0);
    let progress_frac = (current_chaos / target).clamp(0.0, 1.0) as f32;

    if remaining <= 0.5 {
        return GoalEtaEstimate {
            remaining_chaos: 0.0,
            progress_frac: 1.0,
            chaos_per_hour: None,
            eta_hours: Some(0.0),
            basis_label: "Budget covers target price".to_string(),
        };
    }

    if session_chaos_per_hour > 1.0 {
        let eta_h = (remaining / session_chaos_per_hour).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(session_chaos_per_hour),
            eta_hours: Some(eta_h),
            basis_label: "Based on normalized 1h farming rate".to_string(),
        };
    }

    // Fallback: normalized trailing 60-minute window across recent DB snapshots (`[newest - 60m, newest]`
    // with a 1.0-hour minimum denominator so short 2-5m snapshot intervals never spike).
    let mut snapshot_rate: Option<(f64, usize)> = None;
    if snapshots.len() >= 2 {
        let newest = &snapshots[snapshots.len() - 1];
        let window_start = newest.timestamp - ChronoDuration::seconds(3600);
        let mut window_chaos = 0.0;
        let mut used_intervals = 0usize;
        for pair in snapshots.windows(2) {
            let prev = &pair[0];
            let curr = &pair[1];
            if curr.timestamp <= window_start {
                continue;
            }
            let dur_secs = curr
                .timestamp
                .signed_duration_since(prev.timestamp)
                .num_seconds();
            let weight = if dur_secs <= 0 {
                1.0
            } else {
                let overlap_start = prev.timestamp.max(window_start);
                let overlap_secs = curr
                    .timestamp
                    .signed_duration_since(overlap_start)
                    .num_seconds()
                    .max(0) as f64;
                (overlap_secs / (dur_secs as f64)).clamp(0.0, 1.0)
            };
            window_chaos += weight * (curr.total_chaos - prev.total_chaos);
            used_intervals += 1;
        }
        if used_intervals > 0 && window_chaos > 1.0 {
            snapshot_rate = Some((window_chaos, used_intervals + 1));
        }
    }

    if let Some((c_hr, pts)) = snapshot_rate {
        let eta_h = (remaining / c_hr).min(9999.0);
        return GoalEtaEstimate {
            remaining_chaos: remaining,
            progress_frac,
            chaos_per_hour: Some(c_hr),
            eta_hours: Some(eta_h),
            basis_label: format!("Based on normalized 1h ({pts} DB snapshots)"),
        };
    }

    GoalEtaEstimate {
        remaining_chaos: remaining,
        progress_frac,
        chaos_per_hour: None,
        eta_hours: None,
        basis_label: "Need 2+ positive snapshots in the last hour".to_string(),
    }
}

pub fn format_eta_hours(hours: f64) -> String {
    if hours <= 0.01 {
        return "Can buy now".to_string();
    }
    let total_mins = (hours * 60.0).round() as u64;
    if total_mins < 60 {
        return format!("~{}m", total_mins.max(1));
    }
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h < 48 {
        if m == 0 {
            format!("~{h}h")
        } else {
            format!("~{h}h {m}m")
        }
    } else {
        let d = h / 24;
        let rem_h = h % 24;
        format!("~{d}d {rem_h}h")
    }
}

/// Sends a reliable desktop notification with sound without stealing focus from Path of Exile:
/// - Linux: GNOME/FreeDesktop D-Bus (`urgency=CRITICAL` + `resident=true`) + `canberra-gtk-play`
/// - Windows: Pure Win32 `Shell_NotifyIconW` (`NIF_INFO` Action Center notification) + `MessageBeep`
///   (zero subprocess or shell invocation).
pub fn send_goal_reached_notification(title: &str, body: &str) {
    let title_owned = title.to_string();
    let body_owned = body.to_string();

    #[cfg(target_os = "windows")]
    std::thread::spawn(move || {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_LARGE_ICON, NIIF_USER,
            NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, LoadIconW, HWND_MESSAGE, IDI_APPLICATION,
            MB_ICONASTERISK,
        };

        fn copy_utf16<const N: usize>(src: &str) -> [u16; N] {
            let mut buf = [0u16; N];
            for (dst, ch) in buf.iter_mut().take(N - 1).zip(src.encode_utf16()) {
                *dst = ch;
            }
            buf
        }

        let static_cls: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let wnd_name: Vec<u16> = "PoE Wealth\0".encode_utf16().collect();

        unsafe {
            let hinst = GetModuleHandleW(null());
            let hwnd = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                wnd_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                let _ = MessageBeep(MB_ICONASTERISK);
                return;
            }

            // Load embedded PE resource icon ID 1 (`assets/poe-wealth.ico`), falling back to stock app icon
            let mut hicon = LoadIconW(hinst, std::ptr::without_provenance::<u16>(1));
            if hicon.is_null() {
                hicon = LoadIconW(null_mut(), IDI_APPLICATION);
            }

            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
            nid.hIcon = hicon;
            nid.szTip = copy_utf16::<128>("PoE Wealth");
            nid.szInfoTitle = copy_utf16::<64>(&title_owned);
            nid.szInfo = copy_utf16::<256>(&body_owned);
            nid.Anonymous = NOTIFYICONDATAW_0 { uTimeout: 8000 };
            nid.dwInfoFlags = if hicon.is_null() {
                NIIF_INFO
            } else {
                NIIF_USER | NIIF_LARGE_ICON
            };
            nid.hBalloonIcon = hicon;

            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            let _ = MessageBeep(MB_ICONASTERISK);
            std::thread::sleep(std::time::Duration::from_secs(8));
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyWindow(hwnd);
        }
    });

    #[cfg(not(target_os = "windows"))]
    tokio::spawn(async move {
        let gdbus_ok = tokio::process::Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.Notify",
                "PoE Wealth",
                "0",
                "local.poe.wealth",
                &title_owned,
                &body_owned,
                "[]",
                "{'urgency': <byte 2>, 'resident': <true>, 'desktop-entry': <'local.poe.wealth'>, 'category': <'transfer.complete'>, 'sound-name': <'complete'>}",
                "0",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());

        if !gdbus_ok {
            let _ = tokio::process::Command::new("notify-send")
                .args([
                    "--app-name=PoE Wealth",
                    "--icon=local.poe.wealth",
                    "--urgency=critical",
                    "-h",
                    "string:desktop-entry:local.poe.wealth",
                    "-h",
                    "boolean:resident:true",
                    "-h",
                    "string:sound-name:complete",
                    &title_owned,
                    &body_owned,
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .await;
        }

        // Subtle non-blocking desktop chime via PulseAudio/PipeWire sound theme
        let _ = tokio::process::Command::new("canberra-gtk-play")
            .args(["-i", "complete", "-d", "PoE Wealth Goal Reached"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
    });
}

fn is_exchange_category(raw_cat: &str) -> bool {
    matches!(
        raw_cat,
        "Currency"
            | "Fragment"
            | "DivinationCard"
            | "Essence"
            | "Fossil"
            | "Resonator"
            | "Scarab"
            | "Oil"
            | "DeliriumOrb"
            | "Tattoo"
            | "Omen"
            | "Artifact"
            | "KalguuranRune"
            | "Runegraft"
            | "AllflameEmber"
            | "EnshroudingCrystal"
            | "DjinnCoin"
            | "Ducat"
    )
}

/// Fetches rich item details (icon, properties, implicit/explicit mods, flavour text,
/// usage description, and full league price history) from `poe.ninja` + `poedb.tw`.
pub async fn fetch_goal_item_details_with_client(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
    fallback_entry: Option<&PriceEntry>,
    divine_chaos: f64,
) -> Result<GoalDetailsPayload> {
    let mut payload = if is_exchange_category(raw_category) {
        fetch_exchange_details(client, league, name, raw_category, divine_chaos)
            .await
            .ok()
    } else {
        fetch_stash_item_details(client, league, name, variant, raw_category)
            .await
            .ok()
    }
    .unwrap_or_else(|| GoalDetailsPayload {
        icon: String::new(),
        base_type: String::new(),
        level_required: None,
        item_class: guess_item_class(raw_category),
        properties: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        flavour_text: String::new(),
        description: String::new(),
        listing_count: 0,
        last_unit_chaos: fallback_entry.map(|e| e.chaos).unwrap_or(0.0),
        history: Vec::new(),
    });

    // Ensure fallback live unit price is populated
    if payload.last_unit_chaos <= 0.0 {
        if let Some(entry) = fallback_entry {
            payload.last_unit_chaos = entry.chaos;
        }
    }

    // Enrich from PoEDB whenever mods/description/flavour/icon are missing (e.g. currencies,
    // divination cards, fossils, scarabs, essences, or uniques where poe.ninja omitted text)
    let needs_poedb = (payload.implicit_mods.is_empty() && payload.explicit_mods.is_empty())
        || (payload.flavour_text.is_empty() && payload.description.is_empty())
        || payload.icon.is_empty()
        || payload.properties.is_empty();
    if needs_poedb {
        if let Ok(enr) = fetch_poedb_tooltip(client, name).await {
            if payload.icon.is_empty() && !enr.icon.is_empty() {
                payload.icon = enr.icon;
            }
            if payload.base_type.is_empty() && !enr.base_type.is_empty() {
                payload.base_type = enr.base_type;
            }
            if payload.level_required.is_none() {
                payload.level_required = enr.level_required;
            }
            if payload.properties.is_empty() && !enr.properties.is_empty() {
                payload.properties = enr.properties;
            }
            if payload.implicit_mods.is_empty() && !enr.implicit_mods.is_empty() {
                payload.implicit_mods = enr.implicit_mods;
            }
            if payload.explicit_mods.is_empty() && !enr.explicit_mods.is_empty() {
                payload.explicit_mods = enr.explicit_mods;
            }
            if payload.flavour_text.is_empty() && !enr.flavour_text.is_empty() {
                payload.flavour_text = enr.flavour_text;
            }
            if payload.description.is_empty() && !enr.description.is_empty() {
                payload.description = enr.description;
            }
        }
    }

    // Reconstruct 7-day history from poe.ninja's sparkline if detail history was empty
    if payload.history.is_empty() {
        if let Some(entry) = fallback_entry {
            payload.history = build_history_from_sparkline(entry.chaos, &entry.sparkline);
        }
    }

    Ok(payload)
}

async fn fetch_stash_item_details(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
) -> Result<GoalDetailsPayload> {
    let overview_url = format!(
        "https://poe.ninja/poe1/api/economy/stash/current/item/overview?league={}&type={}",
        urlencoding::encode(league.trim()),
        urlencoding::encode(raw_category.trim()),
    );
    let root: serde_json::Value = client
        .get(&overview_url)
        .send()
        .await?
        .json()
        .await
        .context("Failed parsing poe.ninja item overview")?;

    let lines = root
        .get("lines")
        .and_then(|v| v.as_array())
        .context("No lines in item overview")?;

    let var_lower = variant.trim().to_ascii_lowercase();
    let matched = lines
        .iter()
        .find(|l| {
            let n = l.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !n.eq_ignore_ascii_case(name) {
                return false;
            }
            if var_lower.is_empty() {
                return true;
            }
            let v = l
                .get("variant")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let b = l
                .get("baseType")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let combined = if v.is_empty() {
                b.clone()
            } else if b.is_empty() {
                v.clone()
            } else {
                format!("{v}, {b}")
            };
            v == var_lower
                || combined == var_lower
                || b == var_lower
                || (!v.is_empty() && var_lower.starts_with(&v))
        })
        .or_else(|| {
            lines.iter().find(|l| {
                l.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
        })
        .context("Item not found in poe.ninja overview")?;

    let mut history = Vec::new();
    let mut detail_line: Option<serde_json::Value> = None;

    if let Some(details_id) = matched.get("detailsId").and_then(|v| v.as_str()) {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/stash/current/item/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
                if let Some(ln) = det.get("line") {
                    detail_line = Some(ln.clone());
                }
                let now = Utc::now();
                if let Some(arr) = det.get("history").and_then(|v| v.as_array()) {
                    for pt in arr {
                        let val = pt.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let days_ago = pt.get("daysAgo").and_then(|v| v.as_i64()).unwrap_or(0);
                        let cnt = pt.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        if val.is_finite() && val > 0.0 {
                            history.push(GoalHistoryPoint {
                                timestamp: now - ChronoDuration::days(days_ago),
                                chaos_value: val,
                                listing_count: cnt,
                            });
                        }
                    }
                    history.sort_by_key(|p| p.timestamp);
                }
            }
        }
    }

    // `poe.ninja` puts implicitModifiers & explicitModifiers inside `details.line`!
    let src = detail_line.as_ref().unwrap_or(matched);

    let icon = src
        .get("icon")
        .or_else(|| matched.get("icon"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let base_type = src
        .get("baseType")
        .or_else(|| matched.get("baseType"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let level_required = src
        .get("levelRequired")
        .or_else(|| matched.get("levelRequired"))
        .and_then(|v| v.as_u64())
        .filter(|&lv| lv > 0)
        .map(|lv| lv as u32);
    let raw_reported = src
        .get("itemClass")
        .or_else(|| matched.get("itemClass"))
        .and_then(|v| v.as_u64())
        .map(|c| c.min(255) as u8);
    let item_class = canonical_item_class(raw_category, raw_reported);
    let implicit_mods = extract_mod_texts(src.get("implicitModifiers"));
    let explicit_mods = extract_mod_texts(src.get("explicitModifiers"));
    let flavour_text = src
        .get("flavourText")
        .or_else(|| matched.get("flavourText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace('\r', "")
        .trim()
        .to_string();
    let listing_count = src
        .get("listingCount")
        .or_else(|| src.get("count"))
        .or_else(|| matched.get("listingCount"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let last_unit_chaos = src
        .get("chaosValue")
        .or_else(|| matched.get("chaosValue"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);

    let mut properties = Vec::new();
    if let Some(it_type) = src.get("itemType").and_then(|v| v.as_str()) {
        if !it_type.is_empty() && !it_type.eq_ignore_ascii_case(&base_type) {
            properties.push(it_type.to_string());
        }
    }
    if let Some(gl) = src.get("gemLevel").and_then(|v| v.as_u64()).filter(|&n| n > 0) {
        let gq = src.get("gemQuality").and_then(|v| v.as_u64()).unwrap_or(0);
        if gq > 0 {
            properties.push(format!("Gem Level {gl}, Quality +{gq}%"));
        } else {
            properties.push(format!("Gem Level {gl}"));
        }
    }
    if let Some(mt) = src.get("mapTier").and_then(|v| v.as_u64()).filter(|&n| n > 0) {
        properties.push(format!("Map Tier: {mt}"));
    }
    if let Some(lk) = src.get("links").and_then(|v| v.as_u64()).filter(|&n| n >= 5) {
        properties.push(format!("{lk}-Link"));
    }
    if src
        .get("corrupted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        properties.push("Corrupted".to_string());
    }

    Ok(GoalDetailsPayload {
        icon,
        base_type,
        level_required,
        item_class,
        properties,
        implicit_mods,
        explicit_mods,
        flavour_text,
        description: String::new(),
        listing_count,
        last_unit_chaos,
        history,
    })
}

async fn fetch_exchange_details(
    client: &reqwest::Client,
    league: &str,
    name: &str,
    raw_category: &str,
    divine_chaos: f64,
) -> Result<GoalDetailsPayload> {
    let ov_url = format!(
        "https://poe.ninja/poe1/api/economy/exchange/current/overview?league={}&type={}",
        urlencoding::encode(league.trim()),
        urlencoding::encode(raw_category.trim()),
    );
    let root: serde_json::Value = client.get(&ov_url).send().await?.json().await?;
    let items = root
        .get("items")
        .and_then(|v| v.as_array())
        .context("No items in exchange overview")?;

    let item = items
        .iter()
        .find(|i| {
            i.get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .context("Item not found in exchange overview")?;

    let raw_img = item.get("image").and_then(|v| v.as_str()).unwrap_or("");
    let icon = if raw_img.starts_with('/') {
        format!("https://web.poecdn.com{raw_img}")
    } else {
        raw_img.to_string()
    };
    let cat_label = item
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or(raw_category)
        .to_string();
    let details_id = item.get("detailsId").and_then(|v| v.as_str()).unwrap_or("");

    let mut history = Vec::new();
    let mut listing_count = 0u32;
    let mut last_unit_chaos = 0.0f64;
    if !details_id.is_empty() {
        let det_url = format!(
            "https://poe.ninja/poe1/api/economy/exchange/current/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(raw_category.trim()),
            urlencoding::encode(details_id),
        );
        if let Ok(resp) = client.get(&det_url).send().await {
            if let Ok(det) = resp.json::<serde_json::Value>().await {
                if let Some(pairs) = det.get("pairs").and_then(|v| v.as_array()) {
                    // Pick the most liquid pair between `chaos` and `divine` (e.g. Mirror of Kalandra
                    // trades in `divine` with 20M+ volume while `chaos` has 0 volume and bogus rates!)
                    let chosen = pairs
                        .iter()
                        .filter(|p| {
                            matches!(
                                p.get("id").and_then(|v| v.as_str()),
                                Some("chaos" | "divine")
                            )
                        })
                        .max_by(|a, b| {
                            let va = a
                                .get("volumePrimaryValue")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0);
                            let vb = b
                                .get("volumePrimaryValue")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0);
                            let ha = a
                                .get("history")
                                .and_then(|v| v.as_array())
                                .map(|x| x.len())
                                .unwrap_or(0);
                            let hb = b
                                .get("history")
                                .and_then(|v| v.as_array())
                                .map(|x| x.len())
                                .unwrap_or(0);
                            va.total_cmp(&vb).then_with(|| ha.cmp(&hb))
                        })
                        .or_else(|| pairs.first());
                    if let Some(pair) = chosen {
                        let is_div = pair.get("id").and_then(|v| v.as_str()) == Some("divine");
                        let mult = if is_div { divine_chaos.max(1.0) } else { 1.0 };
                        listing_count = pair
                            .get("volumePrimaryValue")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                            .round() as u32;
                        if let Some(arr) = pair.get("history").and_then(|v| v.as_array()) {
                            for pt in arr {
                                let ts_s = pt.get("timestamp").and_then(|v| v.as_str()).unwrap_or("");
                                let rate = pt.get("rate").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                if let Ok(dt) = DateTime::parse_from_rfc3339(ts_s) {
                                    if rate.is_finite() && rate > 0.0 {
                                        history.push(GoalHistoryPoint {
                                            timestamp: dt.with_timezone(&Utc),
                                            chaos_value: rate * mult,
                                            listing_count: 0,
                                        });
                                    }
                                }
                            }
                            history.sort_by_key(|p| p.timestamp);
                            if let Some(last) = history.last() {
                                last_unit_chaos = last.chaos_value;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(GoalDetailsPayload {
        icon,
        base_type: cat_label,
        level_required: None,
        item_class: guess_item_class(raw_category),
        properties: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        flavour_text: String::new(),
        description: String::new(),
        listing_count,
        last_unit_chaos,
        history,
    })
}

#[derive(Default)]
struct PoedbTooltipData {
    icon: String,
    base_type: String,
    level_required: Option<u32>,
    properties: Vec<String>,
    implicit_mods: Vec<String>,
    explicit_mods: Vec<String>,
    flavour_text: String,
    description: String,
}

async fn fetch_poedb_tooltip(client: &reqwest::Client, name: &str) -> Result<PoedbTooltipData> {
    let slug = poedb_slug(name);
    if slug.is_empty() {
        anyhow::bail!("Empty PoEDB slug");
    }
    let url = format!("https://poedb.tw/us/{}", urlencoding::encode(&slug));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("PoEDB returned HTTP {}", resp.status());
    }
    let html = resp.text().await?;
    parse_poedb_popup_html(&html).context("No newItemPopup in PoEDB HTML")
}

fn poedb_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.trim().chars() {
        match ch {
            ' ' => out.push('_'),
            '\'' | '\u{2019}' | ',' | '"' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn parse_poedb_popup_html(html: &str) -> Option<PoedbTooltipData> {
    let start = html.find("class=\"newItemPopup")?;
    let max_end = html.floor_char_boundary(html.len().min(start + 12_000));
    let slice = &html[start..max_end];
    let end = slice
        .find("class=\"row row-cols-")
        .or_else(|| slice.find("class=\"itemboximage\""))
        .map(|idx| slice.floor_char_boundary((idx + 600).min(slice.len())))
        .unwrap_or(slice.len());
    let popup = &slice[..end];

    let mut data = PoedbTooltipData::default();

    // Base type inside `<div class="itemName typeLine"><span class="lc">...</span></div>`
    if let Some(bt_idx) = popup.find("itemName typeLine") {
        if let Some(lc_rel) = popup[bt_idx..].find("class=\"lc\">") {
            let s = bt_idx + lc_rel + "class=\"lc\">".len();
            if let Some(e_rel) = popup[s..].find("</span>") {
                data.base_type = clean_html_text(&popup[s..s + e_rel]);
            }
        }
    }

    // Properties
    for raw in extract_div_blocks(popup, "class=\"property\">") {
        let txt = clean_html_text(&raw);
        if !txt.is_empty() && !txt.starts_with("Quality:") {
            data.properties.push(txt);
        }
    }

    // Level requirement
    for raw in extract_div_blocks(popup, "class=\"requirements\">") {
        let txt = clean_html_text(&raw);
        if let Some(rest) = txt.split("Requires Level").nth(1) {
            let digits: String = rest
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(lv) = digits.parse::<u32>() {
                data.level_required = Some(lv);
            }
        }
    }

    // Implicit modifiers
    for raw in extract_div_blocks(popup, "class=\"implicitMod\">") {
        for line in split_html_lines(&raw) {
            if !line.is_empty() {
                data.implicit_mods.push(line);
            }
        }
    }

    // Explicit modifiers
    for raw in extract_div_blocks(popup, "class=\"explicitMod\">") {
        for line in split_html_lines(&raw) {
            if !line.is_empty() {
                data.explicit_mods.push(line);
            }
        }
    }

    // Flavour text
    for raw in extract_div_blocks(popup, "class=\"FlavourText\">") {
        let lines = split_html_lines(&raw);
        let joined = lines.join("\n");
        if !joined.is_empty() {
            data.flavour_text = joined;
            break;
        }
    }

    // Usage / helper description (e.g. Right click this item...)
    for raw in extract_div_blocks(popup, "class=\"default fst-italic\">") {
        let lines: Vec<String> = split_html_lines(&raw)
            .into_iter()
            .filter(|l| !l.eq_ignore_ascii_case("Shift click to unstack."))
            .collect();
        if !lines.is_empty() {
            data.description = lines.join("\n");
            break;
        }
    }

    // Fallback official WebP artwork from PoEDB
    if let Some(img_idx) = popup.find("class=\"itemboximage\"") {
        let after = &popup[img_idx..];
        if let Some(src_idx) = after.find("src=\"https://") {
            let s = src_idx + 5;
            if let Some(q) = after[s..].find('"') {
                data.icon = after[s..s + q].to_string();
            }
        }
    }

    Some(data)
}

fn extract_div_blocks(html: &str, open_marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find(open_marker) {
        let content_start = pos + rel + open_marker.len();
        if let Some(close_rel) = html[content_start..].find("</div>") {
            out.push(html[content_start..content_start + close_rel].to_string());
            pos = content_start + close_rel + "</div>".len();
        } else {
            break;
        }
    }
    out
}

fn split_html_lines(raw: &str) -> Vec<String> {
    let normalized = raw
        .replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("<span class=\"ndash\">—</span>", "-")
        .replace("<span class='ndash'>—</span>", "-");
    normalized
        .lines()
        .map(clean_html_text)
        .filter(|l| !l.is_empty())
        .collect()
}

fn clean_html_text(raw: &str) -> String {
    let mut stripped = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    let decoded = stripped
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace('\u{2014}', "-")
        .replace('\r', "");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_mod_texts(val: Option<&serde_json::Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let text = m
                        .get("text")
                        .and_then(|t| t.as_str())
                        .or_else(|| m.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())?;
                    // Filter gilded-fossil / corruption noise optional mods, keeping real roll mods
                    let is_opt = m
                        .get("optional")
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false);
                    if is_opt
                        && (text.eq_ignore_ascii_case("Item sells for much more to vendors")
                            || text.starts_with("Allocates "))
                    {
                        return None;
                    }
                    Some(text)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn canonical_item_class(raw_cat: &str, reported_class: Option<u8>) -> u8 {
    let cat = raw_cat.trim();
    if cat.starts_with("Unique")
        || matches!(cat, "ForbiddenJewel" | "ShrineBelt")
    {
        return 3;
    }
    if matches!(cat, "SkillGem" | "ImbuedGem") {
        return 4;
    }
    if cat == "DivinationCard" {
        return 6;
    }
    if cat == "Viscera" {
        return 15;
    }
    if matches!(
        cat,
        "ValdoMap" | "ClusterJewel" | "IncursionTemple" | "Beast"
    ) {
        return 2;
    }
    if matches!(
        cat,
        "Map" | "BlightedMap" | "BlightRavagedMap" | "Invitation" | "BaseType" | "Flask" | "Corpse"
    ) {
        return reported_class.filter(|c| (1..=3).contains(c)).unwrap_or(0);
    }
    if is_exchange_category(cat)
        || matches!(cat, "Thread" | "Astrolabe" | "ScryingOrb" | "Wombgift")
    {
        return 5;
    }
    match reported_class {
        Some(15) => 15,
        Some(c @ 0..=6) => c,
        Some(9 | 10) => 3,
        _ => 5,
    }
}

fn guess_item_class(raw_cat: &str) -> u8 {
    canonical_item_class(raw_cat, None)
}

pub fn build_history_from_sparkline(current_chaos: f64, sparkline: &[f32]) -> Vec<GoalHistoryPoint> {
    if sparkline.is_empty() || current_chaos <= 0.0 {
        return Vec::new();
    }
    let last_pct = sparkline.last().copied().unwrap_or(0.0) as f64;
    let base_chaos = current_chaos / (1.0 + last_pct / 100.0).max(0.05);
    let now = Utc::now();
    let n = sparkline.len();
    sparkline
        .iter()
        .enumerate()
        .map(|(i, &pct)| {
            let days_ago = (n - 1 - i) as i64;
            GoalHistoryPoint {
                timestamp: now - ChronoDuration::days(days_ago),
                chaos_value: (base_chaos * (1.0 + pct as f64 / 100.0)).max(0.1),
                listing_count: 0,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_farming_eta_from_recent_db_snapshots() {
        let now = Utc::now();
        let snaps = vec![
            NetWorthPoint {
                timestamp: now - ChronoDuration::minutes(120),
                total_chaos: 10_000.0,
                divine_chaos: 190.0,
                stash_chaos: 10_000.0,
                backpack_chaos: 0.0,
                item_count: 10,
            },
            NetWorthPoint {
                timestamp: now,
                total_chaos: 14_000.0,
                divine_chaos: 190.0,
                stash_chaos: 14_000.0,
                backpack_chaos: 0.0,
                item_count: 15,
            },
        ];
        let est = estimate_goal_eta(20_000.0, 14_000.0, &snaps, 0.0);
        assert!((est.chaos_per_hour.unwrap() - 2000.0).abs() < 1.0);
        assert!((est.eta_hours.unwrap() - 3.0).abs() < 0.05);
        assert_eq!(format_eta_hours(est.eta_hours.unwrap()), "~3h");
        assert!((est.progress_frac - 0.7).abs() < 0.01);
        assert_eq!(format_eta_hours(0.0), "Can buy now");

        // Short 3-minute snapshot span (+190c) must normalize over 1h (190 c/hr), NOT 3800 c/hr!
        let short_snaps = vec![
            NetWorthPoint {
                timestamp: now - ChronoDuration::minutes(3),
                total_chaos: 10_000.0,
                divine_chaos: 190.0,
                stash_chaos: 10_000.0,
                backpack_chaos: 0.0,
                item_count: 10,
            },
            NetWorthPoint {
                timestamp: now,
                total_chaos: 10_190.0,
                divine_chaos: 190.0,
                stash_chaos: 10_190.0,
                backpack_chaos: 0.0,
                item_count: 11,
            },
        ];
        let short_est = estimate_goal_eta(12_090.0, 10_190.0, &short_snaps, 0.0);
        assert!((short_est.chaos_per_hour.unwrap() - 190.0).abs() < 0.1);
        assert!((short_est.eta_hours.unwrap() - 10.0).abs() < 0.05);
    }

    #[test]
    fn parses_poedb_popup_for_uniques_currencies_and_div_cards() {
        let mirror_html = r#"
        <div class="newItemPopup CurrencyPopup  ">
          <div class="itemHeader singleLine">
            <div class="itemName typeLine"><span class="lc">Mirror of Kalandra</span></div>
          </div>
          <div class="content">
            <div class="Stats">
              <div class="property">Stackable Currency</div><div class="property">Stack Size: <span class='colourDefault'>1 / 10</span></div><div class="separator"></div><div class="explicitMod">Creates a mirrored copy of an item</div>
            </div>
            <div class="separator"></div>
            <div class="default fst-italic">
              Right click this item then left click an equipable non-unique item to apply it. Mirrored copies cannot be modified.
              Shift click to unstack.
            </div>
          </div>
        </div>
        <div class="itemboximage"><img src="https://cdn.poedb.tw/image/Art/2DItems/Currency/CurrencyDuplicate.webp"/></div>
        "#;
        let m = parse_poedb_popup_html(mirror_html).expect("parse mirror");
        assert_eq!(m.properties, vec!["Stackable Currency", "Stack Size: 1 / 10"]);
        assert_eq!(m.explicit_mods, vec!["Creates a mirrored copy of an item"]);
        assert!(m.description.contains("Right click this item"));
        assert!(!m.description.contains("Shift click"));
        assert!(m.icon.ends_with("CurrencyDuplicate.webp"));

        let mb_html = r#"
        <div class="newItemPopup UniquePopup  ">
          <div class="itemHeader doubleLine">
            <div class="itemName"><span class="lc">Mageblood</span></div>
            <div class="itemName typeLine"><span class="lc">Heavy Belt</span></div>
          </div>
          <div class="content">
            <div class="Stats">
              <div class="property">Belts</div>
              <div class="requirements">Requires Level <span class="colourDefault">44</span></div>
              <div class="implicitMod"><span class='mod-value'>+(25<span class="ndash">—</span>35)</span> to Strength</div>
              <div class="explicitMod">Magic Utility Flasks cannot be Used</div>
              <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
            </div>
            <div class="FlavourText">Rivers of power course through your veins.</div>
          </div>
        </div>
        "#;
        let mb = parse_poedb_popup_html(mb_html).expect("parse mageblood");
        assert_eq!(mb.base_type, "Heavy Belt");
        assert_eq!(mb.level_required, Some(44));
        assert_eq!(mb.implicit_mods, vec!["+(25-35) to Strength"]);
        assert_eq!(mb.explicit_mods.len(), 2);
        assert_eq!(mb.flavour_text, "Rivers of power course through your veins.");

        // Regression test: multi-byte UTF-8 characters (`—` = 3 bytes) straddling byte 600 & 12,000 must never panic
        let mut padded = String::from("<div class=\"newItemPopup\"><div class=\"itemName typeLine\"><span class=\"lc\">Heavy Belt</span></div><div class=\"itemboximage\">");
        while padded.len() < 12_050 {
            padded.push('—');
        }
        let parsed_padded = parse_poedb_popup_html(&padded).expect("multibyte boundary safe");
        assert_eq!(parsed_padded.base_type, "Heavy Belt");
    }

    #[test]
    fn canonical_item_class_matches_every_poe_item_type_including_foil_uniques() {
        // Death's Door / Foil / Foulborn uniques (`itemClass: 10` in poe.ninja) must resolve to Unique (`3`)
        assert_eq!(canonical_item_class("UniqueArmour", Some(10)), 3);
        assert_eq!(canonical_item_class("UniqueAccessory", Some(9)), 3);
        assert_eq!(canonical_item_class("UniqueWeapon", Some(3)), 3);
        assert_eq!(canonical_item_class("UniqueMap", Some(10)), 3);
        assert_eq!(canonical_item_class("ForbiddenJewel", None), 3);
        // Skill Gems & Imbued Gems -> Gem (`4`)
        assert_eq!(canonical_item_class("SkillGem", None), 4);
        assert_eq!(canonical_item_class("ImbuedGem", Some(5)), 4);
        // Divination Cards -> DivCard (`6`), Viscera -> Viscera (`15`)
        assert_eq!(canonical_item_class("DivinationCard", None), 6);
        assert_eq!(canonical_item_class("Viscera", None), 15);
        assert_eq!(canonical_item_class("Viscera", Some(15)), 15);
        // Valdo's Maps, Cluster Jewels, Beasts -> Rare (`2`)
        assert_eq!(canonical_item_class("ValdoMap", None), 2);
        assert_eq!(canonical_item_class("ClusterJewel", None), 2);
        // Standard Maps / Blighted / Invitations -> Normal (`0`) unless reported Magic/Rare/Unique
        assert_eq!(canonical_item_class("Map", None), 0);
        assert_eq!(canonical_item_class("BlightedMap", None), 0);
        assert_eq!(canonical_item_class("Map", Some(2)), 2);
        // Currencies & Exchange stackables -> Currency (`5`)
        assert_eq!(canonical_item_class("Currency", None), 5);
        assert_eq!(canonical_item_class("Fragment", None), 5);
        assert_eq!(canonical_item_class("Scarab", None), 5);
    }
}
