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

pub const GOAL_TOOLTIP_REV: u32 = 3;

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
    #[serde(default)]
    pub enchant_mods: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    #[serde(default)]
    pub mutated_mods: Vec<String>,
    #[serde(default)]
    pub sec_descr: String,
    #[serde(default)]
    pub corrupted: bool,
    pub flavour_text: String,
    pub description: String,
    #[serde(default)]
    pub tooltip_rev: u32,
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

/// Returns `true` when a persisted goal should be re-hydrated from `poe.ninja` + `poedb.tw`
/// (older schema revision, missing icon/history/mods, or Foulborn unique lacking mutated mods).
pub fn goal_needs_refresh(g: &TrackedGoal) -> bool {
    let is_foulborn = g.name.to_ascii_lowercase().starts_with("foulborn ");
    let is_currency_or_card = matches!(g.effective_item_class(), 5 | 6);
    g.tooltip_rev < GOAL_TOOLTIP_REV
        || g.history.is_empty()
        || g.icon.is_empty()
        || (!is_currency_or_card && g.properties.is_empty())
        || g.last_unit_chaos <= 0.0
        || (is_foulborn && g.mutated_mods.is_empty())
        || (g.enchant_mods.is_empty()
            && g.implicit_mods.is_empty()
            && g.explicit_mods.is_empty()
            && g.mutated_mods.is_empty()
            && g.sec_descr.is_empty()
            && g.description.is_empty())
}

#[derive(Debug, Clone)]
pub struct GoalDetailsPayload {
    pub icon: String,
    pub base_type: String,
    pub level_required: Option<u32>,
    pub item_class: u8,
    pub properties: Vec<String>,
    pub enchant_mods: Vec<String>,
    pub implicit_mods: Vec<String>,
    pub explicit_mods: Vec<String>,
    pub mutated_mods: Vec<String>,
    pub sec_descr: String,
    pub corrupted: bool,
    pub flavour_text: String,
    pub description: String,
    pub tooltip_rev: u32,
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
            | "Astrolabe"
            | "Thread"
    )
}

/// Fetches rich item details (icon, properties, enchant/implicit/explicit/mutated mods,
/// gem description, flavour text, usage description, and full league price history)
/// from `poe.ninja` + `poedb.tw` across all 42 trackable Path of Exile item categories.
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
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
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

    let is_foulborn = name.to_ascii_lowercase().starts_with("foulborn ");

    // Enrich from PoEDB whenever mods/description/flavour/icon/properties/sec_descr are missing
    let skip_poedb = matches!(raw_category, "ClusterJewel" | "ValdoMap")
        || (raw_category == "Viscera"
            && !payload.implicit_mods.is_empty()
            && !payload.icon.is_empty());
    let needs_poedb = !skip_poedb
        && ((payload.implicit_mods.is_empty()
            && payload.explicit_mods.is_empty()
            && payload.mutated_mods.is_empty())
            || (is_foulborn && payload.mutated_mods.is_empty())
            || (matches!(raw_category, "SkillGem" | "ImbuedGem") && payload.sec_descr.is_empty())
            || (payload.flavour_text.is_empty() && payload.description.is_empty())
            || payload.icon.is_empty()
            || payload.properties.is_empty());

    if needs_poedb {
        let slugs = poedb_candidate_slugs(name, &payload.base_type, raw_category);
        for slug in slugs {
            if let Ok(enr) =
                fetch_poedb_tooltip_by_slug(client, &slug, raw_category, is_foulborn, variant).await
            {
                if payload.icon.is_empty() && !enr.icon.is_empty() {
                    payload.icon = enr.icon;
                }
                if payload.base_type.is_empty()
                    && !enr.base_type.is_empty()
                    && !enr.base_type.eq_ignore_ascii_case(name)
                {
                    payload.base_type = enr.base_type;
                }
                if payload.level_required.is_none() {
                    payload.level_required = enr.level_required;
                }
                if payload.properties.is_empty() && !enr.properties.is_empty() {
                    payload.properties = enr.properties;
                } else if !enr.properties.is_empty()
                    && matches!(
                        raw_category,
                        "SkillGem" | "ImbuedGem" | "ForbiddenJewel" | "Flask"
                    )
                {
                    let has_gem_lvl = payload.properties.iter().any(|x| x.starts_with("Level:"));
                    for p in enr.properties {
                        if has_gem_lvl && p.starts_with("Level:") {
                            continue;
                        }
                        if !payload
                            .properties
                            .iter()
                            .any(|x| x.eq_ignore_ascii_case(&p))
                        {
                            payload.properties.push(p);
                        }
                    }
                }
                if payload.sec_descr.is_empty() && !enr.sec_descr.is_empty() {
                    payload.sec_descr = enr.sec_descr;
                }
                if payload.implicit_mods.is_empty() && !enr.implicit_mods.is_empty() {
                    payload.implicit_mods = enr.implicit_mods;
                }
                if payload.explicit_mods.is_empty() && !enr.explicit_mods.is_empty() {
                    payload.explicit_mods = enr.explicit_mods;
                }
                if is_foulborn && payload.mutated_mods.is_empty() && !enr.mutated_mods.is_empty() {
                    for rep in &enr.foulborn_replaced_mods {
                        let rep_low = rep.to_ascii_lowercase();
                        payload
                            .explicit_mods
                            .retain(|m| m.to_ascii_lowercase() != rep_low);
                    }
                    payload.mutated_mods = enr.mutated_mods;
                }
                if enr.corrupted {
                    payload.corrupted = true;
                }
                if payload.flavour_text.is_empty() && !enr.flavour_text.is_empty() {
                    payload.flavour_text = enr.flavour_text;
                }
                if payload.description.is_empty() && !enr.description.is_empty() {
                    payload.description = enr.description;
                }
                break;
            }
        }
    }

    // Apply category-specific synthesis, variant adaptation, and deduplication
    apply_category_enrichment(&mut payload, name, variant, raw_category);
    adapt_flask_count_mods(&mut payload.explicit_mods, variant);
    adapt_flask_count_mods(&mut payload.mutated_mods, variant);
    dedup_preserve_order(&mut payload.properties);
    dedup_preserve_order(&mut payload.enchant_mods);
    dedup_preserve_order(&mut payload.implicit_mods);
    dedup_preserve_order(&mut payload.explicit_mods);
    dedup_preserve_order(&mut payload.mutated_mods);
    payload.tooltip_rev = GOAL_TOOLTIP_REV;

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
    let mut enchant_mods = extract_mod_texts(
        src.get("enchantModifiers")
            .or_else(|| matched.get("enchantModifiers")),
    );
    let mut implicit_mods = extract_mod_texts(
        src.get("implicitModifiers")
            .or_else(|| matched.get("implicitModifiers")),
    );
    let mut explicit_mods = extract_mod_texts(
        src.get("explicitModifiers")
            .or_else(|| matched.get("explicitModifiers")),
    );
    let mut mutated_mods = extract_mod_texts(
        src.get("mutatedModifiers")
            .or_else(|| matched.get("mutatedModifiers")),
    );
    let mut flavour_text = src
        .get("flavourText")
        .or_else(|| matched.get("flavourText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace('\r', "")
        .trim()
        .to_string();

    // When `poe.ninja` omits modifier arrays on rare / low-listing variants (e.g. `5 Flasks`
    // Mageblood or `5 Flasks` Foulborn Mageblood), inherit canonical mods from the highest-listing
    // sibling line with the same item name in the same overview payload!
    if implicit_mods.is_empty() && explicit_mods.is_empty() && mutated_mods.is_empty() {
        let var_head = variant
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let best_sibling = lines
            .iter()
            .filter(|l| {
                l.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
                    && (!extract_mod_texts(l.get("implicitModifiers")).is_empty()
                        || !extract_mod_texts(l.get("explicitModifiers")).is_empty()
                        || !extract_mod_texts(l.get("mutatedModifiers")).is_empty())
            })
            .max_by_key(|l| {
                let lv = l
                    .get("variant")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let var_bonus = u64::from(!var_head.is_empty() && lv == var_head) * 1_000_000;
                let mut_bonus = u64::from(!extract_mod_texts(l.get("mutatedModifiers")).is_empty())
                    * 100_000;
                let listings = l
                    .get("listingCount")
                    .or_else(|| l.get("count"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                var_bonus + mut_bonus + listings
            });
        if let Some(sib) = best_sibling {
            if enchant_mods.is_empty() {
                enchant_mods = extract_mod_texts(sib.get("enchantModifiers"));
            }
            implicit_mods = extract_mod_texts(sib.get("implicitModifiers"));
            explicit_mods = extract_mod_texts(sib.get("explicitModifiers"));
            mutated_mods = extract_mod_texts(sib.get("mutatedModifiers"));
            if flavour_text.is_empty() {
                flavour_text = sib
                    .get("flavourText")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .replace('\r', "")
                    .trim()
                    .to_string();
            }
        }
    }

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
    if let Some(it_type) = src
        .get("itemType")
        .or_else(|| matched.get("itemType"))
        .and_then(|v| v.as_str())
    {
        if !it_type.is_empty() && !it_type.eq_ignore_ascii_case(&base_type) {
            properties.push(it_type.to_string());
        }
    }
    if let Some(meta) = src.get("metadata").or_else(|| matched.get("metadata")) {
        let base_cls = meta.get("baseClass").and_then(|v| v.as_str()).unwrap_or("");
        let asc = meta.get("ascendancy").and_then(|v| v.as_str()).unwrap_or("");
        if !base_cls.is_empty() && !asc.is_empty() {
            properties.push(format!("Class: {base_cls} ({asc})"));
        } else if !asc.is_empty() {
            properties.push(format!("Ascendancy: {asc}"));
        }
    }
    if let Some(gl) = src
        .get("gemLevel")
        .or_else(|| matched.get("gemLevel"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
    {
        let gq = src
            .get("gemQuality")
            .or_else(|| matched.get("gemQuality"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if gq > 0 {
            properties.push(format!("Level: {gl}"));
            properties.push(format!("Quality: +{gq}%"));
        } else {
            properties.push(format!("Level: {gl}"));
        }
    }
    if let Some(mt) = src
        .get("mapTier")
        .or_else(|| matched.get("mapTier"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
    {
        properties.push(format!("Map Tier: {mt}"));
    }
    if let Some(lk) = src
        .get("links")
        .or_else(|| matched.get("links"))
        .and_then(|v| v.as_u64())
        .filter(|&n| n >= 5)
    {
        properties.push(format!("{lk}-Link"));
    }
    let corrupted = src
        .get("corrupted")
        .or_else(|| matched.get("corrupted"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || (matches!(raw_category, "SkillGem" | "ImbuedGem")
            && variant.trim().ends_with('c')
            && variant.trim().chars().any(|c| c.is_ascii_digit()));

    Ok(GoalDetailsPayload {
        icon,
        base_type,
        level_required,
        item_class,
        properties,
        enchant_mods,
        implicit_mods,
        explicit_mods,
        mutated_mods,
        sec_descr: String::new(),
        corrupted,
        flavour_text,
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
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
        // Exchange items (Currency, Divination Cards, Fragments, Essences, etc.) use single-line
        // headers in-game rather than repeating their category name as a baseType subtitle.
        base_type: String::new(),
        level_required: None,
        item_class: guess_item_class(raw_category),
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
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
    mutated_mods: Vec<String>,
    foulborn_replaced_mods: Vec<String>,
    sec_descr: String,
    corrupted: bool,
    flavour_text: String,
    description: String,
}

fn poedb_candidate_slugs(name: &str, base_type: &str, raw_category: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |raw: &str| {
        let s = poedb_slug(raw);
        if !s.is_empty() && !out.iter().any(|x| x == &s) {
            out.push(s);
        }
    };

    if raw_category == "ScryingOrb" {
        push_unique("Scrying Orb");
        return out;
    }

    let trimmed = name.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("Foulborn ")
        .or_else(|| trimmed.strip_prefix("foulborn "))
    {
        push_unique(stripped);
    }

    // Transfigured Vaal gems on poe.ninja: `"Vaal Ice Nova (Ice Nova of Deep Freeze)"`
    if matches!(raw_category, "SkillGem" | "ImbuedGem") {
        if let Some(open) = trimmed.find('(') {
            if let Some(close) = trimmed[open + 1..].find(')') {
                let inner = trimmed[open + 1..open + 1 + close].trim();
                let outer = trimmed[..open].trim();
                if !inner.is_empty() {
                    push_unique(inner);
                }
                if !outer.is_empty() {
                    push_unique(outer);
                }
            }
        }
    }

    // Incursion Temple rooms: `"Apex of Ascension (Tier 3)"` -> `"Apex of Ascension"`
    if raw_category == "IncursionTemple" {
        if let Some(open) = trimmed.find("(Tier") {
            push_unique(trimmed[..open].trim());
        }
        push_unique("Chronicle of Atzoatl");
    }

    // Conqueror / Guardian Maps: `"Drox Vaal Temple Map"` -> `"Vaal Temple Map"`
    if raw_category == "Map" && !base_type.is_empty() && !base_type.eq_ignore_ascii_case(trimmed) {
        push_unique(base_type);
    }

    if matches!(raw_category, "BlightedMap" | "BlightRavagedMap") {
        return out;
    }

    push_unique(trimmed);
    out
}

async fn fetch_poedb_tooltip_by_slug(
    client: &reqwest::Client,
    slug: &str,
    raw_category: &str,
    is_foulborn: bool,
    variant: &str,
) -> Result<PoedbTooltipData> {
    if slug.is_empty() {
        anyhow::bail!("Empty PoEDB slug");
    }
    let url = format!("https://poedb.tw/us/{}", urlencoding::encode(slug));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("PoEDB returned HTTP {}", resp.status());
    }
    let html = resp.text().await?;
    parse_poedb_popup_html_for_category(&html, raw_category, is_foulborn, variant)
        .context("No usable newItemPopup in PoEDB HTML")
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

/// Extracts every balanced `<div ... class="newItemPopup ...">...</div>` block in `html`
/// without ever bleeding across sibling popups or page tables below the tooltip.
fn extract_all_poedb_popups(html: &str) -> Vec<&str> {
    let mut popups = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = html[search_from..].find("class=\"newItemPopup") {
        let marker_pos = search_from + rel;
        let div_start = html[..marker_pos].rfind("<div").unwrap_or(marker_pos);
        let mut depth = 0i32;
        let mut pos = div_start;
        let mut found_end = None;
        while pos < html.len() {
            let next_open = html[pos..].find("<div").map(|i| pos + i);
            let next_close = html[pos..].find("</div>").map(|i| pos + i);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    pos = o + 4;
                }
                (_, Some(c)) => {
                    depth -= 1;
                    pos = c + 6;
                    if depth <= 0 {
                        found_end = Some(pos);
                        break;
                    }
                }
                _ => break,
            }
        }
        if let Some(end) = found_end {
            popups.push(&html[div_start..end]);
            search_from = end;
        } else {
            let fallback_end = html.floor_char_boundary(html.len().min(div_start + 4_500));
            popups.push(&html[div_start..fallback_end]);
            break;
        }
    }
    popups
}

fn score_poedb_popup(popup: &str, raw_category: &str) -> i32 {
    if popup.contains("id=\"craftPopup\"") || popup.contains("Crafting Project") {
        return -1000;
    }
    let header_slice = &popup[..popup.floor_char_boundary(popup.len().min(200))];
    let is_unique = header_slice.contains("UniquePopup");
    let is_gem = header_slice.contains("GemPopup");
    let is_currency = header_slice.contains("CurrencyPopup");
    let is_monster = header_slice.contains("monster");
    let is_normal = header_slice.contains("NormalPopup") && !is_monster;
    let is_normal_item = header_slice.contains("NormalItemPopup");
    let is_quest = header_slice.contains("QuestPopup");
    let is_asc = header_slice.contains("ascendancyPassivePopup");
    let is_magic = header_slice.contains("MagicPopup");

    if raw_category.starts_with("Unique") || raw_category == "ShrineBelt" {
        if is_unique {
            return 100;
        }
        if is_normal_item {
            return -50;
        }
        return 10;
    }
    if matches!(raw_category, "SkillGem" | "ImbuedGem") {
        if is_gem {
            return if popup.contains("class=\"property\"") {
                110
            } else {
                60
            };
        }
        return 10;
    }
    if raw_category == "Flask" {
        if is_gem {
            return -100;
        }
        return if is_normal { 100 } else { 20 };
    }
    if raw_category == "Corpse" {
        if is_normal {
            return 100;
        }
        return if is_monster { 30 } else { 10 };
    }
    if raw_category == "Invitation" {
        if is_normal && popup.contains("Misc Map Items") {
            return 100;
        }
        if is_quest {
            return 40;
        }
        return if is_normal { 80 } else { 10 };
    }
    if raw_category == "ForbiddenJewel" {
        return if is_asc { 100 } else { 10 };
    }
    if raw_category == "Beast" {
        return if is_monster { 100 } else { 10 };
    }
    if raw_category == "IncursionTemple" {
        return if is_magic || is_normal { 100 } else { 10 };
    }
    if is_exchange_category(raw_category) {
        if is_currency {
            return 100;
        }
        if is_normal {
            return 90;
        }
        return 10;
    }
    if is_unique {
        60
    } else if is_currency || is_normal {
        50
    } else if is_gem {
        40
    } else if is_normal_item {
        20
    } else {
        10
    }
}

fn is_poedb_internal_stat(raw_inner_html: &str, cleaned_text: &str) -> bool {
    let trim_html = raw_inner_html.trim();
    if trim_html.starts_with("<span class=\"secondary\">")
        || trim_html.starts_with("<span class='secondary'>")
    {
        return true;
    }
    let t = cleaned_text.trim();
    // Raw internal snake_case stat keys (e.g. `critical_strike_chance_+%`, `base_movement_velocity_+%`)
    if !t.contains(' ') && t.contains('_') && t.chars().any(|c| c.is_ascii_lowercase()) {
        return true;
    }
    // PoE 2 datamined internal/hidden/visual stat strings always start lowercase and end with `[<int>]`
    // (e.g. `local jewel effect base radius [1000]`, `unique blink sand [1]`, `mace fire skills are blue [1]`).
    if t.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && t.ends_with(']') {
        if let Some(open) = t.rfind('[') {
            let inside = t[open + 1..t.len() - 1].trim();
            if !inside.is_empty()
                && inside
                    .strip_prefix('-')
                    .unwrap_or(inside)
                    .chars()
                    .all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

fn unwrap_poe_inline_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(']') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inside = &after_open[..close];
        if let Some((_, display)) = inside.split_once('|') {
            out.push_str(display.trim());
        } else {
            out.push('[');
            out.push_str(inside);
            out.push(']');
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_trailing_bracket_range(input: &str) -> &str {
    let t = input.trim();
    if t.ends_with(']') {
        if let Some(open) = t.rfind('[') {
            let inside = t[open + 1..t.len() - 1].trim();
            if !inside.is_empty()
                && inside
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | ' '))
                && inside.chars().any(|c| c.is_ascii_digit())
            {
                return t[..open].trim_end();
            }
        }
    }
    t
}

fn clean_mod_line(line: &str) -> String {
    let mut s = unwrap_poe_inline_brackets(line.trim());
    if let Some(stripped) = s.strip_suffix("(Hidden)") {
        s = stripped.trim_end().to_string();
    }
    s = strip_trailing_bracket_range(&s).to_string();
    let t = s.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() > 2 && !t[1..t.len() - 1].contains('[') {
        s = t[1..t.len() - 1].trim().to_string();
    }
    // Normalize common PoE 2 datamined placeholder tokens cleanly
    let low = s.to_ascii_lowercase();
    match low.as_str() {
        "custom desecrated prefix" => return "Random Desecrated Prefix".to_string(),
        "custom desecrated suffix" => return "Random Desecrated Suffix".to_string(),
        "lich's desecrated prefix" => return "Lich's Desecrated Prefix".to_string(),
        "lich's desecrated suffix" => return "Lich's Desecrated Suffix".to_string(),
        "can gain 1 custom desecrated modifiers" => {
            return "Can gain 1 Custom Desecrated Modifier".to_string()
        }
        "2 random jewel modifiers" => return "Rolls 2 Random Jewel Modifiers".to_string(),
        "3 random socket modifiers" => return "Rolls 3 Random Socket Modifiers".to_string(),
        "random 1 keystone passive skill" => {
            return "Allocates 1 Random Keystone Passive Skill".to_string()
        }
        _ => {}
    }
    s = s
        .replace(
            "Spirit Of The [Azmeri Spirit]",
            "Spirit of a Random Azmeri Spirit",
        )
        .replace("[Azmeri Spirit]", "Random Azmeri Spirit")
        .replace("[Random Curse]", "Random Curse")
        .replace(
            "[Random socketable equipment type]",
            "Random Socketable Equipment Type",
        )
        .replace("(20-10)% less [random stat]", "(10-20)% less of a Random Stat")
        .replace("[random stat]", "Random Stat");
    s.trim().to_string()
}

fn extract_poedb_foulborn_mutations(html: &str, variant: &str) -> (Vec<String>, Vec<String>) {
    let Some(hdr) = html.find("Foulborn Uniques") else {
        return (Vec::new(), Vec::new());
    };
    let max_end = html.floor_char_boundary(html.len().min(hdr + 12_000));
    let section = &html[hdr..max_end];
    let sec_end = section
        .find("class=\"row row-cols-")
        .unwrap_or(section.len());
    let table = &section[..sec_end];

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut pos = 0usize;
    while let Some(tr_rel) = table[pos..].find("<tr") {
        let tr_start = pos + tr_rel;
        let Some(tr_end_rel) = table[tr_start..].find("</tr>") else {
            break;
        };
        let tr = &table[tr_start..tr_start + tr_end_rel];
        pos = tr_start + tr_end_rel + 5;
        if !tr.contains("mutatedMod") {
            continue;
        }
        let replaced = extract_div_blocks(tr, "class=\"explicitMod\">")
            .into_iter()
            .flat_map(split_html_lines)
            .next()
            .unwrap_or_default();
        let mutated = if let Some(m_idx) = tr.find("class=\"mutatedMod\"") {
            let after_marker = &tr[m_idx..];
            if let Some(gt) = after_marker.find('>') {
                let inner_start = m_idx + gt + 1;
                let mut depth = 1i32;
                let mut p = inner_start;
                let mut span_end = tr.len();
                while p < tr.len() {
                    let next_open = tr[p..].find("<span").map(|i| p + i);
                    let next_close = tr[p..].find("</span>").map(|i| p + i);
                    match (next_open, next_close) {
                        (Some(o), Some(c)) if o < c => {
                            depth += 1;
                            p = o + 5;
                        }
                        (_, Some(c)) => {
                            depth -= 1;
                            if depth <= 0 {
                                span_end = c;
                                break;
                            }
                            p = c + 7;
                        }
                        _ => break,
                    }
                }
                split_html_lines(&tr[inner_start..span_end])
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if !mutated.is_empty() {
            pairs.push((replaced, mutated));
        }
    }

    if pairs.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if pairs.len() == 1 {
        let (rep, mut_txt) = pairs.remove(0);
        let reps = if rep.is_empty() { Vec::new() } else { vec![rep] };
        return (reps, vec![mut_txt]);
    }
    // Multiple Foulborn variants exist on this unique (e.g. Fleshcrafter / Aegis Aurora):
    // match by variant keyword tokens when available.
    let var_tokens: Vec<String> = variant
        .split(',')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| t.len() >= 2)
        .collect();
    if !var_tokens.is_empty() {
        if let Some((rep, mut_txt)) = pairs.iter().max_by_key(|(_, m)| {
            let ml = m.to_ascii_lowercase();
            var_tokens.iter().filter(|t| ml.contains(t.as_str())).count()
        }) {
            let score = var_tokens
                .iter()
                .filter(|t| mut_txt.to_ascii_lowercase().contains(t.as_str()))
                .count();
            if score > 0 {
                let reps = if rep.is_empty() {
                    Vec::new()
                } else {
                    vec![rep.clone()]
                };
                return (reps, vec![mut_txt.clone()]);
            }
        }
    }
    let (rep, mut_txt) = pairs.remove(0);
    let reps = if rep.is_empty() { Vec::new() } else { vec![rep] };
    (reps, vec![mut_txt])
}

#[cfg(test)]
fn parse_poedb_popup_html(html: &str) -> Option<PoedbTooltipData> {
    parse_poedb_popup_html_for_category(html, "", false, "")
}

fn parse_poedb_popup_html_for_category(
    html: &str,
    raw_category: &str,
    is_foulborn: bool,
    variant: &str,
) -> Option<PoedbTooltipData> {
    let popups = extract_all_poedb_popups(html);
    let (_, popup) = popups
        .into_iter()
        .enumerate()
        .filter(|(_, p)| score_poedb_popup(p, raw_category) > -500)
        .max_by_key(|(idx, p)| {
            (
                score_poedb_popup(p, raw_category),
                p.contains("class=\"property\""),
                std::cmp::Reverse(*idx),
            )
        })?;

    let mut data = PoedbTooltipData::default();

    // Header title & base type (single-line popups only have `itemName typeLine` holding the name)
    let has_separate_name = popup.contains("<div class=\"itemName\">");
    if has_separate_name {
        if let Some(bt_idx) = popup.find("itemName typeLine") {
            if let Some(lc_rel) = popup[bt_idx..].find("class=\"lc\">") {
                let s = bt_idx + lc_rel + "class=\"lc\">".len();
                if let Some(e_rel) = popup[s..].find("</span>") {
                    data.base_type = clean_html_text(&popup[s..s + e_rel]);
                }
            }
        }
    }

    // Properties (skip synthetic PoEDB Quality preview and internal `id:` rows)
    for raw in extract_div_blocks(popup, "class=\"property\">") {
        let txt = clean_html_text(raw);
        let low = txt.to_ascii_lowercase();
        if !txt.is_empty()
            && !txt.starts_with("Quality:")
            && !low.starts_with("id:")
            && !low.starts_with("act:")
        {
            data.properties.push(txt);
        }
    }

    // Level requirement (supports PoE 1 `Requires Level 44`, `Requires Level (12-70)`,
    // and PoE 2 `Requires: Level 50`)
    for raw in extract_div_blocks(popup, "class=\"requirements\">") {
        let txt = clean_html_text(raw);
        let rest_opt = txt
            .split("Requires Level")
            .nth(1)
            .or_else(|| {
                txt.contains("Requires")
                    .then(|| txt.split("Level").nth(1))
                    .flatten()
            });
        if let Some(rest) = rest_opt {
            let trimmed = rest
                .trim()
                .trim_start_matches(':')
                .trim()
                .trim_start_matches('(');
            let digits: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(lv) = digits.parse::<u32>() {
                data.level_required = Some(lv);
            }
        }
    }

    // Secondary description (Skill Gem / Support Gem / Tincture innate description)
    for raw in extract_div_blocks(popup, "class=\"secDescrText\">") {
        let lines = split_html_lines(raw);
        let joined = lines.join("\n");
        if !joined.is_empty() {
            data.sec_descr = joined;
            break;
        }
    }

    // Implicit & utility modifiers (including single-quoted Flask `class='utilityMod'`,
    // skipping PoEDB internal datamined stats)
    for marker in [
        "class=\"implicitMod\">",
        "class='implicitMod'>",
        "class=\"utilityMod\">",
        "class='utilityMod'>",
    ] {
        for raw in extract_div_blocks(popup, marker) {
            for line in split_html_mod_lines(raw) {
                if !line.is_empty() && !is_poedb_internal_stat(raw, &line) {
                    data.implicit_mods.push(clean_mod_line(&line));
                }
            }
        }
    }

    // Explicit modifiers (skipping PoEDB internal datamined stats)
    for raw in extract_div_blocks(popup, "class=\"explicitMod\">") {
        for line in split_html_mod_lines(raw) {
            if !line.is_empty() && !is_poedb_internal_stat(raw, &line) {
                data.explicit_mods.push(clean_mod_line(&line));
            }
        }
    }

    // Corrupted indicator (e.g. The Adorned)
    if popup.contains("class=\"corrupted\"") {
        data.corrupted = true;
    }

    // Flavour text
    for raw in extract_div_blocks(popup, "class=\"FlavourText\">") {
        let lines = split_html_lines(raw);
        let joined = lines.join("\n");
        if !joined.is_empty() {
            data.flavour_text = joined;
            break;
        }
    }

    // Usage / helper description (e.g. Right click this item...)
    for raw in extract_div_blocks(popup, "class=\"default fst-italic\">") {
        let lines: Vec<String> = split_html_lines(raw)
            .into_iter()
            .filter(|l| !l.eq_ignore_ascii_case("Shift click to unstack."))
            .collect();
        if !lines.is_empty() {
            data.description = lines.join("\n");
            break;
        }
    }

    // Foulborn unique mutation table from base unique's PoEDB page
    if is_foulborn {
        let (reps, muts) = extract_poedb_foulborn_mutations(html, variant);
        data.foulborn_replaced_mods = reps;
        data.mutated_mods = muts;
    }

    // Fallback official WebP artwork from PoEDB (skip Hidden1x1 placeholder sprites)
    if let Some(img_idx) = html.find("class=\"itemboximage\"") {
        let end_img = html.floor_char_boundary(html.len().min(img_idx + 600));
        let after = &html[img_idx..end_img];
        if let Some(src_idx) = after.find("src=\"https://") {
            let s = src_idx + 5;
            if let Some(q) = after[s..].find('"') {
                let candidate = &after[s..s + q];
                if !candidate.contains("Hidden1x1") {
                    data.icon = candidate.to_string();
                }
            }
        }
    }

    Some(data)
}

fn adapt_flask_count_mods(mods: &mut [String], variant: &str) {
    let head = variant.split(',').next().unwrap_or("").trim();
    let Some(num_str) = head.strip_suffix(" Flasks").map(str::trim) else {
        return;
    };
    let Ok(flask_n) = num_str.parse::<u32>() else {
        return;
    };
    if !(1..=5).contains(&flask_n) {
        return;
    }
    for m in mods.iter_mut() {
        for side in ["Leftmost", "Rightmost"] {
            for pat in [
                format!("{side} (2-4) Magic Utility Flasks"),
                format!("{side} 2 Magic Utility Flasks"),
                format!("{side} 3 Magic Utility Flasks"),
                format!("{side} 4 Magic Utility Flasks"),
            ] {
                if m.contains(&pat) {
                    *m = m.replace(&pat, &format!("{side} {flask_n} Magic Utility Flasks"));
                    break;
                }
            }
        }
    }
}

fn apply_category_enrichment(
    payload: &mut GoalDetailsPayload,
    name: &str,
    variant: &str,
    raw_category: &str,
) {
    match raw_category {
        "ClusterJewel" => {
            if payload.properties.is_empty() {
                payload.properties.push("Cluster Jewel".to_string());
            }
            for part in variant.split(',').map(str::trim) {
                let low = part.to_ascii_lowercase();
                if let Some(n_str) = low.strip_suffix(" passives").map(str::trim) {
                    if let Ok(n) = n_str.parse::<u32>() {
                        payload
                            .enchant_mods
                            .push(format!("Adds {n} Passive Skills"));
                    }
                } else if let Ok(ilvl) = part.trim_end_matches('+').parse::<u32>() {
                    if ilvl >= 50 {
                        payload.properties.push(format!("Item Level: {ilvl}"));
                    }
                }
            }
            if !name.is_empty() {
                payload
                    .enchant_mods
                    .push(format!("Added Small Passive Skills grant: {name}"));
            }
            if payload.description.is_empty() {
                payload.description = "Place into an allocated Jewel Socket on the Passive Skill Tree. Added passives do not interact with jewel radiuses. Right click to remove from the Socket.".to_string();
            }
        }
        "ForbiddenJewel" => {
            let var_low = variant.to_ascii_lowercase();
            let (this_half, other_half) = if var_low.contains("forbidden flame") {
                ("Forbidden Flame", "Forbidden Flesh")
            } else if var_low.contains("forbidden flesh") {
                ("Forbidden Flesh", "Forbidden Flame")
            } else {
                ("Forbidden Jewel", "the matching Forbidden Jewel")
            };
            if payload.base_type.is_empty() {
                payload.base_type = this_half.to_string();
            } else if !payload.base_type.to_ascii_lowercase().contains("forbidden") {
                payload.base_type = format!("{this_half} ({})", payload.base_type);
            }
            if !payload.properties.iter().any(|p| p.starts_with("Limited To")) {
                payload.properties.insert(0, "Limited To: 1".to_string());
            }
            let alloc = format!(
                "Allocates {name} if you have the matching modifier on {other_half}"
            );
            if !payload
                .explicit_mods
                .iter()
                .any(|m| m.eq_ignore_ascii_case(&alloc))
            {
                payload.explicit_mods.insert(0, alloc);
            }
            if payload.description.is_empty() {
                payload.description = "Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.".to_string();
            }
        }
        "ImbuedGem" => {
            if !variant.is_empty() {
                payload
                    .enchant_mods
                    .push(format!("Imbued Support: {}", variant.trim()));
            }
        }
        "ScryingOrb" => {
            payload.base_type = "Scrying Orb".to_string();
            if !name.is_empty() && !name.eq_ignore_ascii_case("Scrying Orb") {
                payload
                    .enchant_mods
                    .push(format!("Scryed Map: {}", name.trim()));
            }
            if payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Scries a Map on your Atlas".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Right click on this item then left click on a Map on your Atlas to replace its Divination Card drops with those of the scryed Map.".to_string();
            }
        }
        "Viscera" => {
            if payload.properties.is_empty() {
                payload.properties.push("Viscera".to_string());
            }
            if payload.description.is_empty() {
                payload.description =
                    "Can be placed into a Viscera slot to grant its effects.".to_string();
            }
        }
        "Beast" => {
            if payload.base_type.contains('|') {
                let parts: Vec<&str> = payload.base_type.split('|').map(str::trim).collect();
                if payload.properties.is_empty() {
                    if let Some(&g) = parts.first().filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Genus: {g}"));
                    }
                    if let Some(&grp) = parts.get(1).filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Group: {grp}"));
                    }
                    if let Some(&fam) = parts.get(2).filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Family: {fam}"));
                    }
                }
                payload.base_type = "Bestiary Orb".to_string();
            } else if payload.base_type.is_empty() {
                payload.base_type = "Bestiary Orb".to_string();
            }
            if payload.description.is_empty() {
                payload.description = "Right-click to add this to your bestiary.".to_string();
            }
        }
        "ValdoMap" => {
            let trimmed_var = variant.trim();
            if !trimmed_var.is_empty() && !trimmed_var.eq_ignore_ascii_case("T0") {
                payload
                    .enchant_mods
                    .push(format!("Reward: {trimmed_var}"));
            }
            if payload.properties.is_empty() {
                payload.properties.push("Valdo's Puzzle Map".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Travel to this Map by using it in a personal Map Device. Maps can only be used once.".to_string();
            }
        }
        "Map" | "BlightedMap" | "BlightRavagedMap" => {
            if !payload.properties.iter().any(|p| p.starts_with("Map Tier:")) {
                if let Some(t_idx) = name.find("(Tier ") {
                    let digits: String = name[t_idx + 6..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if !digits.is_empty() {
                        payload.properties.push(format!("Map Tier: {digits}"));
                    }
                }
            }
            for boss in [
                "Drox",
                "Al-Hezmin",
                "Baran",
                "Veritania",
                "The Constrictor",
                "The Enslaver",
                "The Eradicator",
                "The Purifier",
            ] {
                if name.starts_with(boss) {
                    payload
                        .enchant_mods
                        .push(format!("Area is influenced by {boss}"));
                    break;
                }
            }
            if raw_category == "BlightedMap" && payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Area is infested with Fungal Growths".to_string());
                payload.explicit_mods.push(
                    "Map's Item Quantity Modifiers also affect Blight Chest count at 20% value"
                        .to_string(),
                );
            } else if raw_category == "BlightRavagedMap" && payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Area is infested with Fungal Growths".to_string());
                payload
                    .explicit_mods
                    .push("Blight-ravaged Map (up to 9 Oils can be Anointed)".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Travel to this Map by using it in a personal Map Device. Maps can only be used once.".to_string();
            }
        }
        "IncursionTemple" => {
            if payload.base_type.is_empty() {
                payload.base_type = "Chronicle of Atzoatl".to_string();
            }
            if payload.description.is_empty() {
                payload.description = "Open a portal to the Temple of Atzoatl by using this item in a personal Map Device.".to_string();
            }
        }
        "Invitation" if payload.description.is_empty() => {
            payload.description =
                "Open portals to this Boss encounter by using this item in a personal Map Device."
                    .to_string();
        }
        _ => {}
    }
}

fn dedup_preserve_order(items: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::with_capacity(items.len());
    items.retain(|s| {
        let key = s.trim().to_ascii_lowercase();
        if key.is_empty() || seen.iter().any(|x| x == &key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

fn extract_div_blocks<'a>(html: &'a str, open_marker: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find(open_marker) {
        let content_start = pos + rel + open_marker.len();
        if let Some(close_rel) = html[content_start..].find("</div>") {
            out.push(&html[content_start..content_start + close_rel]);
            pos = content_start + close_rel + "</div>".len();
        } else {
            break;
        }
    }
    out
}

fn split_html_lines(raw: &str) -> Vec<String> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            let line = clean_html_text(&raw[seg_start..i]);
            if !line.is_empty() {
                out.push(line);
            }
            i += 1;
            seg_start = i;
            continue;
        }
        if b == b'<' && i + 4 <= len {
            let rem = &bytes[i..];
            let br_len = if rem.starts_with(b"<br>") {
                Some(4)
            } else if rem.starts_with(b"<br/>") {
                Some(5)
            } else if rem.starts_with(b"<br />") {
                Some(6)
            } else {
                None
            };
            if let Some(bl) = br_len {
                let line = clean_html_text(&raw[seg_start..i]);
                if !line.is_empty() {
                    out.push(line);
                }
                i += bl;
                seg_start = i;
                continue;
            }
        }
        i += 1;
    }
    let line = clean_html_text(&raw[seg_start..len]);
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Splits an HTML mod block on `<br/>`, joining mid-sentence continuation lines that begin with
/// a lowercase ASCII letter (e.g. `Yoke of Suffering` / `The Adorned`) back onto the preceding
/// mod line with a single space.
fn split_html_mod_lines(raw: &str) -> Vec<String> {
    let lines = split_html_lines(raw);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(prev) = out.last_mut() {
            if line.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && !prev.ends_with('.')
                && !prev.ends_with(':')
            {
                prev.push(' ');
                prev.push_str(&line);
                continue;
            }
        }
        out.push(line);
    }
    out
}

fn clean_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    let mut pending_space = false;
    let mut i = 0usize;
    let bytes = raw.as_bytes();
    let len = bytes.len();

    while i < len {
        let b = bytes[i];
        if in_tag {
            if b == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        if b == b'<' {
            in_tag = true;
            i += 1;
            continue;
        }
        let (ch, next_i) = if b == b'&' {
            let rest = &raw[i..];
            if rest.starts_with("&amp;") {
                ('&', i + 5)
            } else if rest.starts_with("&quot;") {
                ('"', i + 6)
            } else if rest.starts_with("&apos;") {
                ('\'', i + 6)
            } else if rest.starts_with("&#39;") {
                ('\'', i + 5)
            } else if rest.starts_with("&#x27;") {
                ('\'', i + 6)
            } else if rest.starts_with("&lt;") {
                ('<', i + 4)
            } else if rest.starts_with("&gt;") {
                ('>', i + 4)
            } else if rest.starts_with("&nbsp;") {
                (' ', i + 6)
            } else {
                ('&', i + 1)
            }
        } else {
            let c = raw[i..].chars().next().unwrap();
            (c, i + c.len_utf8())
        };
        i = next_i;

        let mapped = match ch {
            '\u{2014}' | '\u{2013}' => '-',
            '\r' => continue,
            c => c,
        };
        if mapped.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(mapped);
        }
    }
    out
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

/// Namespaces PoE 2 tracked goals inside `tracked_goals` so PoE 2 `"Standard"` never collides
/// with PoE 1 `"Standard"` while reusing all atomic SQLite goal queries and cleanup logic.
pub fn poe2_goal_db_league_key(league: &str) -> String {
    format!("poe2:{}", league.trim())
}

pub fn canonical_item_class(raw_cat: &str, reported_class: Option<u8>) -> u8 {
    let cat = raw_cat.trim();
    if cat.starts_with("Unique")
        || matches!(cat, "ForbiddenJewel" | "ShrineBelt")
    {
        return 3;
    }
    if matches!(
        cat,
        "SkillGem"
            | "ImbuedGem"
            | "Uncut Gem"
            | "UncutGems"
            | "Lineage Support"
            | "LineageSupportGems"
    ) {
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
        || matches!(
            cat,
            "Thread"
                | "Astrolabe"
                | "ScryingOrb"
                | "Wombgift"
                | "Rune"
                | "Runes"
                | "Soul Core"
                | "SoulCores"
                | "Essence"
                | "Essences"
                | "Delirium"
                | "Breach"
                | "Expedition"
                | "Ritual"
                | "Abyss"
                | "Idol"
                | "Idols"
                | "Verisium"
        )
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

/// Parses daily historic price series from `poe.ninja/poe2/api/economy/exchange/current/details`,
/// converting rates into Exalted Orbs (PoE 2's base trade denomination).
pub fn parse_poe2_exchange_details_history(body: &str, divine_exalted: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(pairs) = root.get("pairs").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let div_ex = divine_exalted.max(1.0);

    // Prefer the `divine` pair (highest liquidity on poe.ninja/poe2), falling back to `exalted` or first pair.
    let chosen = pairs
        .iter()
        .find(|p| {
            p.get("id")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("divine"))
                && p.get("history")
                    .and_then(|h| h.as_array())
                    .is_some_and(|a| !a.is_empty())
        })
        .or_else(|| {
            pairs.iter().find(|p| {
                p.get("id")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("exalted"))
                    && p.get("history")
                        .and_then(|h| h.as_array())
                        .is_some_and(|a| !a.is_empty())
            })
        })
        .or_else(|| {
            pairs.iter().find(|p| {
                p.get("history")
                    .and_then(|h| h.as_array())
                    .is_some_and(|a| !a.is_empty())
            })
        });

    let Some(pair_obj) = chosen else {
        return Vec::new();
    };
    let pair_id = pair_obj
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("divine");
    let multiplier = if pair_id.eq_ignore_ascii_case("exalted") {
        1.0
    } else {
        div_ex
    };

    let Some(hist_arr) = pair_obj.get("history").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut pts: Vec<GoalHistoryPoint> = Vec::with_capacity(hist_arr.len());
    for row in hist_arr {
        let Some(ts_s) = row.get("timestamp").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(ts) = DateTime::parse_from_rfc3339(ts_s) else {
            continue;
        };
        let Some(rate) = row
            .get("rate")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            continue;
        };
        let vol = row
            .get("volumePrimaryValue")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        pts.push(GoalHistoryPoint {
            timestamp: ts.with_timezone(&Utc),
            chaos_value: rate * multiplier,
            listing_count: vol.round().clamp(0.0, u32::MAX as f64) as u32,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

/// Parses `api.poe2scout.com/poe2/Leagues/{league}/Items/{itemId}/DailyStatsHistory` JSON
/// into chronologically sorted `GoalHistoryPoint` entries scaled to the active league's Exalted rate.
pub fn parse_poe2scout_daily_stats_history(body: &str, price_scale: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(rows) = root.get("DailyStats").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let scale = if price_scale.is_finite() && price_scale > 0.0 {
        price_scale
    } else {
        1.0
    };
    let mut pts: Vec<GoalHistoryPoint> = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(day_s) = row.get("Time").and_then(|v| v.as_str()) else {
            continue;
        };
        let ts = if let Ok(nd) = chrono::NaiveDate::parse_from_str(day_s.trim(), "%Y-%m-%d") {
            let Some(ndt) = nd.and_hms_opt(0, 0, 0) else {
                continue;
            };
            DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc)
        } else if let Ok(dt) = DateTime::parse_from_rfc3339(day_s.trim()) {
            dt.with_timezone(&Utc)
        } else {
            continue;
        };
        let Some(price) = row
            .get("Close")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0)
            .or_else(|| {
                row.get("Average")
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite() && *v > 0.0)
            })
        else {
            continue;
        };
        let vol = row
            .get("Volume")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        pts.push(GoalHistoryPoint {
            timestamp: ts,
            chaos_value: price * scale,
            listing_count: vol,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

/// Parses `api.poe2scout.com/poe2/Leagues/{league}/Items/{itemId}/History` JSON fallback
/// into chronologically sorted `GoalHistoryPoint` entries scaled to the active league's Exalted rate.
pub fn parse_poe2scout_item_history(body: &str, price_scale: f64) -> Vec<GoalHistoryPoint> {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(rows) = root.get("PriceHistory").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let scale = if price_scale.is_finite() && price_scale > 0.0 {
        price_scale
    } else {
        1.0
    };
    let mut pts: Vec<GoalHistoryPoint> = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(ts_s) = row.get("Time").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(dt) = DateTime::parse_from_rfc3339(ts_s.trim()) else {
            continue;
        };
        let Some(price) = row
            .get("Price")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            continue;
        };
        let qty = row
            .get("Quantity")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        pts.push(GoalHistoryPoint {
            timestamp: dt.with_timezone(&Utc),
            chaos_value: price * scale,
            listing_count: qty,
        });
    }
    pts.sort_by_key(|p| p.timestamp);
    pts.dedup_by_key(|p| p.timestamp);
    pts
}

/// Official Path of Exile 2 `Mage's Legacy` affix definition for `Mageblood` (`Utility Belt`),
/// backed by GGG Trade 2 stat filter `explicit.stat_264262054|1..14`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poe2MagesLegacy {
    pub name: &'static str,
    pub stat_id: &'static str,
    pub short_effect: &'static str,
    pub full_effect: &'static str,
}

pub const POE2_MAGES_LEGACIES: &[Poe2MagesLegacy] = &[
    Poe2MagesLegacy {
        name: "Amethyst",
        stat_id: "explicit.stat_264262054|1",
        short_effect: "+45% Chaos Res",
        full_effect: "+45% to Chaos Resistance",
    },
    Poe2MagesLegacy {
        name: "Basalt",
        stat_id: "explicit.stat_264262054|2",
        short_effect: "150% inc. Armour",
        full_effect: "150% increased Armour",
    },
    Poe2MagesLegacy {
        name: "Bismuth",
        stat_id: "explicit.stat_264262054|3",
        short_effect: "+45% All Ele Res",
        full_effect: "+45% to all Elemental Resistances",
    },
    Poe2MagesLegacy {
        name: "Diamond",
        stat_id: "explicit.stat_264262054|4",
        short_effect: "75% inc. Crit Chance",
        full_effect: "75% increased Critical Hit Chance",
    },
    Poe2MagesLegacy {
        name: "Gold",
        stat_id: "explicit.stat_264262054|5",
        short_effect: "45% inc. Rarity",
        full_effect: "45% increased Rarity of Items found",
    },
    Poe2MagesLegacy {
        name: "Granite",
        stat_id: "explicit.stat_264262054|6",
        short_effect: "+2000 Armour",
        full_effect: "+2000 to Armour",
    },
    Poe2MagesLegacy {
        name: "Jade",
        stat_id: "explicit.stat_264262054|7",
        short_effect: "+2000 Evasion",
        full_effect: "+2000 to Evasion Rating",
    },
    Poe2MagesLegacy {
        name: "Quicksilver",
        stat_id: "explicit.stat_264262054|8",
        short_effect: "30% inc. Move Speed",
        full_effect: "30% increased Movement Speed",
    },
    Poe2MagesLegacy {
        name: "Ruby",
        stat_id: "explicit.stat_264262054|9",
        short_effect: "+60% Fire & +5% Max Fire Res",
        full_effect: "+60% to Fire Resistance and +5% to Maximum Fire Resistance",
    },
    Poe2MagesLegacy {
        name: "Sapphire",
        stat_id: "explicit.stat_264262054|10",
        short_effect: "+60% Cold & +5% Max Cold Res",
        full_effect: "+60% to Cold Resistance and +5% to Maximum Cold Resistance",
    },
    Poe2MagesLegacy {
        name: "Silver",
        stat_id: "explicit.stat_264262054|11",
        short_effect: "30% inc. Skill Speed",
        full_effect: "30% increased Skill Speed",
    },
    Poe2MagesLegacy {
        name: "Stibnite",
        stat_id: "explicit.stat_264262054|12",
        short_effect: "150% inc. Evasion",
        full_effect: "150% increased Evasion Rating",
    },
    Poe2MagesLegacy {
        name: "Sulphur",
        stat_id: "explicit.stat_264262054|13",
        short_effect: "60% inc. Damage, Consecrated Ground",
        full_effect: "60% increased Damage and Consecrated Ground (2.5m)",
    },
    Poe2MagesLegacy {
        name: "Topaz",
        stat_id: "explicit.stat_264262054|14",
        short_effect: "+60% Light & +5% Max Light Res",
        full_effect: "+60% to Lightning Resistance and +5% to Maximum Lightning Resistance",
    },
];

pub fn is_poe2_mageblood_goal(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("Mageblood")
}

pub fn lookup_poe2_mages_legacy(name: &str) -> Option<&'static Poe2MagesLegacy> {
    let cleaned = name
        .trim()
        .strip_prefix("Legacy of ")
        .or_else(|| name.trim().strip_prefix("legacy of "))
        .unwrap_or(name.trim())
        .trim();
    POE2_MAGES_LEGACIES
        .iter()
        .find(|l| l.name.eq_ignore_ascii_case(cleaned))
}

/// Parses a persisted PoE 2 `Mageblood` variant (e.g. `"2x Quicksilver, Silver, Gold"`) into
/// 4 ordered affix slots.
pub fn parse_poe2_mageblood_slots(variant: &str) -> [Option<&'static str>; 4] {
    let mut slots: [Option<&'static str>; 4] = [None; 4];
    let mut idx = 0usize;
    for part in variant.split(',') {
        let p = part.trim();
        if p.is_empty() || idx >= 4 {
            continue;
        }
        let (count, name_part) = if let Some((num_s, rest)) = p.split_once('x').or_else(|| p.split_once('X')) {
            if let Ok(n) = num_s.trim().parse::<usize>() {
                (n.clamp(1, 4), rest.trim())
            } else {
                (1, p)
            }
        } else {
            (1, p)
        };
        if let Some(leg) = lookup_poe2_mages_legacy(name_part) {
            for _ in 0..count {
                if idx < 4 {
                    slots[idx] = Some(leg.name);
                    idx += 1;
                }
            }
        }
    }
    slots
}

/// Aggregates selected PoE 2 `Mageblood` slots into `(legacy, count)` pairs sorted by descending
/// count then alphabetically by Legacy name.
pub fn poe2_mageblood_legacy_counts(
    slots: &[Option<&str>; 4],
) -> Vec<(&'static Poe2MagesLegacy, u32)> {
    let mut counts: Vec<(&'static Poe2MagesLegacy, u32)> = Vec::new();
    for slot in slots.iter().flatten() {
        if let Some(leg) = lookup_poe2_mages_legacy(slot) {
            if let Some((_, c)) = counts.iter_mut().find(|(l, _)| l.name == leg.name) {
                *c += 1;
            } else {
                counts.push((leg, 1));
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(b.0.name)));
    counts
}

/// Counts total duplicate `Mage's Legacy` stacks across the 4 slots (e.g. `2x Quicksilver, 2x Silver`
/// has `2` duplicates; `4x Quicksilver` has `3` duplicates).
pub fn poe2_mageblood_duplicate_count(slots: &[Option<&str>; 4]) -> u32 {
    poe2_mageblood_legacy_counts(slots)
        .into_iter()
        .map(|(_, c)| c.saturating_sub(1))
        .sum()
}

/// Formats 4 PoE 2 `Mageblood` slots into a canonical variant string (empty if all slots are `Any`).
pub fn format_poe2_mageblood_variant(slots: &[Option<&str>; 4]) -> String {
    let counts = poe2_mageblood_legacy_counts(slots);
    counts
        .into_iter()
        .map(|(leg, c)| {
            if c > 1 {
                format!("{c}x {}", leg.name)
            } else {
                leg.name.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Builds the official GGG Trade 2 search payload for a PoE 2 `Mageblood` matching `slots`.
pub fn build_poe2_mageblood_trade_query(slots: &[Option<&str>; 4]) -> serde_json::Value {
    let counts = poe2_mageblood_legacy_counts(slots);
    let filters: Vec<serde_json::Value> = counts
        .into_iter()
        .map(|(leg, c)| {
            serde_json::json!({
                "id": leg.stat_id,
                "value": { "min": c }
            })
        })
        .collect();
    let stats = if filters.is_empty() {
        Vec::new()
    } else {
        vec![serde_json::json!({
            "type": "and",
            "filters": filters
        })]
    };
    serde_json::json!({
        "query": {
            "status": { "option": "securable" },
            "name": "Mageblood",
            "type": "Utility Belt",
            "stats": stats
        },
        "sort": { "price": "asc" }
    })
}

fn poe2_trade2_price_to_exalted(
    amount: f64,
    currency: &str,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Option<f64> {
    if !amount.is_finite() || amount <= 0.0 {
        return None;
    }
    match currency.trim().to_ascii_lowercase().as_str() {
        "exalted" | "exalted-orb" => Some(amount),
        "divine" | "divine-orb" if divine_exalted > 0.0 => Some(amount * divine_exalted),
        "chaos" | "chaos-orb" if divine_exalted > 0.0 && divine_chaos > 0.0 => {
            Some(amount * (divine_exalted / divine_chaos))
        }
        "mirror" | "mirror-of-kalandra" if divine_exalted > 0.0 && mirror_divine > 0.0 => {
            Some(amount * mirror_divine * divine_exalted)
        }
        _ => None,
    }
}

/// Parses a GGG Trade 2 `/api/trade2/fetch/...` payload into a price-fixer-resistant market price
/// in Exalted Orbs (median of lowest listings, skipping the single lowest outlier when 4+ exist).
pub fn parse_poe2_trade2_fetch_exalted(
    body: &str,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Option<f64> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let rows = root.get("result").and_then(|v| v.as_array())?;
    let mut prices: Vec<f64> = rows
        .iter()
        .filter_map(|row| {
            let p = row.get("listing")?.get("price")?;
            let amount = p.get("amount")?.as_f64()?;
            let cur = p.get("currency")?.as_str()?;
            poe2_trade2_price_to_exalted(amount, cur, divine_exalted, divine_chaos, mirror_divine)
        })
        .collect();
    if prices.is_empty() {
        return None;
    }
    prices.sort_by(|a, b| a.total_cmp(b));
    let slice = if prices.len() >= 4 {
        &prices[1..prices.len().min(6)]
    } else {
        &prices[..]
    };
    let mid = slice.len() / 2;
    let est = if slice.len().is_multiple_of(2) {
        (slice[mid - 1] + slice[mid]) * 0.5
    } else {
        slice[mid]
    };
    (est.is_finite() && est > 0.0).then_some(est)
}

/// Queries GGG's public Trade 2 search & fetch API for live PoE 2 `Mageblood` listings matching
/// `slots` in `trade_league`, paced through the shared GGG Trade Search & Fetch rate limiters.
/// Returns `(estimated_exalted_price, total_live_listings)`.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_poe2_trade2_mageblood_price(
    client: &reqwest::Client,
    trade_search_limiter: &crate::rate_limit::GggRateLimiter,
    trade_fetch_limiter: &crate::rate_limit::GggRateLimiter,
    trade_league: &str,
    slots: &[Option<&str>; 4],
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
) -> Result<(f64, u32)> {
    let lg = trade_league.trim();
    let enc_lg = urlencoding::encode(if lg.is_empty() { "Standard" } else { lg });
    let search_url = format!("https://www.pathofexile.com/api/trade2/search/poe2/{enc_lg}");
    let body = build_poe2_mageblood_trade_query(slots);
    if !trade_search_limiter.acquire_cancellable(None).await {
        anyhow::bail!("Trade 2 search cancelled");
    }
    let resp = client
        .post(&search_url)
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .header("Accept", "application/json")
        .json(&body)
        .timeout(Duration::from_secs(12))
        .send()
        .await?;
    trade_search_limiter.record_response_headers(resp.headers(), resp.status().as_u16());
    if !resp.status().is_success() {
        anyhow::bail!("Trade 2 search returned HTTP {}", resp.status());
    }
    let search_val: serde_json::Value = resp.json().await?;
    let total = search_val
        .get("total")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;
    let qid = search_val
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ids: Vec<&str> = search_val
        .get("result")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .take(8)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if total == 0 || ids.is_empty() || qid.is_empty() {
        return Ok((0.0, total));
    }
    if !trade_fetch_limiter.acquire_cancellable(None).await {
        anyhow::bail!("Trade 2 fetch cancelled");
    }
    let fetch_url = format!(
        "https://www.pathofexile.com/api/trade2/fetch/{}?query={}&realm=poe2",
        ids.join(","),
        urlencoding::encode(qid)
    );
    let fresp = client
        .get(&fetch_url)
        .header("User-Agent", crate::app_info::GGG_USER_AGENT)
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(12))
        .send()
        .await?;
    trade_fetch_limiter.record_response_headers(fresp.headers(), fresp.status().as_u16());
    if !fresp.status().is_success() {
        anyhow::bail!("Trade 2 fetch returned HTTP {}", fresp.status());
    }
    let ftext = fresp.text().await?;
    let est_ex = parse_poe2_trade2_fetch_exalted(&ftext, divine_exalted, divine_chaos, mirror_divine)
        .unwrap_or(0.0);
    Ok((est_ex, total))
}

fn collapse_repeated_mod_lines(mods: &mut Vec<String>) {
    let mut order: Vec<(String, u32)> = Vec::with_capacity(mods.len());
    for raw in mods.drain(..) {
        let cleaned = clean_mod_line(&raw);
        if cleaned.is_empty() {
            continue;
        }
        if let Some((_, cnt)) = order
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(&cleaned))
        {
            *cnt += 1;
        } else {
            order.push((cleaned, 1));
        }
    }
    for (line, cnt) in order {
        if cnt == 1 {
            mods.push(line);
        } else {
            let formatted = match line.to_ascii_lowercase().as_str() {
                "random desecrated prefix" => format!("Rolls {cnt} Random Desecrated Prefixes"),
                "random desecrated suffix" => format!("Rolls {cnt} Random Desecrated Suffixes"),
                "lich's desecrated prefix" => format!("Rolls {cnt} Lich's Desecrated Prefixes"),
                "lich's desecrated suffix" => format!("Rolls {cnt} Lich's Desecrated Suffixes"),
                _ => format!("{cnt}x {line}"),
            };
            mods.push(formatted);
        }
    }
}

/// Cleans and normalizes PoE 2 unique item modifiers from `poe2db.tw` so no unique displays
/// repeated raw placeholders (e.g. 4x `Legacy of Mage's Legacy` or 2x `[Custom Desecrated prefix]`),
/// leaked datamined stat strings, or empty bodies (e.g. `Megalomaniac`).
pub fn normalize_poe2_unique_mods(
    name: &str,
    variant: &str,
    implicit_mods: &mut Vec<String>,
    explicit_mods: &mut Vec<String>,
) {
    collapse_repeated_mod_lines(implicit_mods);

    if is_poe2_mageblood_goal(name) {
        explicit_mods.retain(|m| {
            let low = m.trim().to_ascii_lowercase();
            !low.contains("legacy of mage's legacy") && !low.starts_with("legacy of ")
        });
        collapse_repeated_mod_lines(explicit_mods);

        let slots = parse_poe2_mageblood_slots(variant);
        let counts = poe2_mageblood_legacy_counts(&slots);
        let mut prefix_lines: Vec<String> = Vec::new();
        if counts.is_empty() {
            prefix_lines.push("Rolls 4 Random Mage's Legacies (duplicates stack)".to_string());
        } else {
            for (leg, cnt) in counts {
                if cnt > 1 {
                    prefix_lines.push(format!(
                        "{cnt}x Legacy of {} ({})",
                        leg.name, leg.short_effect
                    ));
                } else {
                    prefix_lines.push(format!("Legacy of {} ({})", leg.name, leg.short_effect));
                }
            }
        }
        let has_dup_mod = explicit_mods
            .iter()
            .any(|m| m.to_ascii_lowercase().contains("increased effect per duplicate"));
        if !has_dup_mod {
            explicit_mods.push(
                "All Mage's Legacies have (25-50)% increased effect per duplicate Mage's Legacy you have"
                    .to_string(),
            );
        }
        prefix_lines.extend(std::mem::take(explicit_mods));
        *explicit_mods = prefix_lines;
        return;
    }

    collapse_repeated_mod_lines(explicit_mods);

    if name.trim().eq_ignore_ascii_case("Megalomaniac") && explicit_mods.is_empty() {
        explicit_mods.push("Allocates 2 Random Notable Passive Skills".to_string());
    }
}

async fn fetch_poe2db_tooltip_by_slug(
    client: &reqwest::Client,
    slug: &str,
    raw_category: &str,
) -> Result<PoedbTooltipData> {
    if slug.is_empty() {
        anyhow::bail!("Empty poe2db slug");
    }
    let url = format!("https://poe2db.tw/us/{}", urlencoding::encode(slug));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("poe2db returned HTTP {}", resp.status());
    }
    let html = resp.text().await?;
    parse_poedb_popup_html_for_category(&html, raw_category, false, "")
        .context("No usable newItemPopup in poe2db HTML")
}

/// Fetches PoE 2 goal details concurrently from `poe2scout` (for Uniques) or `poe.ninja/poe2`
/// (for exchange items), GGG Trade 2 (for custom PoE 2 `Mageblood` affix combinations),
/// plus `poe2db.tw` (authentic PoE 2 item properties, mods, and flavour text).
#[allow(clippy::too_many_arguments)]
pub async fn fetch_poe2_goal_item_details_with_client(
    client: &reqwest::Client,
    trade_search_limiter: &crate::rate_limit::GggRateLimiter,
    trade_fetch_limiter: &crate::rate_limit::GggRateLimiter,
    league: &str,
    name: &str,
    variant: &str,
    raw_category: &str,
    api_type: &str,
    details_id: &str,
    scout_league: &str,
    scout_item_id: Option<u64>,
    scout_exalted_scale: f64,
    fallback_base_type: &str,
    fallback_listing_count: u32,
    fallback_exalted: f64,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
    fallback_icon: &str,
    fallback_sparkline: &[f32],
) -> GoalDetailsPayload {
    let history_fut = async {
        if let Some(item_id) = scout_item_id {
            if !scout_league.trim().is_empty() {
                let enc_lg = urlencoding::encode(scout_league.trim());
                let daily_url = format!(
                    "{}/poe2/Leagues/{enc_lg}/Items/{item_id}/DailyStatsHistory?dayCount=90",
                    crate::poe2_pricing::POE2SCOUT_API_BASE
                );
                if let Ok(resp) = client
                    .get(&daily_url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            let pts = parse_poe2scout_daily_stats_history(&text, scout_exalted_scale);
                            if !pts.is_empty() {
                                return pts;
                            }
                        }
                    }
                }
                let hist_url = format!(
                    "{}/poe2/Leagues/{enc_lg}/Items/{item_id}/History?logCount=90&referenceCurrency=exalted",
                    crate::poe2_pricing::POE2SCOUT_API_BASE
                );
                if let Ok(resp) = client
                    .get(&hist_url)
                    .header("User-Agent", crate::app_info::USER_AGENT)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            let pts = parse_poe2scout_item_history(&text, scout_exalted_scale);
                            if !pts.is_empty() {
                                return pts;
                            }
                        }
                    }
                }
            }
            return Vec::new();
        }
        if api_type.trim().is_empty() || details_id.trim().is_empty() {
            return Vec::new();
        }
        let url = format!(
            "https://poe.ninja/poe2/api/economy/exchange/current/details?league={}&type={}&id={}",
            urlencoding::encode(league.trim()),
            urlencoding::encode(api_type.trim()),
            urlencoding::encode(details_id.trim()),
        );
        let Ok(resp) = client
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(text) = resp.text().await else {
            return Vec::new();
        };
        parse_poe2_exchange_details_history(&text, divine_exalted)
    };

    let poe2db_fut = async {
        let slug = poedb_slug(name);
        if let Ok(parsed) = fetch_poe2db_tooltip_by_slug(client, &slug, raw_category).await {
            return Some(parsed);
        }
        if name.contains('\'') || name.contains('\u{2019}') {
            let alt_apos = name.trim().replace(' ', "_");
            if !alt_apos.is_empty() && alt_apos != slug {
                if let Ok(parsed) =
                    fetch_poe2db_tooltip_by_slug(client, &alt_apos, raw_category).await
                {
                    return Some(parsed);
                }
            }
        }
        if let Some(paren) = name.find('(') {
            let trimmed = name[..paren].trim();
            let alt = poedb_slug(trimmed);
            if !alt.is_empty() && alt != slug {
                if let Ok(parsed) = fetch_poe2db_tooltip_by_slug(client, &alt, raw_category).await {
                    return Some(parsed);
                }
            }
        }
        None
    };

    let mb_slots = is_poe2_mageblood_goal(name).then(|| parse_poe2_mageblood_slots(variant));
    let is_custom_mageblood = mb_slots
        .as_ref()
        .is_some_and(|s| s.iter().any(|x| x.is_some()));

    let trade2_fut = async {
        if let Some(slots) = mb_slots.filter(|s| s.iter().any(|x| x.is_some())) {
            fetch_poe2_trade2_mageblood_price(
                client,
                trade_search_limiter,
                trade_fetch_limiter,
                league,
                &slots,
                divine_exalted,
                divine_chaos,
                mirror_divine,
            )
            .await
            .ok()
        } else {
            None
        }
    };

    let (mut history, tooltip_opt, trade2_opt) = tokio::join!(history_fut, poe2db_fut, trade2_fut);
    if history.is_empty() && fallback_exalted > 0.0 && !fallback_sparkline.is_empty() {
        history = build_history_from_sparkline(fallback_exalted, fallback_sparkline);
    }

    let (last_unit, listing_count) = if is_custom_mageblood {
        if let Some((trade_ex, trade_total)) = trade2_opt {
            let unit = if trade_ex > 0.0 {
                trade_ex
            } else {
                fallback_exalted
            };
            (unit, trade_total)
        } else {
            (fallback_exalted, fallback_listing_count)
        }
    } else {
        let unit = if fallback_exalted > 0.0 {
            fallback_exalted
        } else {
            history
                .last()
                .map(|p| p.chaos_value)
                .filter(|&v| v > 0.0)
                .unwrap_or(0.0)
        };
        let count = if fallback_listing_count > 0 {
            fallback_listing_count
        } else {
            history
                .last()
                .map(|p| p.listing_count)
                .unwrap_or(0)
        };
        (unit, count)
    };

    let mut payload = GoalDetailsPayload {
        icon: fallback_icon.to_string(),
        base_type: fallback_base_type.to_string(),
        level_required: None,
        item_class: canonical_item_class(raw_category, None),
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count,
        last_unit_chaos: last_unit,
        history,
    };

    if let Some(tip) = tooltip_opt {
        if payload.icon.trim().is_empty() && !tip.icon.trim().is_empty() {
            payload.icon = tip.icon;
        }
        if !tip.base_type.trim().is_empty() {
            payload.base_type = tip.base_type;
        }
        payload.level_required = tip.level_required;
        payload.properties = tip.properties;
        payload.implicit_mods = tip.implicit_mods;
        payload.explicit_mods = tip.explicit_mods;
        payload.mutated_mods = tip.mutated_mods;
        payload.sec_descr = tip.sec_descr;
        payload.corrupted = tip.corrupted;
        payload.flavour_text = tip.flavour_text;
        payload.description = tip.description;
    }

    normalize_poe2_unique_mods(
        name,
        variant,
        &mut payload.implicit_mods,
        &mut payload.explicit_mods,
    );

    payload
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
        let mut padded = String::from("<div class=\"newItemPopup UniquePopup\"><div class=\"itemName\"><span class=\"lc\">Mageblood</span></div><div class=\"itemName typeLine\"><span class=\"lc\">Heavy Belt</span></div></div><div class=\"itemboximage\">");
        while padded.len() < 12_050 {
            padded.push('—');
        }
        let parsed_padded = parse_poedb_popup_html(&padded).expect("multibyte boundary safe");
        assert_eq!(parsed_padded.base_type, "Heavy Belt");
    }

    #[test]
    fn parses_foulborn_multi_popup_gems_corrupted_and_filters_internal_poedb_stats() {
        // 1. Mageblood page with Foulborn Uniques table underneath must NOT duplicate Leftmost mod
        //    on normal Mageblood, AND must extract Foulborn Rightmost mutated mod when is_foulborn=true!
        let mb_with_foulborn = r#"
        <div class="newItemPopup UniquePopup  ">
          <div class="itemHeader doubleLine">
            <div class="itemName"><span class="lc">Mageblood</span></div>
            <div class="itemName typeLine"><span class="lc">Heavy Belt</span></div>
          </div>
          <div class="content">
            <div class="Stats">
              <div class="property">Belts</div>
              <div class="requirements">Requires Level <span class="colourDefault">44</span></div>
              <div class="implicitMod">+(25-35) to Strength</div>
              <div class="explicitMod">Magic Utility Flasks cannot be Used</div>
              <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
            </div>
            <div class="FlavourText">Rivers of power course through your veins.</div>
          </div>
        </div>
        <div class="card mb-2">
          <h5 class="card-header">Foulborn Uniques /1 </h5>
          <table><tbody><tr><td>
            <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
            <div><span class="mutatedMod"><div>Rightmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div></span></div>
          </td></tr></tbody></table>
        </div>
        "#;
        let normal_mb = parse_poedb_popup_html_for_category(
            mb_with_foulborn,
            "UniqueAccessory",
            false,
            "5 Flasks, Heavy Belt",
        )
        .expect("normal mageblood");
        assert_eq!(normal_mb.explicit_mods.len(), 2, "must not scrape Foulborn table into normal popup");
        assert!(normal_mb.mutated_mods.is_empty());

        let mut foulborn_mb = parse_poedb_popup_html_for_category(
            mb_with_foulborn,
            "UniqueAccessory",
            true,
            "5 Flasks, Heavy Belt",
        )
        .expect("foulborn mageblood");
        assert_eq!(
            foulborn_mb.foulborn_replaced_mods,
            vec!["Leftmost (2-4) Magic Utility Flasks constantly apply their Flask Effects to you"]
        );
        adapt_flask_count_mods(&mut foulborn_mb.mutated_mods, "5 Flasks, Heavy Belt");
        assert_eq!(
            foulborn_mb.mutated_mods,
            vec!["Rightmost 5 Magic Utility Flasks constantly apply their Flask Effects to you"]
        );

        // 2. Multi-popup pages: Diamond Flask skips GemPopup buff; Screaming Invitation skips craftPopup;
        //    Cortex picks UniquePopup over NormalItemPopup.
        let flask_html = r#"
        <div class="newItemPopup GemPopup  "><div class="content"><div class="Stats"><div class="secDescrText">Buff</div><div class="explicitMod">critical_strike_chance_+%</div></div></div></div>
        <div class="newItemPopup NormalPopup  "><div class="content"><div class="Stats"><div class="property">Utility Flasks</div><div class="property">Lasts 6 Seconds</div><div class="explicitMod">100% increased Global Critical Strike Chance</div></div></div></div>
        "#;
        let fl = parse_poedb_popup_html_for_category(flask_html, "Flask", false, "85+")
            .expect("diamond flask");
        assert_eq!(fl.properties, vec!["Utility Flasks", "Lasts 6 Seconds"]);
        assert_eq!(
            fl.explicit_mods,
            vec!["100% increased Global Critical Strike Chance"]
        );

        let inv_html = r#"
        <div id="craftPopup" class="newItemPopup normalPopup  "><div class="itemName typeLine"><span class="lc">Crafting Project</span></div></div>
        <div class="newItemPopup NormalPopup  "><div class="content"><div class="Stats"><div class="property">Misc Map Items</div><div class="property">Area Level: 84</div></div><div class="default fst-italic">Open portals to The Eater of Worlds.</div></div></div>
        "#;
        let inv = parse_poedb_popup_html_for_category(inv_html, "Invitation", false, "")
            .expect("screaming invitation");
        assert_eq!(inv.properties, vec!["Misc Map Items", "Area Level: 84"]);
        assert!(inv.description.contains("Eater of Worlds"));

        // 3. Tabula Rasa filters internal `<span class="secondary">` stats and cleans `[Six Linked]`
        let tabula_html = r#"
        <div class="newItemPopup UniquePopup  ">
          <div class="itemHeader doubleLine"><div class="itemName"><span class="lc">Tabula Rasa</span></div><div class="itemName typeLine"><span class="lc">Simple Robe</span></div></div>
          <div class="content"><div class="Stats">
            <div class="property">Body Armours</div>
            <div class="explicitMod"><span class="secondary">local six linked white sockets [1]</span></div>
            <div class="explicitMod">[Six Linked]</div>
            <div class="explicitMod">[Sockets are White]</div>
          </div></div>
        </div>
        "#;
        let tab = parse_poedb_popup_html_for_category(tabula_html, "UniqueArmour", false, "")
            .expect("tabula");
        assert_eq!(tab.explicit_mods, vec!["Six Linked", "Sockets are White"]);

        // 4. Skill Gem secDescrText & The Adorned corrupted flag
        let gem_html = r#"
        <div class="newItemPopup GemPopup  ">
          <div class="content"><div class="Stats">
            <div class="property">Spell, AoE, Chaos</div>
            <div class="requirements">Requires Level (12-70)</div>
            <div class="secDescrText">Releases a delayed burst of chaos and lightning damage.</div>
            <div class="explicitMod">Deals 22 to 440 Chaos Damage</div>
            <div class="corrupted">Corrupted</div>
          </div></div>
        </div>
        "#;
        let gem = parse_poedb_popup_html_for_category(gem_html, "SkillGem", false, "21/23c")
            .expect("skill gem");
        assert_eq!(gem.level_required, Some(12));
        assert!(gem.sec_descr.contains("delayed burst"));
        assert!(gem.corrupted);

        // 5. Category synthesis & candidate slugs across all special categories
        assert!(is_exchange_category("Astrolabe"));
        assert!(is_exchange_category("Thread"));
        assert_eq!(
            poedb_candidate_slugs("Foulborn Mageblood", "Heavy Belt", "UniqueAccessory"),
            vec!["Mageblood", "Foulborn_Mageblood"]
        );
        assert_eq!(
            poedb_candidate_slugs(
                "Vaal Ice Nova (Ice Nova of Deep Freeze)",
                "",
                "SkillGem"
            )[0],
            "Ice_Nova_of_Deep_Freeze"
        );
        assert_eq!(
            poedb_candidate_slugs("Defiled Cathedral", "Scrying Orb", "ScryingOrb"),
            vec!["Scrying_Orb"]
        );

        let mut cj = GoalDetailsPayload {
            icon: String::new(),
            base_type: "Small Cluster Jewel".to_string(),
            level_required: None,
            item_class: 2,
            properties: Vec::new(),
            enchant_mods: Vec::new(),
            implicit_mods: Vec::new(),
            explicit_mods: Vec::new(),
            mutated_mods: Vec::new(),
            sec_descr: String::new(),
            corrupted: false,
            flavour_text: String::new(),
            description: String::new(),
            tooltip_rev: GOAL_TOOLTIP_REV,
            listing_count: 0,
            last_unit_chaos: 500.0,
            history: Vec::new(),
        };
        apply_category_enrichment(
            &mut cj,
            "6% increased Mana Reservation Efficiency of Skills",
            "3 passives, 84",
            "ClusterJewel",
        );
        assert!(cj.properties.iter().any(|p| p == "Item Level: 84"));
        assert!(cj.enchant_mods.iter().any(|m| m == "Adds 3 Passive Skills"));
        assert!(cj
            .enchant_mods
            .iter()
            .any(|m| m.contains("Mana Reservation Efficiency")));
        assert!(cj.description.contains("Passive Skill Tree"));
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
        // PoE 2 exchange & gem categories
        assert_eq!(canonical_item_class("Soul Core", None), 5);
        assert_eq!(canonical_item_class("Uncut Gem", None), 4);
        assert_eq!(canonical_item_class("Lineage Support", None), 4);
    }

    #[test]
    fn parses_poe2_exchange_details_history_and_poe2db_item_popups() {
        let hist_json = r#"{
            "pairs": [
                {
                    "id": "divine",
                    "rate": 0.5,
                    "history": [
                        {"timestamp": "2026-12-08T00:00:00Z", "rate": 0.50, "volumePrimaryValue": 42.0},
                        {"timestamp": "2026-12-06T00:00:00Z", "rate": 0.40, "volumePrimaryValue": 31.0}
                    ]
                }
            ]
        }"#;
        let pts = parse_poe2_exchange_details_history(hist_json, 1000.0);
        assert_eq!(pts.len(), 2);
        // Sorted chronologically (Dec 6 then Dec 8) and converted to Exalted Orbs
        assert!((pts[0].chaos_value - 400.0).abs() < 0.01);
        assert!((pts[1].chaos_value - 500.0).abs() < 0.01);
        assert_eq!(pts[1].listing_count, 42);

        let scout_daily = r#"{
            "DailyStats": [
                {"Time": "2026-12-07", "Close": 81976.0, "Average": 81000.0, "Volume": 4537},
                {"Time": "2026-11-08", "Close": 79232.0, "Average": 79000.0, "Volume": 7075}
            ]
        }"#;
        let scout_pts = parse_poe2scout_daily_stats_history(scout_daily, 2.0);
        assert_eq!(scout_pts.len(), 2);
        assert!((scout_pts[0].chaos_value - 158_464.0).abs() < 0.1);
        assert!((scout_pts[1].chaos_value - 163_952.0).abs() < 0.1);
        assert_eq!(scout_pts[1].listing_count, 4537);

        let scout_raw = r#"{
            "PriceHistory": [
                {"Price": 14277.0, "Time": "2026-12-07T01:27:53Z", "Quantity": 1124},
                {"Price": 14318.0, "Time": "2026-12-06T19:27:53Z", "Quantity": 1116}
            ]
        }"#;
        let raw_pts = parse_poe2scout_item_history(scout_raw, 1.0);
        assert_eq!(raw_pts.len(), 2);
        assert!((raw_pts[0].chaos_value - 14318.0).abs() < 0.1);
        assert!((raw_pts[1].chaos_value - 14277.0).abs() < 0.1);
        assert_eq!(raw_pts[1].listing_count, 1124);

        let poe2db_html = r#"
        <div class="newItemPopup CurrencyPopup item-popup--poe2">
            <div class="itemHeader singleLine">
                <div class="itemName typeLine"><span class="lc">Soul Core of Azcapa</span></div>
            </div>
            <div class="content">
                <div class="Stats">
                    <div class="property">Soul Core</div>
                    <div class="property">Stack Size: <span class="colourDefault">1 / 10</span></div>
                    <div class="separator"></div>
                    <div class="implicitMod">Martial Weapon: <span class="mod-value">+15</span> to Spirit</div>
                    <div class="implicitMod">Gloves: <span class="mod-value">10</span>% increased Quantity of Gold Dropped by Slain Enemies</div>
                </div>
                <div class="separator"></div>
                <div class="default fst-italic">Place into an empty Rune Socket to apply its bonus.</div>
            </div>
        </div>
        <div class="itemboximage"><img src="https://cdn.poe2db.tw/image/Art/2DItems/Currency/SoulCoreAzcapa.webp"/></div>
        "#;
        let tip = parse_poedb_popup_html_for_category(poe2db_html, "Soul Core", false, "")
            .expect("poe2db Soul Core popup must parse cleanly");
        assert!(tip.properties.iter().any(|p| p.contains("Stack Size")));
        assert_eq!(tip.implicit_mods.len(), 2);
        assert!(tip.implicit_mods[0].contains("+15 to Spirit"));
        assert!(tip.description.contains("Rune Socket"));
    }

    #[test]
    fn poe2_mageblood_affix_codec_and_trade2_query_and_price_parser_work() {
        let slots = [
            Some("Quicksilver"),
            Some("Silver"),
            Some("Quicksilver"),
            None,
        ];
        let variant = format_poe2_mageblood_variant(&slots);
        assert_eq!(variant, "2x Quicksilver, Silver");
        assert_eq!(poe2_mageblood_duplicate_count(&slots), 1);

        let parsed = parse_poe2_mageblood_slots(&variant);
        assert_eq!(
            parsed,
            [
                Some("Quicksilver"),
                Some("Quicksilver"),
                Some("Silver"),
                None
            ]
        );

        let q = build_poe2_mageblood_trade_query(&parsed);
        assert_eq!(q["query"]["name"], "Mageblood");
        assert_eq!(q["query"]["type"], "Utility Belt");
        let filters = q["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(filters.len(), 2);
        assert_eq!(filters[0]["id"], "explicit.stat_264262054|8");
        assert_eq!(filters[0]["value"]["min"], 2);
        assert_eq!(filters[1]["id"], "explicit.stat_264262054|11");
        assert_eq!(filters[1]["value"]["min"], 1);

        // 5 listings: skips single lowest price-fixer outlier (500 div), takes median of [888, 900, 987, 988] = 943.5 div
        let fetch_json = r#"{
            "result": [
                {"listing": {"price": {"amount": 500, "currency": "divine"}}},
                {"listing": {"price": {"amount": 888, "currency": "divine"}}},
                {"listing": {"price": {"amount": 900, "currency": "divine"}}},
                {"listing": {"price": {"amount": 987, "currency": "divine"}}},
                {"listing": {"price": {"amount": 988, "currency": "divine"}}}
            ]
        }"#;
        let est_ex = parse_poe2_trade2_fetch_exalted(fetch_json, 1492.0, 20.0, 800.0).unwrap();
        assert!((est_ex - 943.5 * 1492.0).abs() < 1.0);
    }

    #[test]
    fn poe2_unique_tooltip_parser_cleans_internal_stats_placeholders_duplicates_and_level_req() {
        // 1. Mageblood with 4x repeated "Legacy of Mage's Legacy" + PoE 2 "Requires: Level 68"
        let mb_html = concat!(
            "<div class=\"newItemPopup UniquePopup item-popup--poe2\">",
            "<div class=\"itemHeader doubleLine\">",
            "<div class=\"itemName\"><span class=\"lc\">Mageblood</span></div>",
            "<div class=\"itemName typeLine\"><span class=\"lc\">Utility Belt</span></div>",
            "</div>",
            "<div class=\"content\"><div class=\"Stats\">",
            "<div class=\"requirements\">Requires: <span class='colourDefault'>Level 68</span></div>",
            "<div class=\"implicitMod\">Has (1<span class=\"ndash\">\u{2014}</span>3) Charm Slots</div>",
            "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
            "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
            "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
            "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
            "<div class=\"explicitMod\">All Mage's Legacies have (25<span class=\"ndash\">\u{2014}</span>50)% increased effect per duplicate Mage's Legacy you have</div>",
            "</div></div></div>"
        );
        let tip = parse_poedb_popup_html_for_category(mb_html, "UniqueAccessory", false, "")
            .expect("Mageblood popup must parse");
        assert_eq!(tip.level_required, Some(68));

        // Base Mageblood (no variant): collapses 4x placeholder into clear summary
        let mut imp_base = tip.implicit_mods.clone();
        let mut exp_base = tip.explicit_mods.clone();
        normalize_poe2_unique_mods("Mageblood", "", &mut imp_base, &mut exp_base);
        assert_eq!(exp_base.len(), 2);
        assert!(exp_base[0].contains("Rolls 4 Random Mage's Legacies"));
        assert!(exp_base[1].contains("(25-50)% increased effect per duplicate"));

        // Custom Mageblood (2x Quicksilver, Silver): shows exact selected Legacies & bonuses
        let mut imp_custom = tip.implicit_mods.clone();
        let mut exp_custom = tip.explicit_mods.clone();
        normalize_poe2_unique_mods(
            "Mageblood",
            "2x Quicksilver, Silver",
            &mut imp_custom,
            &mut exp_custom,
        );
        assert_eq!(exp_custom.len(), 3);
        assert!(exp_custom[0].contains("2x Legacy of Quicksilver"));
        assert!(exp_custom[0].contains("30% inc. Move Speed"));
        assert!(exp_custom[1].contains("Legacy of Silver"));
        assert!(exp_custom[2].contains("increased effect per duplicate"));

        // 2. Against the Darkness, Heart of the Well, Redblade Banner, Flesh Crucible, Yoke, Megalomaniac
        let mixed_html = concat!(
            "<div class=\"newItemPopup UniquePopup item-popup--poe2\">",
            "<div class=\"itemHeader doubleLine\">",
            "<div class=\"itemName\"><span class=\"lc\">Test Unique</span></div>",
            "<div class=\"itemName typeLine\"><span class=\"lc\">Diamond</span></div>",
            "</div>",
            "<div class=\"content\"><div class=\"Stats\">",
            "<div class=\"implicitMod\">local jewel effect base radius [1000]</div>",
            "<div class=\"explicitMod\">unique blink sand [1]</div>",
            "<div class=\"explicitMod\">number of stackable unique jewels [1]</div>",
            "<div class=\"explicitMod\">map abyss tower augment quantity +% final from overrun unique tablet [-75]</div>",
            "<div class=\"explicitMod\">[Custom Desecrated prefix]</div>",
            "<div class=\"explicitMod\">[Custom Desecrated prefix]</div>",
            "<div class=\"explicitMod\">[Custom Desecrated suffix]</div>",
            "<div class=\"explicitMod\">[Custom Desecrated suffix]</div>",
            "<div class=\"explicitMod\">Gain [RedbladeFerocity|Redblade Ferocity] for 8 seconds</div>",
            "<div class=\"explicitMod\">Has 2 Augment Sockets (Hidden)</div>",
            "<div class=\"explicitMod\">Random 1 Keystone Passive Skill [1,33]</div>",
            "<div class=\"explicitMod\">Possessed by Spirit Of The [Azmeri Spirit] for (10\u{2013}20) seconds on use</div>",
            "<div class=\"explicitMod\">Enemies take (15\u{2014}20)% increased Damage for each Elemental Ailment type among<br/>your Ailments on them</div>",
            "</div></div></div>"
        );
        let mut mixed = parse_poedb_popup_html_for_category(mixed_html, "UniqueJewel", false, "")
            .expect("mixed unique popup must parse");
        normalize_poe2_unique_mods(
            "Heart of the Well",
            "",
            &mut mixed.implicit_mods,
            &mut mixed.explicit_mods,
        );
        assert!(mixed.implicit_mods.is_empty());
        assert_eq!(
            mixed.explicit_mods,
            vec![
                "Rolls 2 Random Desecrated Prefixes",
                "Rolls 2 Random Desecrated Suffixes",
                "Gain Redblade Ferocity for 8 seconds",
                "Has 2 Augment Sockets",
                "Allocates 1 Random Keystone Passive Skill",
                "Possessed by Spirit of a Random Azmeri Spirit for (10-20) seconds on use",
                "Enemies take (15-20)% increased Damage for each Elemental Ailment type among your Ailments on them",
            ]
        );

        let mut mega_imp = Vec::new();
        let mut mega_exp = Vec::new();
        normalize_poe2_unique_mods("Megalomaniac", "", &mut mega_imp, &mut mega_exp);
        assert_eq!(mega_exp, vec!["Allocates 2 Random Notable Passive Skills"]);
    }

    #[test]
    #[ignore = "Live network audit against poe.ninja + poedb.tw across all 42 categories"]
    fn live_smoke_all_categories() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::builder()
            .user_agent("PoE-Wealth-LiveAudit/1.0")
            .build()
            .unwrap();
        let cases = [
            ("UniqueAccessory", "Foulborn Mageblood", "5 Flasks, Heavy Belt"),
            ("UniqueAccessory", "Foulborn Mageblood", "4 Flasks, Heavy Belt"),
            ("UniqueAccessory", "Mageblood", "5 Flasks, Heavy Belt"),
            ("UniqueAccessory", "Curio of Consumption", "Primordial Fragment"),
            ("UniqueArmour", "Tabula Rasa", "Simple Robe, 6L"),
            ("UniqueArmour", "Foulborn Aegis Aurora", "No Reflect, Champion Kite Shield"),
            ("UniqueWeapon", "Foulborn The Squire", "Elegant Round Shield"),
            ("UniqueJewel", "The Adorned", "Crimson Jewel"),
            ("UniqueJewel", "Cooperation", "Vaal Aspect"),
            ("UniqueMap", "Cortex", "T0"),
            ("UniqueRelic", "The Night Lamp", "Relic"),
            ("UniqueTincture", "Wildfire Phloem", "Tincture"),
            ("UniqueFlask", "Progenesis", ""),
            ("ShrineBelt", "Screams of the Desiccated", "Acceleration, Impenetrable"),
            ("DivinationCard", "The Apothecary", ""),
            ("Currency", "Mirror of Kalandra", ""),
            ("Fragment", "Voidborn Reliquary Key", ""),
            ("Essence", "Deafening Essence of Greed", ""),
            ("Fossil", "Faceted Fossil", ""),
            ("Resonator", "Powerful Chaotic Resonator", ""),
            ("Oil", "Golden Oil", ""),
            ("DeliriumOrb", "Cartographer's Delirium Orb", ""),
            ("Tattoo", "Tattoo of the Hinekora Warmonger", ""),
            ("Omen", "Omen of Connections", ""),
            ("Runegraft", "Runegraft of the Angler", ""),
            ("AllflameEmber", "Allflame Ember of the Divine", ""),
            ("EnshroudingCrystal", "Maraketh Enshrouding Crystal", ""),
            ("Artifact", "Exotic Coinage", ""),
            ("Ducat", "Merrick's Ducat", ""),
            ("Astrolabe", "Royal Astrolabe", ""),
            ("Thread", "Abyss Thread", ""),
            ("Wombgift", "Mysterious Wombgift", "84"),
            ("Viscera", "Coven Queen's Crown", "+# to maximum number of Spectres"),
            ("Beast", "Fenumal Plagued Arachnid", ""),
            ("Corpse", "Perfect Forest Tiger", ""),
            ("Invitation", "Screaming Invitation", ""),
            ("Flask", "Diamond Flask", "85+"),
            ("SkillGem", "Voltaxic Burst", "20/20"),
            ("SkillGem", "Vaal Ice Nova (Ice Nova of Deep Freeze)", "20/20c"),
            ("ImbuedGem", "Voltaxic Burst", "Increased Critical Damage"),
            ("ForbiddenJewel", "Master Surgeon", "Forbidden Flame, Master Surgeon"),
            ("ClusterJewel", "6% increased Mana Reservation Efficiency of Skills", "3 passives, 84"),
            ("ScryingOrb", "Defiled Cathedral", ""),
            ("IncursionTemple", "Apex of Ascension (Tier 3)", "Temple"),
            ("ValdoMap", "Filthy Frontier", "T0"),
            ("Map", "Drox Vaal Temple Map", "T0, Atlas"),
            ("BlightedMap", "Blighted Map (Tier 16)", "T0, Gen-24"),
            ("BlightRavagedMap", "Blight-ravaged Map (Tier 16)", "T0, Gen-24"),
        ];
        rt.block_on(async {
            let mut failures = Vec::new();
            for (cat, name, var) in cases {
                let res = fetch_goal_item_details_with_client(
                    &client, "Covens", name, var, cat, None, 240.0,
                )
                .await
                .unwrap();
                let has_body = !res.enchant_mods.is_empty()
                    || !res.implicit_mods.is_empty()
                    || !res.explicit_mods.is_empty()
                    || !res.mutated_mods.is_empty()
                    || !res.sec_descr.is_empty()
                    || !res.description.is_empty()
                    || !res.flavour_text.is_empty();
                println!(
                    "[{:4}] {:18} | {:40} | base={:?} props={} ench={} imp={} exp={} mut={} sec={} cor={} desc={} flav={} icon={}",
                    if has_body { "OK" } else { "MISS" },
                    cat,
                    &name[..name.len().min(40)],
                    res.base_type,
                    res.properties.len(),
                    res.enchant_mods.len(),
                    res.implicit_mods.len(),
                    res.explicit_mods.len(),
                    res.mutated_mods.len(),
                    !res.sec_descr.is_empty(),
                    res.corrupted,
                    !res.description.is_empty(),
                    !res.flavour_text.is_empty(),
                    !res.icon.is_empty(),
                );
                if name.contains("Mageblood") {
                    println!("       imp={:?}\n       exp={:?}\n       mut={:?}", res.implicit_mods, res.explicit_mods, res.mutated_mods);
                }
                if !has_body {
                    failures.push(format!("{cat}:{name}"));
                }
            }
            assert!(failures.is_empty(), "Items missing tooltip body: {failures:?}");
        });
    }
}
