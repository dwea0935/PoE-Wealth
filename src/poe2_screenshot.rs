use anyhow::{Context, Result};
use eframe::egui::ColorImage;
use image::RgbaImage;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::config::icons_cache_dir;
use crate::icons::{derive_native_hd_icon_url, icon_cache_key};
use crate::poe2_pricing::{Poe2PriceEntry, Poe2PriceTable};

pub const POE2_TAB_KINDS: &[&str] = &[
    "Currency",
    "Essence",
    "Delirium",
    "Socketables",
    "Expedition",
    "Breach",
    "Ritual",
    "Fragment",
    "Normal 12x12",
    "Quad 24x24",
    "Auto",
];

/// Single item detected inside a user-provided PoE 2 stash screenshot.
#[derive(Debug, Clone)]
pub struct ParsedScreenshotSlot {
    pub name: String,
    pub category: String,
    pub icon: String,
    pub quantity: u32,
    pub unit_exalted: f64,
    pub match_confidence: f32,
    pub qty_uncertain: bool,
    /// Normalized bounding box `[x0, y0, x1, y1]` inside the cropped stash canvas (`0.0..=1.0`).
    pub norm_rect: [f32; 4],
}

/// Complete offline screenshot parse result ready for interactive user verification before applying.
#[derive(Debug, Clone)]
pub struct ScreenshotParseResult {
    pub tab_id: String,
    pub tab_kind: String,
    pub source_label: String,
    pub preview_image: ColorImage,
    pub slots: Vec<ParsedScreenshotSlot>,
    pub detected_slot_count: usize,
    pub template_count: usize,
    pub elapsed_ms: u64,
}

const TMPL_SZ: usize = 20;
const TMPL_LEN: usize = TMPL_SZ * TMPL_SZ;

struct IconTemplate {
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary_cat: bool,
    /// Opponent-color `(lum, rg, yb)` feature vector per pixel (preserves both silhouette and exact hue).
    opp: [[f32; 3]; TMPL_LEN],
    grad: [f32; TMPL_LEN],
    valid_count: usize,
    opp_norm: f32,
    grad_mean: f32,
    grad_norm: f32,
}

fn primary_categories_for_tab_kind(tab_kind: &str) -> &'static [&'static str] {
    match tab_kind.trim() {
        "Currency" => &["Currency"],
        "Essence" => &["Essence"],
        "Delirium" => &["Delirium"],
        "Socketables" => &["Rune", "Soul Core", "Idol"],
        "Expedition" => &["Expedition"],
        "Breach" => &["Breach"],
        "Ritual" => &["Ritual"],
        "Fragment" => &["Fragment", "Abyss"],
        _ => &[],
    }
}

fn secondary_categories_for_tab_kind(tab_kind: &str) -> &'static [&'static str] {
    match tab_kind.trim() {
        // Currency tab has 14 generic bottom slots often holding Splinters, Runes, Soul Cores, Omens, Essences, Fragments
        "Currency" => &[
            "Breach",
            "Delirium",
            "Rune",
            "Soul Core",
            "Essence",
            "Ritual",
            "Fragment",
            "Abyss",
            "Expedition",
            "Uncut Gem",
            "Lineage Support",
            "Verisium",
        ],
        "Socketables" => &["Currency", "Ritual", "Verisium"],
        "Fragment" => &["Currency", "Ritual", "Breach", "Expedition", "Delirium"],
        _ => &[],
    }
}

/// Ensures cached icon files exist locally for candidate PoE 2 items before offline matching.
/// Only fetches icons not already cached on disk; completely skipped when offline or already warm.
pub async fn warm_poe2_icons_for_tab_kind(
    client: &reqwest::Client,
    prices: &Poe2PriceTable,
    tab_kind: &str,
) {
    let dir = icons_cache_dir();
    let _ = tokio::fs::create_dir_all(&dir).await;

    let primary = primary_categories_for_tab_kind(tab_kind);
    let secondary = secondary_categories_for_tab_kind(tab_kind);

    let mut urls: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut entries: Vec<&Poe2PriceEntry> = prices.by_name.values().collect();
    entries.sort_by(|a, b| {
        let ap = primary.iter().any(|c| c.eq_ignore_ascii_case(&a.category));
        let bp = primary.iter().any(|c| c.eq_ignore_ascii_case(&b.category));
        bp.cmp(&ap)
            .then_with(|| b.exalted_value.total_cmp(&a.exalted_value))
    });

    for e in entries {
        let keep = if primary.is_empty() {
            true
        } else {
            primary.iter().any(|c| c.eq_ignore_ascii_case(&e.category))
                || secondary
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&e.category))
        };
        if !keep {
            continue;
        }
        let url = prices.icon_for(&e.name).unwrap_or(&e.icon).trim();
        if url.is_empty() || (!url.starts_with("https://") && !url.starts_with("http://")) {
            continue;
        }
        let key = icon_cache_key(url);
        let hd_path = dir.join(format!("{key}_hd.img"));
        let std_path = dir.join(format!("{key}.img"));
        if hd_path.exists() || std_path.exists() {
            continue;
        }
        if seen.insert(url.to_string()) {
            urls.push(url.to_string());
        }
        if urls.len() >= 180 {
            break;
        }
    }

    if urls.is_empty() {
        return;
    }

    let sem = Arc::new(Semaphore::new(12));
    let mut handles = Vec::with_capacity(urls.len());
    for url in urls {
        let permit = match sem.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => break,
        };
        let c = client.clone();
        let d = dir.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let key = icon_cache_key(&url);
            let hd_path = d.join(format!("{key}_hd.img"));
            let std_path = d.join(format!("{key}.img"));
            let nohd_path = d.join(format!("{key}.nohd"));

            if !nohd_path.exists() {
                if let Some((hd_url, _)) = derive_native_hd_icon_url(&url) {
                    if let Ok(resp) = c
                        .get(&hd_url)
                        .timeout(std::time::Duration::from_secs(5))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                let tmp = hd_path.with_extension("tmp");
                                if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                                    let _ = tokio::fs::rename(&tmp, &hd_path).await;
                                    return;
                                }
                            }
                        } else if matches!(resp.status().as_u16(), 403 | 404 | 410) {
                            let _ = tokio::fs::write(&nohd_path, b"").await;
                        }
                    }
                }
            }

            if let Ok(resp) = c
                .get(&url)
                .timeout(std::time::Duration::from_secs(6))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        let tmp = std_path.with_extension("tmp");
                        if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                            let _ = tokio::fs::rename(&tmp, &std_path).await;
                        }
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
}

/// Crops the square PoE 2 stash canvas out of a full-screen / ultrawide screenshot, or keeps a
/// tightly cropped stash region intact.
pub fn crop_poe2_stash_canvas(img: &RgbaImage) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let aspect = w as f32 / h as f32;
    if aspect >= 1.35 {
        // Verified across 16:9, 16:10, and 21:9 PoE 2 viewports: the stash canvas is a
        // 1:1 square anchored at left = 0.014*H, top = 0.114*H, side = 0.5865*H.
        let x0 = ((0.014 * h as f32).round() as u32).min(w.saturating_sub(1));
        let y0 = ((0.114 * h as f32).round() as u32).min(h.saturating_sub(1));
        let side = ((0.5865 * h as f32).round() as u32)
            .min(w.saturating_sub(x0))
            .min(h.saturating_sub(y0))
            .max(1);
        image::imageops::crop_imm(img, x0, y0, side, side).to_image()
    } else {
        img.clone()
    }
}

#[inline]
fn is_in_digit_mask(x: usize, y: usize) -> bool {
    // Top-left stack-count badge zone (`x < 56%`, `y < 36%`) excluded from icon template NCC
    x < 11 && y < 7
}

#[inline]
fn rgb_to_opponent(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lum = (0.299 * r + 0.587 * g + 0.114 * b - 0.055).max(0.0);
    let rg = (r - g) * 1.6;
    let yb = (0.5 * (r + g) - b) * 1.4;
    [lum, rg, yb]
}

fn build_template_from_rgba(
    rgba: &RgbaImage,
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary_cat: bool,
) -> Option<IconTemplate> {
    let resized = image::imageops::resize(
        rgba,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    let mut valid_count = 0usize;
    let mut opaque_count = 0usize;

    for y in 0..TMPL_SZ {
        for x in 0..TMPL_SZ {
            let p = resized.get_pixel(x as u32, y as u32);
            let idx = y * TMPL_SZ + x;
            let a = p[3] as f32 / 255.0;
            // Composite onto dark PoE slot background `(12, 14, 18)` so transparent margins match slots
            let r = (p[0] as f32 * a + 12.0 * (1.0 - a)) / 255.0;
            let g = (p[1] as f32 * a + 14.0 * (1.0 - a)) / 255.0;
            let b = (p[2] as f32 * a + 18.0 * (1.0 - a)) / 255.0;
            opp[idx] = rgb_to_opponent(r, g, b);
            lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
            if !is_in_digit_mask(x, y) {
                valid_count += 1;
                if p[3] >= 36 {
                    opaque_count += 1;
                }
            }
        }
    }
    if opaque_count < 16 || valid_count < 32 {
        return None;
    }

    let mut grad = [0.0_f32; TMPL_LEN];
    let mut grad_sum = 0.0_f32;
    for y in 1..(TMPL_SZ - 1) {
        for x in 1..(TMPL_SZ - 1) {
            let idx = y * TMPL_SZ + x;
            let gx = lum[idx + 1] - lum[idx - 1];
            let gy = lum[idx + TMPL_SZ] - lum[idx - TMPL_SZ];
            let mag = (gx * gx + gy * gy).sqrt();
            grad[idx] = mag;
            if !is_in_digit_mask(x, y) {
                grad_sum += mag;
            }
        }
    }

    let grad_mean = grad_sum / valid_count as f32;
    let mut opp_sq = 0.0_f32;
    let mut grad_sq = 0.0_f32;
    for y in 0..TMPL_SZ {
        for x in 0..TMPL_SZ {
            if is_in_digit_mask(x, y) {
                continue;
            }
            let i = y * TMPL_SZ + x;
            opp_sq += opp[i][0] * opp[i][0] + opp[i][1] * opp[i][1] + opp[i][2] * opp[i][2];
            let gd = grad[i] - grad_mean;
            grad_sq += gd * gd;
        }
    }

    Some(IconTemplate {
        name,
        category,
        icon,
        unit_exalted,
        is_primary_cat,
        opp,
        grad,
        valid_count,
        opp_norm: opp_sq.sqrt().max(1e-5),
        grad_mean,
        grad_norm: grad_sq.sqrt().max(1e-5),
    })
}

fn load_template_bank(
    prices: &Poe2PriceTable,
    tab_kind: &str,
    cache_dir: &Path,
) -> Vec<IconTemplate> {
    let primary = primary_categories_for_tab_kind(tab_kind);
    let secondary = secondary_categories_for_tab_kind(tab_kind);

    let mut bank = Vec::new();
    for entry in prices.by_name.values() {
        let is_primary = !primary.is_empty()
            && primary
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&entry.category));
        let is_secondary = secondary
            .iter()
            .any(|c| c.eq_ignore_ascii_case(&entry.category));
        if !primary.is_empty() && !is_primary && !is_secondary {
            continue;
        }
        let icon_url = prices.icon_for(&entry.name).unwrap_or(&entry.icon).trim();
        if icon_url.is_empty() {
            continue;
        }
        let key = icon_cache_key(icon_url);
        let hd_path = cache_dir.join(format!("{key}_hd.img"));
        let std_path = cache_dir.join(format!("{key}.img"));
        let bytes = std::fs::read(&hd_path)
            .or_else(|_| std::fs::read(&std_path))
            .ok();
        let Some(raw) = bytes else {
            continue;
        };
        let Ok(dyn_img) = image::load_from_memory(&raw) else {
            continue;
        };
        let rgba = dyn_img.to_rgba8();
        if let Some(t) = build_template_from_rgba(
            &rgba,
            entry.name.clone(),
            entry.category.clone(),
            icon_url.to_string(),
            entry.exalted_value,
            is_primary,
        ) {
            bank.push(t);
        }
    }
    bank
}

fn patch_opp_and_grad(patch: &RgbaImage) -> ([[f32; 3]; TMPL_LEN], [f32; TMPL_LEN]) {
    let resized = image::imageops::resize(
        patch,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::Triangle,
    );
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    for y in 0..TMPL_SZ {
        for x in 0..TMPL_SZ {
            let p = resized.get_pixel(x as u32, y as u32);
            let idx = y * TMPL_SZ + x;
            let r = p[0] as f32 / 255.0;
            let g = p[1] as f32 / 255.0;
            let b = p[2] as f32 / 255.0;
            opp[idx] = rgb_to_opponent(r, g, b);
            lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
        }
    }
    let mut grad = [0.0_f32; TMPL_LEN];
    for y in 1..(TMPL_SZ - 1) {
        for x in 1..(TMPL_SZ - 1) {
            let idx = y * TMPL_SZ + x;
            let gx = lum[idx + 1] - lum[idx - 1];
            let gy = lum[idx + TMPL_SZ] - lum[idx - TMPL_SZ];
            grad[idx] = (gx * gx + gy * gy).sqrt();
        }
    }
    (opp, grad)
}

fn score_template_against_patch(
    tmpl: &IconTemplate,
    patch_opp: &[[f32; 3]; TMPL_LEN],
    patch_grad: &[f32; TMPL_LEN],
) -> f32 {
    let mut best = -1.0_f32;
    let vc = tmpl.valid_count as f32;

    // 3x3 alignment jitter (+-1px at 20x20) absorbs slight specialty-slot centering variance
    for dy in -1i32..=1 {
        for dx in -1i32..=1 {
            let mut pg_sum = 0.0_f32;
            for y in 0..TMPL_SZ {
                let sy = (y as i32 + dy).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                for x in 0..TMPL_SZ {
                    if is_in_digit_mask(x, y) {
                        continue;
                    }
                    let sx = (x as i32 + dx).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                    pg_sum += patch_grad[sy * TMPL_SZ + sx];
                }
            }
            let pg_mean = pg_sum / vc;

            let mut opp_dot = 0.0_f32;
            let mut p_opp_sq = 0.0_f32;
            let mut g_dot = 0.0_f32;
            let mut pg_sq = 0.0_f32;
            for y in 0..TMPL_SZ {
                let sy = (y as i32 + dy).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                for x in 0..TMPL_SZ {
                    if is_in_digit_mask(x, y) {
                        continue;
                    }
                    let ti = y * TMPL_SZ + x;
                    let sx = (x as i32 + dx).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                    let si = sy * TMPL_SZ + sx;
                    let to = tmpl.opp[ti];
                    let po = patch_opp[si];
                    opp_dot += to[0] * po[0] + to[1] * po[1] + to[2] * po[2];
                    p_opp_sq += po[0] * po[0] + po[1] * po[1] + po[2] * po[2];
                    let gd_t = tmpl.grad[ti] - tmpl.grad_mean;
                    let gd_p = patch_grad[si] - pg_mean;
                    g_dot += gd_t * gd_p;
                    pg_sq += gd_p * gd_p;
                }
            }
            let opp_cos = opp_dot / (tmpl.opp_norm * p_opp_sq.sqrt().max(1e-5));
            let grad_ncc = g_dot / (tmpl.grad_norm * pg_sq.sqrt().max(1e-5));
            let combined = 0.72 * opp_cos + 0.28 * grad_ncc;
            if combined > best {
                best = combined;
            }
        }
    }
    best
}

/// Detects occupied item bounding boxes `(x0, y0, x1, y1)` inside the cropped stash canvas.
fn detect_occupied_slot_boxes(canvas: &RgbaImage, tab_kind: &str) -> Vec<(u32, u32, u32, u32)> {
    let w = canvas.width();
    let h = canvas.height();
    if w < 32 || h < 32 {
        return Vec::new();
    }

    // 1. Uniform grid tabs (`Normal 12x12` or `Quad 24x24`)
    if matches!(tab_kind, "Normal 12x12" | "Quad 24x24") {
        let n: u32 = if tab_kind == "Quad 24x24" { 24 } else { 12 };
        let cell_w = w as f32 / n as f32;
        let cell_h = h as f32 / n as f32;
        let mut boxes = Vec::new();
        for row in 0..n {
            for col in 0..n {
                let x0 = (col as f32 * cell_w).round() as u32;
                let y0 = (row as f32 * cell_h).round() as u32;
                let x1 = (((col + 1) as f32 * cell_w).round() as u32).min(w);
                let y1 = (((row + 1) as f32 * cell_h).round() as u32).min(h);
                if x1 <= x0 + 4 || y1 <= y0 + 4 {
                    continue;
                }
                let pad_x = ((x1 - x0) / 8).max(1);
                let pad_y = ((y1 - y0) / 8).max(1);
                let mut active = 0u32;
                let mut total = 0u32;
                for y in (y0 + pad_y)..(y1 - pad_y) {
                    for x in (x0 + pad_x)..(x1 - pad_x) {
                        let p = canvas.get_pixel(x, y);
                        let vmax = p[0].max(p[1]).max(p[2]);
                        let vmin = p[0].min(p[1]).min(p[2]);
                        let sat = if vmax > 0 {
                            (vmax - vmin) as f32 / vmax as f32
                        } else {
                            0.0
                        };
                        if (vmax > 88 && sat > 0.20) || vmax > 165 {
                            active += 1;
                        }
                        total += 1;
                    }
                }
                if total > 0 && (active as f32 / total as f32) >= 0.08 {
                    boxes.push((x0, y0, x1, y1));
                }
            }
        }
        return boxes;
    }

    // 2. Specialty / Auto tabs: morphological connected-component detection of vivid occupied slots
    let s = w.min(h) as f32;
    let top_cut_frac = match tab_kind {
        "Socketables" | "Breach" | "Fragment" => 0.105_f32,
        _ => 0.032_f32,
    };
    let bot_cut_frac = match tab_kind {
        "Essence" | "Socketables" => 0.885_f32,
        _ => 0.980_f32,
    };
    let min_x_cut = (w as f32 * 0.022).round() as u32;
    let max_x_cut = (w as f32 * 0.978).round() as u32;
    let min_y_cut = (h as f32 * top_cut_frac).round() as u32;
    let max_y_cut = (h as f32 * bot_cut_frac).round() as u32;

    let wu = w as usize;
    let hu = h as usize;
    let mut raw_mask = vec![false; wu * hu];
    for y in min_y_cut..max_y_cut.min(h) {
        for x in min_x_cut..max_x_cut.min(w) {
            let p = canvas.get_pixel(x, y);
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            let sat = if vmax > 0 {
                (vmax - vmin) as f32 / vmax as f32
            } else {
                0.0
            };
            if (vmax > 102 && sat > 0.22) || vmax > 175 {
                raw_mask[y as usize * wu + x as usize] = true;
            }
        }
    }

    // Separable dilation so stack-count digits and item artwork merge into a single slot blob
    let rad = (s * 0.0085).round().clamp(2.0, 6.0) as isize;
    let mut tmp_mask = vec![false; wu * hu];
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if !raw_mask[row + x] {
                continue;
            }
            let x_lo = (x as isize - rad).max(0) as usize;
            let x_hi = (x as isize + rad).min((wu - 1) as isize) as usize;
            for nx in x_lo..=x_hi {
                tmp_mask[row + nx] = true;
            }
        }
    }
    let mut dil_mask = vec![false; wu * hu];
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if !tmp_mask[row + x] {
                continue;
            }
            let y_lo = (y as isize - rad).max(0) as usize;
            let y_hi = (y as isize + rad).min((hu - 1) as isize) as usize;
            for ny in y_lo..=y_hi {
                dil_mask[ny * wu + x] = true;
            }
        }
    }

    let mut visited = vec![false; wu * hu];
    let mut raw_blobs: Vec<(u32, u32, u32, u32, usize)> = Vec::new();
    let min_side = (s * 0.022).round().max(5.0) as u32;
    let max_side = (s * 0.165).round().max(24.0) as u32;
    let min_area = ((s * 0.018).powi(2)).round().max(20.0) as usize;

    let mut stack = Vec::with_capacity(256);
    for y in 0..hu {
        for x in 0..wu {
            let start = y * wu + x;
            if !dil_mask[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            stack.push((x, y));
            let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
            let mut area = 0usize;
            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                if cx < x0 {
                    x0 = cx;
                }
                if cx > x1 {
                    x1 = cx;
                }
                if cy < y0 {
                    y0 = cy;
                }
                if cy > y1 {
                    y1 = cy;
                }
                if cx > 0 {
                    let ni = cy * wu + (cx - 1);
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx - 1, cy));
                    }
                }
                if cx + 1 < wu {
                    let ni = cy * wu + (cx + 1);
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx + 1, cy));
                    }
                }
                if cy > 0 {
                    let ni = (cy - 1) * wu + cx;
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy - 1));
                    }
                }
                if cy + 1 < hu {
                    let ni = (cy + 1) * wu + cx;
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy + 1));
                    }
                }
            }
            let bw = (x1 - x0 + 1) as u32;
            let bh = (y1 - y0 + 1) as u32;
            if area >= min_area && bw >= min_side && bh >= min_side && bw <= max_side && bh <= max_side
            {
                raw_blobs.push((x0 as u32, y0 as u32, (x1 + 1) as u32, (y1 + 1) as u32, area));
            }
        }
    }

    // Snap each blob onto a standard PoE 2 specialty slot box (~1/11.5 of canvas) and deduplicate
    let std_slot = (s / 11.5).round().max(16.0);
    let mut snapped: Vec<(u32, u32, u32, u32)> = Vec::new();
    raw_blobs.sort_by_key(|a| std::cmp::Reverse(a.4));
    for (bx0, by0, bx1, by1, _) in raw_blobs {
        let cx = (bx0 + bx1) as f32 * 0.5;
        let cy = (by0 + by1) as f32 * 0.5;
        let half_w = ((bx1 - bx0) as f32 * 0.55).max(std_slot * 0.5);
        let half_h = ((by1 - by0) as f32 * 0.55).max(std_slot * 0.5);
        let sx0 = (cx - half_w).round().max(0.0) as u32;
        let sy0 = (cy - half_h).round().max(0.0) as u32;
        let sx1 = (cx + half_w).round().min(w as f32) as u32;
        let sy1 = (cy + half_h).round().min(h as f32) as u32;

        // Skip duplicates whose center falls inside an already accepted slot
        let duplicate = snapped.iter().any(|&(ox0, oy0, ox1, oy1)| {
            let ocx = (ox0 + ox1) as f32 * 0.5;
            let ocy = (oy0 + oy1) as f32 * 0.5;
            (cx - ocx).hypot(cy - ocy) < std_slot * 0.58
        });
        if !duplicate && sx1 > sx0 + 6 && sy1 > sy0 + 6 {
            snapped.push((sx0, sy0, sx1, sy1));
        }
    }

    // Sort cleanly top-to-bottom, left-to-right (row-major)
    let row_bin = (std_slot * 0.65).max(8.0);
    snapped.sort_by(|a, b| {
        let ra = ((a.1 + a.3) as f32 * 0.5 / row_bin).round() as i32;
        let rb = ((b.1 + b.3) as f32 * 0.5 / row_bin).round() as i32;
        ra.cmp(&rb).then_with(|| a.0.cmp(&b.0))
    });
    snapped
}

/// Normalized interior width/height of every square slot on the PoE 2 Currency Stash Tab.
const POE2_CURRENCY_SLOT_SIZE: f32 = 0.0855;

/// Exact normalized `(x0, y0)` coordinates for all 37 dedicated slots on the PoE 2 Currency Tab,
/// cleanly separating Normal / Greater (`II`) / Perfect (`III`) orb tiers and low-saturation metallic items.
const POE2_CURRENCY_DEDICATED_SLOTS: &[(&str, f32, f32)] = &[
    ("Orb of Transmutation", 0.029, 0.049),
    ("Greater Orb of Transmutation", 0.127, 0.049),
    ("Perfect Orb of Transmutation", 0.225, 0.049),
    ("Orb of Augmentation", 0.029, 0.156),
    ("Greater Orb of Augmentation", 0.127, 0.156),
    ("Perfect Orb of Augmentation", 0.225, 0.156),
    ("Regal Orb", 0.029, 0.263),
    ("Greater Regal Orb", 0.127, 0.263),
    ("Perfect Regal Orb", 0.225, 0.263),
    ("Exalted Orb", 0.029, 0.370),
    ("Greater Exalted Orb", 0.127, 0.370),
    ("Perfect Exalted Orb", 0.225, 0.370),
    ("Chaos Orb", 0.029, 0.477),
    ("Greater Chaos Orb", 0.127, 0.477),
    ("Perfect Chaos Orb", 0.225, 0.477),
    ("Orb of Alchemy", 0.353, 0.049),
    ("Vaal Orb", 0.460, 0.049),
    ("Orb of Annulment", 0.568, 0.049),
    ("Orb of Chance", 0.353, 0.156),
    ("Fracturing Orb", 0.460, 0.156),
    ("Divine Orb", 0.568, 0.156),
    ("Mirror of Kalandra", 0.406, 0.263),
    ("Hinekora's Lock", 0.514, 0.263),
    ("Lesser Jeweller's Orb", 0.699, 0.049),
    ("Greater Jeweller's Orb", 0.797, 0.049),
    ("Perfect Jeweller's Orb", 0.894, 0.049),
    ("Artificer's Orb", 0.894, 0.156),
    ("Blacksmith's Whetstone", 0.677, 0.294),
    ("Armourer's Scrap", 0.785, 0.294),
    ("Arcanist's Etcher", 0.894, 0.294),
    ("Glassblower's Bauble", 0.785, 0.402),
    ("Gemcutter's Prism", 0.894, 0.402),
    ("Scroll of Wisdom", 0.894, 0.540),
    ("Transmutation Shard", 0.300, 0.679),
    ("Regal Shard", 0.408, 0.679),
    ("Chance Shard", 0.515, 0.679),
    ("Artificer's Shard", 0.623, 0.679),
];

/// Exact normalized `(x0, y0)` coordinates for the 14 bottom 2x7 generic free-form Currency Tab slots.
const POE2_CURRENCY_GENERIC_SLOTS: &[(f32, f32)] = &[
    (0.169, 0.796),
    (0.266, 0.796),
    (0.363, 0.796),
    (0.460, 0.796),
    (0.557, 0.796),
    (0.654, 0.796),
    (0.751, 0.796),
    (0.169, 0.893),
    (0.266, 0.893),
    (0.363, 0.893),
    (0.460, 0.893),
    (0.557, 0.893),
    (0.654, 0.893),
    (0.751, 0.893),
];

/// Snaps the 51-slot PoE 2 Currency Tab grid to sub-pixel alignment across full-screen and
/// region-snipped captures using a 2D integral image over dark/navy slot interiors.
fn align_poe2_currency_grid(canvas: &RgbaImage) -> (f32, f32) {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    if w < 64 || h < 64 {
        return (0.0, 0.0);
    }

    let stride = w + 1;
    let mut ii = vec![0.0_f32; (h + 1) * stride];
    for y in 0..h {
        let mut row_acc = 0.0_f32;
        for x in 0..w {
            let p = canvas.get_pixel(x as u32, y as u32);
            let lum = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            let dark = if lum < 32.0 { 1.0_f32 } else { 0.0_f32 };
            let navy = if p[0] < 50
                && p[1] < 60
                && p[2] < 105
                && p[2] as i32 - p[0] as i32 >= 6
            {
                2.0_f32
            } else {
                0.0_f32
            };
            row_acc += dark + navy;
            ii[(y + 1) * stride + (x + 1)] = ii[y * stride + (x + 1)] + row_acc;
        }
    }

    let box_sum = |x0: isize, y0: isize, x1: isize, y1: isize| -> f32 {
        let xa = x0.clamp(0, w as isize) as usize;
        let xb = x1.clamp(0, w as isize) as usize;
        let ya = y0.clamp(0, h as isize) as usize;
        let yb = y1.clamp(0, h as isize) as usize;
        if xb <= xa || yb <= ya {
            return 0.0;
        }
        ii[yb * stride + xb] - ii[ya * stride + xb] - ii[yb * stride + xa] + ii[ya * stride + xa]
    };

    let pad = ((0.007 * w as f32).round() as isize).max(2);
    let score_offset = |dx: f32, dy: f32| -> f32 {
        let mut sc = 0.0_f32;
        let eval_one = |sx: f32, sy: f32| -> f32 {
            let x0 = ((sx + dx) * w as f32).round() as isize;
            let y0 = ((sy + dy) * h as f32).round() as isize;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * w as f32).round() as isize;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * h as f32).round() as isize;
            let inner = box_sum(x0 + pad, y0 + pad, x1 - pad, y1 - pad);
            let outer = box_sum(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
            let full = box_sum(x0, y0, x1, y1);
            let ring = outer - full;
            inner - 1.4 * ring
        };
        for &(_, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
            sc += eval_one(sx, sy);
        }
        for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
            sc += eval_one(sx, sy);
        }
        sc
    };

    let mut best_sc = f32::NEG_INFINITY;
    let mut best_dx = 0.0_f32;
    let mut best_dy = 0.0_f32;
    for dy_i in -10i32..=10 {
        let dy = dy_i as f32 * 0.003;
        for dx_i in -10i32..=10 {
            let dx = dx_i as f32 * 0.003;
            let sc = score_offset(dx, dy);
            if sc > best_sc {
                best_sc = sc;
                best_dx = dx;
                best_dy = dy;
            }
        }
    }

    let (cdx, cdy) = (best_dx, best_dy);
    for dy_i in -4i32..=4 {
        let dy = cdy + dy_i as f32 * 0.0008;
        for dx_i in -4i32..=4 {
            let dx = cdx + dx_i as f32 * 0.0008;
            let sc = score_offset(dx, dy);
            if sc > best_sc {
                best_sc = sc;
                best_dx = dx;
                best_dy = dy;
            }
        }
    }
    (best_dx, best_dy)
}

/// Classifies whether a cropped PoE 2 Currency Tab slot is occupied vs showing an empty ghost silhouette.
fn is_currency_slot_occupied(patch: &RgbaImage) -> bool {
    let pw = patch.width();
    let ph = patch.height();
    let total = (pw * ph) as usize;
    if total == 0 {
        return false;
    }

    let mut navy_cnt = 0usize;
    let mut bright_cnt = 0usize;
    let mut tl_white = 0usize;
    let tl_w = ((pw as f32 * 0.75).round() as u32).max(4).min(pw);
    let tl_h = ((ph as f32 * 0.40).round() as u32).max(4).min(ph);

    for y in 0..ph {
        for x in 0..pw {
            let p = patch.get_pixel(x, y);
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            if p[0] < 48 && p[1] < 58 && p[2] > 20 && (p[2] as i32 - p[0] as i32) >= 7 {
                navy_cnt += 1;
            }
            if vmax > 105 {
                bright_cnt += 1;
            }
            if x < tl_w && y < tl_h && vmax >= 175 {
                let sat = (vmax - vmin) as f32 / vmax as f32;
                if sat <= 0.35 {
                    tl_white += 1;
                }
            }
        }
    }

    let navy_frac = navy_cnt as f32 / total as f32;
    let bright_frac = bright_cnt as f32 / total as f32;
    (navy_frac >= 0.08 && (bright_frac >= 0.04 || tl_white >= 2))
        || (tl_white >= 4 && bright_frac >= 0.05)
        || bright_frac >= 0.14
}

/// Calibrated 8x12 PoE 2 Fontin stack-count digit templates `(aspect_ratio, [u8; 96])` for `0..=9`.
const FONTIN_8X12_TEMPLATES: [(f32, [u8; 96]); 10] = [
    (0.719_f32, [0, 33, 56, 99, 114, 88, 52, 0, 16, 126, 163, 147, 151, 186, 175, 38, 86, 186, 120, 64, 64, 131, 228, 165, 190, 161, 48, 0, 0, 59, 200, 247, 255, 96, 19, 1, 1, 32, 132, 255, 255, 57, 4, 0, 0, 4, 59, 255, 255, 66, 7, 0, 0, 0, 49, 255, 255, 101, 21, 0, 0, 0, 49, 255, 255, 163, 44, 3, 3, 13, 81, 253, 226, 216, 67, 3, 3, 48, 156, 174, 139, 227, 127, 65, 65, 117, 189, 65, 0, 184, 246, 232, 232, 215, 106, 0]),
    (0.343_f32, [212, 219, 237, 250, 248, 233, 217, 213, 77, 88, 147, 209, 243, 240, 232, 230, 1, 14, 95, 183, 237, 241, 239, 238, 0, 13, 93, 180, 232, 237, 236, 236, 0, 14, 94, 182, 236, 241, 237, 236, 0, 13, 92, 177, 231, 237, 236, 235, 0, 13, 91, 175, 229, 236, 236, 236, 0, 13, 92, 177, 230, 237, 238, 238, 0, 13, 91, 176, 228, 234, 234, 234, 3, 15, 90, 172, 224, 231, 231, 231, 7, 17, 85, 162, 211, 218, 218, 218, 16, 25, 88, 160, 208, 216, 218, 218]),
    (0.500_f32, [0, 19, 49, 95, 82, 7, 0, 0, 191, 166, 135, 147, 165, 189, 163, 142, 234, 161, 68, 68, 116, 211, 224, 227, 128, 72, 0, 0, 54, 161, 219, 255, 0, 0, 0, 0, 50, 149, 209, 248, 0, 0, 0, 0, 70, 209, 213, 206, 0, 0, 0, 0, 79, 236, 121, 19, 0, 0, 12, 128, 166, 125, 53, 0, 0, 48, 115, 168, 143, 42, 14, 0, 79, 106, 138, 106, 62, 6, 0, 0, 206, 168, 115, 81, 64, 64, 64, 64, 255, 255, 255, 255, 255, 255, 255, 255]),
    (0.491_f32, [57, 66, 86, 96, 86, 64, 35, 18, 169, 165, 137, 129, 156, 214, 162, 102, 122, 102, 49, 31, 83, 213, 226, 213, 29, 25, 10, 13, 72, 211, 212, 186, 3, 1, 7, 81, 150, 213, 142, 63, 2, 2, 14, 124, 214, 234, 145, 58, 3, 2, 7, 58, 145, 231, 209, 172, 7, 4, 2, 3, 51, 171, 226, 250, 25, 15, 8, 7, 39, 136, 209, 255, 36, 23, 9, 4, 47, 161, 208, 233, 15, 24, 30, 32, 83, 204, 184, 147, 98, 127, 165, 203, 198, 153, 82, 18]),
    (0.649_f32, [0, 5, 2, 0, 69, 76, 0, 0, 5, 2, 0, 134, 230, 141, 0, 0, 1, 0, 79, 184, 247, 150, 3, 12, 0, 0, 147, 179, 213, 150, 9, 4, 0, 123, 104, 118, 198, 150, 5, 3, 8, 200, 65, 86, 198, 150, 1, 4, 111, 131, 36, 88, 200, 150, 0, 2, 236, 120, 92, 148, 221, 184, 76, 53, 218, 209, 209, 234, 250, 226, 166, 101, 102, 103, 108, 175, 232, 182, 58, 0, 0, 4, 2, 90, 201, 150, 0, 0, 1, 35, 13, 89, 202, 150, 0, 0]),
    (0.641_f32, [187, 202, 210, 201, 211, 213, 191, 175, 215, 163, 87, 80, 79, 82, 77, 66, 223, 135, 18, 9, 15, 17, 16, 5, 225, 170, 89, 89, 73, 46, 25, 0, 181, 185, 168, 182, 162, 120, 74, 32, 17, 22, 23, 81, 145, 225, 189, 143, 0, 5, 12, 16, 87, 208, 225, 218, 9, 14, 14, 3, 61, 154, 206, 233, 22, 15, 6, 4, 61, 160, 207, 237, 20, 7, 9, 4, 74, 198, 198, 193, 26, 38, 45, 57, 116, 197, 140, 95, 57, 90, 158, 211, 210, 124, 49, 0]),
    (0.798_f32, [0, 24, 70, 133, 155, 117, 70, 50, 10, 78, 167, 140, 59, 29, 62, 98, 30, 154, 158, 61, 33, 12, 29, 24, 92, 192, 112, 32, 61, 41, 33, 8, 166, 215, 108, 61, 116, 106, 69, 12, 194, 222, 130, 48, 104, 152, 154, 46, 200, 215, 127, 24, 49, 120, 209, 139, 203, 198, 112, 21, 9, 69, 214, 196, 186, 179, 112, 26, 0, 51, 203, 178, 119, 163, 121, 49, 6, 58, 194, 115, 35, 149, 146, 89, 48, 101, 142, 16, 41, 130, 176, 143, 139, 127, 50, 10]),
    (0.565_f32, [253, 254, 255, 253, 225, 219, 219, 239, 59, 64, 74, 87, 81, 118, 190, 236, 0, 3, 20, 23, 57, 161, 159, 130, 0, 1, 22, 14, 70, 211, 131, 36, 0, 4, 27, 46, 98, 192, 96, 2, 0, 13, 34, 124, 157, 116, 44, 0, 0, 19, 38, 149, 163, 23, 4, 0, 5, 72, 128, 150, 121, 13, 6, 5, 12, 109, 187, 101, 43, 5, 12, 19, 57, 138, 198, 68, 3, 4, 17, 28, 142, 154, 149, 50, 6, 17, 18, 19, 210, 130, 52, 17, 7, 22, 17, 13]),
    (0.643_f32, [3, 66, 125, 161, 158, 115, 50, 0, 56, 199, 105, 33, 83, 174, 162, 0, 184, 235, 82, 3, 26, 114, 188, 0, 167, 236, 108, 34, 49, 102, 127, 0, 53, 189, 196, 156, 140, 115, 37, 0, 0, 94, 193, 224, 207, 138, 22, 0, 18, 113, 114, 155, 206, 199, 124, 7, 111, 152, 51, 52, 140, 218, 216, 47, 231, 94, 20, 0, 51, 159, 224, 92, 232, 92, 35, 22, 30, 101, 206, 92, 197, 151, 67, 33, 60, 129, 164, 0, 0, 186, 224, 220, 224, 171, 32, 0]),
    (0.624_f32, [0, 0, 4, 76, 73, 0, 0, 0, 0, 187, 165, 150, 192, 195, 91, 0, 139, 187, 76, 23, 81, 180, 192, 0, 232, 153, 42, 0, 12, 99, 223, 85, 255, 161, 44, 0, 0, 80, 236, 154, 255, 208, 62, 0, 0, 80, 250, 228, 143, 222, 169, 103, 84, 143, 242, 187, 35, 82, 127, 102, 57, 108, 231, 125, 6, 26, 50, 42, 43, 122, 216, 47, 0, 0, 15, 14, 78, 187, 192, 17, 125, 101, 80, 116, 178, 177, 79, 0, 29, 58, 92, 99, 99, 89, 44, 0]),
];

fn match_fontin_glyph_crop(
    band: &[f32],
    bw: usize,
    bh: usize,
    xa: usize,
    xb: usize,
) -> Option<(u32, f32)> {
    if xb <= xa + 1 || xb > bw {
        return None;
    }
    let gw = xb - xa;
    let mut y0 = bh;
    let mut y1 = 0usize;
    for y in 0..bh {
        let mut rmax = 0.0_f32;
        for x in xa..xb {
            rmax = rmax.max(band[y * bw + x]);
        }
        if rmax > 0.15 {
            if y < y0 {
                y0 = y;
            }
            if y + 1 > y1 {
                y1 = y + 1;
            }
        }
    }
    if y1 <= y0 + 3 {
        return None;
    }
    let gh = y1 - y0;
    let asp = gw as f32 / gh as f32;

    // Bilinear resample glyph slice onto canonical 8x12 grid
    let mut g = [0.0_f32; 96];
    for ty in 0..12usize {
        let fy = ((ty as f32 + 0.5) * gh as f32 / 12.0 - 0.5).clamp(0.0, (gh - 1) as f32);
        let iy0 = fy.floor() as usize;
        let iy1 = (iy0 + 1).min(gh - 1);
        let wy = fy - iy0 as f32;
        for tx in 0..8usize {
            let fx = ((tx as f32 + 0.5) * gw as f32 / 8.0 - 0.5).clamp(0.0, (gw - 1) as f32);
            let ix0 = fx.floor() as usize;
            let ix1 = (ix0 + 1).min(gw - 1);
            let wx = fx - ix0 as f32;
            let v00 = band[(y0 + iy0) * bw + (xa + ix0)];
            let v10 = band[(y0 + iy0) * bw + (xa + ix1)];
            let v01 = band[(y0 + iy1) * bw + (xa + ix0)];
            let v11 = band[(y0 + iy1) * bw + (xa + ix1)];
            let top = v00 * (1.0 - wx) + v10 * wx;
            let bot = v01 * (1.0 - wx) + v11 * wx;
            g[ty * 8 + tx] = top * (1.0 - wy) + bot * wy;
        }
    }

    let mut best_sc = f32::NEG_INFINITY;
    let mut best_d = 0u32;
    for dy in -1i32..=1 {
        let mut gs = [0.0_f32; 96];
        let mut g_sum = 0.0_f32;
        for ty in 0..12usize {
            let sy = ty as i32 - dy;
            if (0..12).contains(&sy) {
                for tx in 0..8usize {
                    let v = g[sy as usize * 8 + tx];
                    gs[ty * 8 + tx] = v;
                    g_sum += v;
                }
            }
        }
        let g_mean = g_sum / 96.0;
        let mut g_sq = 0.0_f32;
        for v in &gs {
            let d = *v - g_mean;
            g_sq += d * d;
        }
        let g_norm = g_sq.sqrt().max(1e-5);

        for (digit_idx, &(t_asp, ref tmpl)) in FONTIN_8X12_TEMPLATES.iter().enumerate() {
            let mut t_sum = 0.0_f32;
            for &b in tmpl {
                t_sum += b as f32 / 255.0;
            }
            let t_mean = t_sum / 96.0;
            let mut dot = 0.0_f32;
            let mut t_sq = 0.0_f32;
            for i in 0..96 {
                let tv = tmpl[i] as f32 / 255.0 - t_mean;
                let gv = gs[i] - g_mean;
                dot += gv * tv;
                t_sq += tv * tv;
            }
            let ncc = dot / (g_norm * t_sq.sqrt().max(1e-5));
            let sc = ncc - (asp - t_asp).abs() * 0.25 - dy.unsigned_abs() as f32 * 0.02;
            if sc > best_sc {
                best_sc = sc;
                best_d = digit_idx as u32;
            }
        }
    }
    Some((best_d, best_sc))
}

/// Reads the top-left white Fontin stack count inside one slot patch using local-contrast white-ink
/// extraction and calibrated 8x12 Fontin digit templates (`0..=9`).
/// Returns `(quantity, uncertain)`. Defaults to `(1, false)` when no clear multi-digit badge exists.
pub fn read_slot_stack_count(slot_patch: &RgbaImage) -> (u32, bool) {
    let sw = slot_patch.width() as usize;
    let sh = slot_patch.height() as usize;
    if sw < 14 || sh < 14 {
        return (1, true);
    }

    let y_lo = ((sh as f32 * 0.06).round() as usize).max(2).min(sh - 1);
    let y_hi = ((sh as f32 * 0.38).round() as usize).min(sh);
    let x_lo = ((sw as f32 * 0.04).round() as usize).max(2).min(sw - 1);
    let x_hi = ((sw as f32 * 0.84).round() as usize).min(sw);
    if y_hi <= y_lo + 4 || x_hi <= x_lo + 4 {
        return (1, true);
    }
    let rw = x_hi - x_lo;
    let rh = y_hi - y_lo;

    let mut lum = vec![0.0_f32; rw * rh];
    let mut vmin_arr = vec![0.0_f32; rw * rh];
    for y in 0..rh {
        for x in 0..rw {
            let p = slot_patch.get_pixel((x_lo + x) as u32, (y_lo + y) as u32);
            let idx = y * rw + x;
            lum[idx] = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            vmin_arr[idx] = p[0].min(p[1]).min(p[2]) as f32;
        }
    }

    // Separable 5x5 local minimum luminance (detects dark drop shadow around crisp Fontin strokes)
    let mut tmp_min = vec![255.0_f32; rw * rh];
    for y in 0..rh {
        let row = y * rw;
        for x in 0..rw {
            let xa = x.saturating_sub(2);
            let xb = (x + 2).min(rw - 1);
            let mut m = 255.0_f32;
            for nx in xa..=xb {
                m = m.min(lum[row + nx]);
            }
            tmp_min[row + x] = m;
        }
    }
    let mut ink = vec![0.0_f32; rw * rh];
    let mut core = vec![false; rw * rh];
    for y in 0..rh {
        let ya = y.saturating_sub(2);
        let yb = (y + 2).min(rh - 1);
        for x in 0..rw {
            let mut lmin = 255.0_f32;
            for ny in ya..=yb {
                lmin = lmin.min(tmp_min[ny * rw + x]);
            }
            let idx = y * rw + x;
            if (lum[idx] - lmin) >= 62.0 && lmin < 105.0 {
                let v = ((vmin_arr[idx] - 136.0) / 95.0).clamp(0.0, 1.0);
                ink[idx] = v;
                if vmin_arr[idx] >= 182.0 {
                    core[idx] = true;
                }
            }
        }
    }

    // Lock vertical text baseline window onto the top-left 38% of the slot (staying near the top edge
    // so bright artwork in the middle of the icon cannot pull the band downward off the stack digits)
    let exp_h = ((sh as f32 * 0.185).round() as usize).clamp(5, rh);
    let left_w = ((rw as f32 * 0.38).round() as usize).clamp(6, rw);
    let max_yy = ((sh as f32 * 0.075).round() as usize)
        .max(2)
        .min(rh.saturating_sub(exp_h));
    let mut best_y = 0usize;
    let mut best_s = -1.0_f32;
    for yy in 0..=max_yy {
        let mut s = 0.0_f32;
        for r in yy..(yy + exp_h) {
            for x in 0..left_w {
                s += ink[r * rw + x];
            }
        }
        if s > best_s {
            best_s = s;
            best_y = yy;
        }
    }
    if best_s < 1.2 {
        return (1, false);
    }

    let mut ty0 = best_y;
    let mut ty1 = (best_y + exp_h - 1).min(rh - 1);
    if ty0 > 0 && (0..left_w).any(|x| ink[(ty0 - 1) * rw + x] >= 0.40) {
        ty0 -= 1;
    }
    if ty1 + 1 < rh && (0..left_w).any(|x| ink[(ty1 + 1) * rw + x] >= 0.40) {
        ty1 += 1;
    }
    let bh = ty1 - ty0 + 1;
    let bw = rw;
    if bh < 4 {
        return (1, false);
    }

    let mut band = vec![0.0_f32; bw * bh];
    let mut core_b = vec![false; bw * bh];
    let mut col_sum = vec![0.0_f32; bw];
    let mut col_max = vec![0.0_f32; bw];
    for y in 0..bh {
        for x in 0..bw {
            let v = ink[(ty0 + y) * rw + x];
            band[y * bw + x] = v;
            core_b[y * bw + x] = core[(ty0 + y) * rw + x];
            col_sum[x] += v;
            if v > col_max[x] {
                col_max[x] = v;
            }
        }
    }

    let max_gap = ((bh as f32 * 0.32).round() as usize).max(2);
    let start_limit = ((rw as f32 * 0.28).round() as usize).max(8);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut in_r = false;
    let mut r0 = 0usize;
    for x in 0..bw {
        let active = col_sum[x] >= 0.36 && col_max[x] >= 0.28;
        if active {
            if !in_r {
                if runs.is_empty() && x > start_limit {
                    break;
                }
                if let Some(&(_, prev_end)) = runs.last() {
                    if x.saturating_sub(prev_end) > max_gap {
                        break;
                    }
                }
                r0 = x;
                in_r = true;
            }
        } else if in_r {
            runs.push((r0, x));
            in_r = false;
        }
    }
    if in_r {
        runs.push((r0, bw));
    }

    let count_core = |xa: usize, xb: usize| -> usize {
        let mut c = 0usize;
        for y in 0..bh {
            for x in xa..xb {
                if core_b[y * bw + x] {
                    c += 1;
                }
            }
        }
        c
    };
    let min_core = (bh / 3).max(2);
    while let Some(&(a, b)) = runs.first() {
        let mut rows_active = 0usize;
        for y in 0..bh {
            if (a..b).any(|x| band[y * bw + x] > 0.18) {
                rows_active += 1;
            }
        }
        if b.saturating_sub(a) < 2
            || rows_active < ((bh as f32 * 0.50) as usize).max(4)
            || count_core(a, b) < min_core
        {
            runs.remove(0);
        } else {
            break;
        }
    }
    if runs.is_empty() {
        return (1, false);
    }

    let single_max_w = ((bh as f32 * 0.74).round() as usize).max(8);
    let split_max_w = ((bh as f32 * 0.78).round() as usize).max(7);
    let mut digits: Vec<u32> = Vec::with_capacity(5);
    let mut min_sc = 1.0_f32;

    for (a, b) in runs {
        if digits.len() >= 5 {
            break;
        }
        let w_run = b.saturating_sub(a);
        if w_run < 2 {
            continue;
        }
        let mut try_split = w_run > single_max_w;
        if !try_split {
            if count_core(a, b) < min_core {
                if !digits.is_empty() {
                    break;
                }
                continue;
            }
            if let Some((d, sc)) = match_fontin_glyph_crop(&band, bw, bh, a, b) {
                let thr = if digits.is_empty() { 0.30 } else { 0.50 };
                if sc >= thr {
                    digits.push(d);
                    min_sc = min_sc.min(sc);
                } else if w_run >= 8 {
                    // Wide single run whose full span failed likely has adjacent specular noise
                    try_split = true;
                } else if !digits.is_empty() {
                    break;
                }
            } else if w_run >= 8 {
                try_split = true;
            } else if !digits.is_empty() {
                break;
            }
        }
        if try_split {
            // Wide run: touching digits or a digit touching faint specular highlight pixels
            let mut cur = a;
            while cur + 1 < b && digits.len() < 5 {
                let rem = b - cur;
                if rem <= single_max_w {
                    if count_core(cur, b) < min_core {
                        break;
                    }
                    if let Some((d, sc)) = match_fontin_glyph_crop(&band, bw, bh, cur, b) {
                        let thr = if digits.is_empty() { 0.30 } else { 0.50 };
                        if sc >= thr {
                            digits.push(d);
                            min_sc = min_sc.min(sc);
                            break;
                        }
                    }
                    if rem < 8 {
                        break;
                    }
                }
                let mut best_next: Option<(f32, f32, u32, usize)> = None;
                let max_sx = if col_sum[cur] < 1.35 && cur + 2 < b {
                    cur + 1
                } else {
                    cur
                };
                for sx in cur..=max_sx {
                    let srem = b - sx;
                    let max_w = srem.min(split_max_w);
                    for ww in 2..=max_w {
                        let ex = sx + ww;
                        if count_core(sx, ex) < min_core {
                            continue;
                        }
                        if let Some((d, sc)) = match_fontin_glyph_crop(&band, bw, bh, sx, ex) {
                            let valley = if ex < b {
                                0.08 * (1.0 - (col_sum[ex] / (bh as f32 * 0.45).max(1.0)).min(1.0))
                            } else {
                                0.0
                            };
                            let tot = sc + valley - (sx - cur) as f32 * 0.02;
                            if best_next.is_none_or(|bn| tot > bn.0) {
                                best_next = Some((tot, sc, d, ex));
                            }
                        }
                    }
                }
                let thr = if digits.is_empty() { 0.34 } else { 0.50 };
                let Some((_, sc, d, ex)) = best_next else {
                    break;
                };
                if sc < thr {
                    break;
                }
                digits.push(d);
                min_sc = min_sc.min(sc);
                cur = ex;
                if cur < b && col_sum[cur] < (bh as f32 * 0.12).max(0.50) {
                    cur += 1;
                }
            }
        }
    }

    if digits.is_empty() {
        return (1, true);
    }
    let mut value = 0u32;
    for d in digits {
        value = value.saturating_mul(10).saturating_add(d);
    }
    if value == 0 {
        (1, true)
    } else {
        (value.min(99_999), min_sc < 0.60)
    }
}

/// Parses a user-provided PoE 2 stash screenshot completely offline using local cached icons.
pub fn parse_poe2_stash_screenshot_bytes(
    image_bytes: &[u8],
    tab_id: &str,
    tab_kind: &str,
    source_label: &str,
    prices: &Poe2PriceTable,
) -> Result<ScreenshotParseResult> {
    let t0 = std::time::Instant::now();
    let dyn_img = image::load_from_memory(image_bytes)
        .context("Could not decode screenshot (expected PNG, JPG, or WebP)")?;
    let full_rgba = dyn_img.to_rgba8();
    let canvas = crop_poe2_stash_canvas(&full_rgba);
    let cw = canvas.width().max(1);
    let ch = canvas.height().max(1);

    let cache_dir = icons_cache_dir();
    let templates = load_template_bank(prices, tab_kind, &cache_dir);

    let mut slots: Vec<ParsedScreenshotSlot> = Vec::new();
    let detected_slot_count: usize;

    if tab_kind.eq_ignore_ascii_case("Currency") && cw >= 120 && ch >= 120 {
        // Exact 51-slot aligned Currency Tab parser (37 fixed dedicated slots + 14 generic 2x7 slots)
        let (dx, dy) = align_poe2_currency_grid(&canvas);
        let mut occupied_count = 0usize;

        for &(item_name, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
            let x0 = ((sx + dx) * cw as f32).round().max(0.0) as u32;
            let y0 = ((sy + dy) * ch as f32).round().max(0.0) as u32;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * cw as f32)
                .round()
                .min(cw as f32) as u32;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * ch as f32)
                .round()
                .min(ch as f32) as u32;
            if x1 <= x0 + 6 || y1 <= y0 + 6 {
                continue;
            }
            let patch = image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
            if !is_currency_slot_occupied(&patch) {
                continue;
            }
            occupied_count += 1;
            let (qty, qty_uncertain) = read_slot_stack_count(&patch);
            let key = item_name.to_ascii_lowercase();
            let price_entry = prices.by_name.get(&key);
            let unit_exalted = if key == "exalted orb" {
                1.0
            } else if key == "divine orb" {
                prices.divine_exalted.max(1.0)
            } else {
                price_entry.map(|e| e.exalted_value).unwrap_or(0.0)
            };
            let icon = prices
                .icon_for(item_name)
                .map(str::to_string)
                .or_else(|| price_entry.map(|e| e.icon.clone()))
                .unwrap_or_default();
            let category = price_entry
                .map(|e| e.category.clone())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "Currency".to_string());
            slots.push(ParsedScreenshotSlot {
                name: item_name.to_string(),
                category,
                icon,
                quantity: qty.max(1),
                unit_exalted,
                match_confidence: 0.99,
                qty_uncertain,
                norm_rect: [
                    x0 as f32 / cw as f32,
                    y0 as f32 / ch as f32,
                    x1 as f32 / cw as f32,
                    y1 as f32 / ch as f32,
                ],
            });
        }

        // Bottom 14 generic 2x7 slots: icon-template match each occupied slot
        for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
            let x0 = ((sx + dx) * cw as f32).round().max(0.0) as u32;
            let y0 = ((sy + dy) * ch as f32).round().max(0.0) as u32;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * cw as f32)
                .round()
                .min(cw as f32) as u32;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * ch as f32)
                .round()
                .min(ch as f32) as u32;
            if x1 <= x0 + 6 || y1 <= y0 + 6 {
                continue;
            }
            let patch = image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
            if !is_currency_slot_occupied(&patch) {
                continue;
            }
            occupied_count += 1;
            let (qty, qty_uncertain) = read_slot_stack_count(&patch);
            let (p_opp, p_grad) = patch_opp_and_grad(&patch);
            let mut best_match: Option<(&IconTemplate, f32)> = None;
            for tmpl in &templates {
                let sc = score_template_against_patch(tmpl, &p_opp, &p_grad);
                if best_match.is_none_or(|(_, bsc)| sc > bsc) {
                    best_match = Some((tmpl, sc));
                }
            }
            if let Some((tmpl, raw_score)) = best_match {
                let conf = raw_score.clamp(0.0, 1.0);
                if conf >= 0.34 {
                    slots.push(ParsedScreenshotSlot {
                        name: tmpl.name.clone(),
                        category: tmpl.category.clone(),
                        icon: tmpl.icon.clone(),
                        quantity: qty.max(1),
                        unit_exalted: tmpl.unit_exalted,
                        match_confidence: conf,
                        qty_uncertain,
                        norm_rect: [
                            x0 as f32 / cw as f32,
                            y0 as f32 / ch as f32,
                            x1 as f32 / cw as f32,
                            y1 as f32 / ch as f32,
                        ],
                    });
                }
            }
        }
        detected_slot_count = occupied_count;
    } else {
        let boxes = detect_occupied_slot_boxes(&canvas, tab_kind);
        detected_slot_count = boxes.len();
        for &(x0, y0, x1, y1) in &boxes {
            let bw = x1.saturating_sub(x0).max(1);
            let bh = y1.saturating_sub(y0).max(1);
            let slot_patch = image::imageops::crop_imm(&canvas, x0, y0, bw, bh).to_image();

            // Read top-left stack count
            let (qty, qty_uncertain) = read_slot_stack_count(&slot_patch);

            // Match inner artwork against cached PoE 2 icon templates
            let (p_opp, p_grad) = patch_opp_and_grad(&slot_patch);
            let mut best_match: Option<(&IconTemplate, f32)> = None;
            for tmpl in &templates {
                let mut sc = score_template_against_patch(tmpl, &p_opp, &p_grad);
                if tmpl.is_primary_cat {
                    sc += 0.06;
                }
                if best_match.is_none_or(|(_, bsc)| sc > bsc) {
                    best_match = Some((tmpl, sc));
                }
            }

            let norm_rect = [
                x0 as f32 / cw as f32,
                y0 as f32 / ch as f32,
                x1 as f32 / cw as f32,
                y1 as f32 / ch as f32,
            ];

            if let Some((tmpl, raw_score)) = best_match {
                let conf = raw_score.clamp(0.0, 1.0);
                if conf >= 0.34 {
                    slots.push(ParsedScreenshotSlot {
                        name: tmpl.name.clone(),
                        category: tmpl.category.clone(),
                        icon: tmpl.icon.clone(),
                        quantity: qty.max(1),
                        unit_exalted: tmpl.unit_exalted,
                        match_confidence: conf,
                        qty_uncertain,
                        norm_rect,
                    });
                }
            }
        }
    }

    // Build crisp 320px preview thumbnail of the cropped stash canvas for interactive review
    let prev_side = cw.max(ch).min(320);
    let prev_w = ((cw as f32 * prev_side as f32) / cw.max(ch) as f32)
        .round()
        .max(1.0) as u32;
    let prev_h = ((ch as f32 * prev_side as f32) / cw.max(ch) as f32)
        .round()
        .max(1.0) as u32;
    let preview_rgba = image::imageops::resize(
        &canvas,
        prev_w,
        prev_h,
        image::imageops::FilterType::Triangle,
    );
    let preview_image = ColorImage::from_rgba_unmultiplied(
        [prev_w as usize, prev_h as usize],
        preview_rgba.as_raw(),
    );

    Ok(ScreenshotParseResult {
        tab_id: tab_id.to_string(),
        tab_kind: tab_kind.to_string(),
        source_label: source_label.to_string(),
        preview_image,
        slots,
        detected_slot_count,
        template_count: templates.len(),
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Opens the desktop's native file picker without linking any GTK/Win32 GUI library dynamically.
pub fn pick_screenshot_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select PoE 2 Stash Screenshot",
                "--file-filter=Image files | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args([
                "--getopenfilename",
                ".",
                "Image Files (*.png *.jpg *.jpeg *.webp)",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
        }
        None
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let ps = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'Images|*.png;*.jpg;*.jpeg;*.webp'; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) }"#;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Reads an image explicitly placed on the system clipboard by the user (e.g. PrintScreen / Snip).
pub fn read_clipboard_image_bytes() -> Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        for (bin, args) in [
            ("wl-paste", &["--no-newline", "--type", "image/png"][..]),
            ("wl-paste", &["--no-newline", "--type", "image/jpeg"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-o"][..],
            ),
        ] {
            if let Ok(out) = std::process::Command::new(bin).args(args).output() {
                if out.status.success() && out.stdout.len() > 64 {
                    return Ok(out.stdout);
                }
            }
        }
        anyhow::bail!(
            "No image found on clipboard. Copy a screenshot first, or drag and drop a PNG/JPG file."
        )
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let tmp = std::env::temp_dir().join(format!(
            "poe-wealth-clip-{}.png",
            std::process::id()
        ));
        let tmp_str = tmp.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $img = [System.Windows.Forms.Clipboard]::GetImage(); if ($img -ne $null) {{ $img.Save('{tmp_str}', [System.Drawing.Imaging.ImageFormat]::Png); Write-Output 'OK' }}"
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("Failed reading Windows clipboard")?;
        if out.status.success() && tmp.exists() {
            let bytes = std::fs::read(&tmp);
            let _ = std::fs::remove_file(&tmp);
            if let Ok(b) = bytes {
                if b.len() > 64 {
                    return Ok(b);
                }
            }
        }
        anyhow::bail!(
            "No image found on clipboard. Copy a screenshot first (Win+Shift+S), or drop a PNG/JPG file."
        )
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        anyhow::bail!("Clipboard image paste is not supported on this OS; select or drop a file.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn paint_fontin_digits_into(
        img: &mut RgbaImage,
        mut ox: u32,
        oy: u32,
        digits: &str,
        glyph_h: u32,
    ) {
        let gh = glyph_h.max(6);
        for ch in digits.chars() {
            let Some(d) = ch.to_digit(10) else {
                continue;
            };
            let (asp, ref tmpl) = FONTIN_8X12_TEMPLATES[d as usize];
            let gw = ((gh as f32 * asp).round() as u32).max(3);
            // Soft dark drop shadow behind each glyph, matching PoE 2 stack text rendering
            for y in oy.saturating_sub(1)..=(oy + gh) {
                for x in ox.saturating_sub(1)..=(ox + gw) {
                    if x < img.width() && y < img.height() {
                        img.put_pixel(x, y, image::Rgba([10, 12, 16, 255]));
                    }
                }
            }
            for dy in 0..gh {
                let fy = ((dy as f32 + 0.5) * 12.0 / gh as f32 - 0.5).clamp(0.0, 11.0);
                let iy0 = fy.floor() as usize;
                let iy1 = (iy0 + 1).min(11);
                let wy = fy - iy0 as f32;
                for dx in 0..gw {
                    let fx = ((dx as f32 + 0.5) * 8.0 / gw as f32 - 0.5).clamp(0.0, 7.0);
                    let ix0 = fx.floor() as usize;
                    let ix1 = (ix0 + 1).min(7);
                    let wx = fx - ix0 as f32;
                    let v00 = tmpl[iy0 * 8 + ix0] as f32;
                    let v10 = tmpl[iy0 * 8 + ix1] as f32;
                    let v01 = tmpl[iy1 * 8 + ix0] as f32;
                    let v11 = tmpl[iy1 * 8 + ix1] as f32;
                    let v = (v00 * (1.0 - wx) + v10 * wx) * (1.0 - wy)
                        + (v01 * (1.0 - wx) + v11 * wx) * wy;
                    let px = ox + dx;
                    let py = oy + dy;
                    if px < img.width() && py < img.height() && v > 18.0 {
                        let a = (v / 255.0).clamp(0.0, 1.0);
                        // Inverse of `(vmin - 136.0) / 95.0` ink ramp so synthetic glyphs match real Fontin ink
                        let c = (136.0 + a * 119.0).round().min(255.0) as u8;
                        img.put_pixel(px, py, image::Rgba([c, c, c, 255]));
                    }
                }
            }
            ox = ox.saturating_add(gw + 2);
        }
    }

    #[test]
    fn crops_ultrawide_stash_canvas_and_reads_fontin_stack_counts() {
        // 1. Ultrawide 3440x1440 screenshot crops cleanly to a square stash canvas (~845x845)
        let dummy = RgbaImage::from_pixel(3440, 1440, image::Rgba([10, 10, 14, 255]));
        let crop = crop_poe2_stash_canvas(&dummy);
        assert_eq!(crop.width(), crop.height());
        assert!((crop.width() as i32 - 845).abs() <= 4);

        // Already-cropped square stash screenshot stays intact
        let tight = RgbaImage::from_pixel(600, 600, image::Rgba([10, 10, 14, 255]));
        let crop2 = crop_poe2_stash_canvas(&tight);
        assert_eq!(crop2.dimensions(), (600, 600));

        // 2. Stack count reader decodes multi-digit Fontin counts ("42" and "1239") cleanly
        let mut slot = RgbaImage::from_pixel(64, 64, image::Rgba([14, 18, 34, 255]));
        paint_fontin_digits_into(&mut slot, 5, 6, "42", 12);
        let (qty, uncertain) = read_slot_stack_count(&slot);
        assert_eq!(qty, 42);
        assert!(!uncertain);

        let mut slot4 = RgbaImage::from_pixel(64, 64, image::Rgba([14, 18, 34, 255]));
        paint_fontin_digits_into(&mut slot4, 5, 6, "1239", 12);
        let (qty4, uncertain4) = read_slot_stack_count(&slot4);
        assert_eq!(qty4, 1239);
        assert!(!uncertain4);

        // Low-resolution 20x20 slot patch must never panic (gracefully falls back to 1)
        let tiny = RgbaImage::from_pixel(20, 20, image::Rgba([14, 18, 34, 255]));
        let (tiny_qty, _) = read_slot_stack_count(&tiny);
        assert_eq!(tiny_qty, 1);
    }

    #[test]
    fn detects_occupied_slots_and_matches_icon_templates_with_high_confidence() {
        // Build two distinct synthetic icons (golden orb vs cyan gem)
        let mut gold_orb = RgbaImage::from_pixel(48, 48, image::Rgba([0, 0, 0, 0]));
        let mut cyan_gem = RgbaImage::from_pixel(48, 48, image::Rgba([0, 0, 0, 0]));
        for y in 0..48u32 {
            for x in 0..48u32 {
                let dx = x as f32 - 23.5;
                let dy = y as f32 - 23.5;
                if dx * dx + dy * dy <= 17.0 * 17.0 {
                    let shade = (255.0 - (dx.hypot(dy) * 5.0)).clamp(110.0, 255.0) as u8;
                    gold_orb.put_pixel(x, y, image::Rgba([shade, (shade as f32 * 0.78) as u8, 48, 255]));
                }
                if dx.abs() + dy.abs() <= 18.0 {
                    cyan_gem.put_pixel(x, y, image::Rgba([44, 200, 232, 255]));
                }
            }
        }

        let t_gold = build_template_from_rgba(
            &gold_orb,
            "Divine Orb".to_string(),
            "Currency".to_string(),
            String::new(),
            1208.0,
            true,
        )
        .unwrap();
        let t_cyan = build_template_from_rgba(
            &cyan_gem,
            "Exalted Orb".to_string(),
            "Currency".to_string(),
            String::new(),
            1.0,
            true,
        )
        .unwrap();

        // Place gold orb onto a 480x480 Normal 12x12 stash canvas at cell (2, 1) with stack "15"
        let mut canvas = RgbaImage::from_pixel(480, 480, image::Rgba([12, 14, 18, 255]));
        let cell = 40u32;
        let scaled_orb = image::imageops::resize(
            &gold_orb,
            34,
            34,
            image::imageops::FilterType::Triangle,
        );
        image::imageops::overlay(&mut canvas, &scaled_orb, (2 * cell + 3) as i64, (cell + 3) as i64);
        paint_fontin_digits_into(&mut canvas, 2 * cell + 4, cell + 4, "15", 8);

        let boxes = detect_occupied_slot_boxes(&canvas, "Normal 12x12");
        assert_eq!(boxes.len(), 1);
        let (x0, y0, x1, y1) = boxes[0];
        let patch = image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
        let (qty, _) = read_slot_stack_count(&patch);
        assert_eq!(qty, 15);

        let (p_opp, p_grad) = patch_opp_and_grad(&patch);
        let s_gold = score_template_against_patch(&t_gold, &p_opp, &p_grad);
        let s_cyan = score_template_against_patch(&t_cyan, &p_opp, &p_grad);
        assert!(
            s_gold > 0.70 && s_gold > s_cyan + 0.25,
            "Expected golden orb to clearly outscore cyan gem: gold={s_gold:.3}, cyan={s_cyan:.3}"
        );
    }

    #[test]
    fn aligns_and_reads_dedicated_poe2_currency_slots_with_exact_tier_names() {
        let side = 600u32;
        let shift_x = 6i32;
        let shift_y = -4i32;
        let mut canvas = RgbaImage::from_pixel(side, side, image::Rgba([38, 36, 32, 255]));

        let paint_slot_bg = |img: &mut RgbaImage, sx: f32, sy: f32, col: [u8; 4]| {
            let x0 = ((sx * side as f32).round() as i32 + shift_x).max(0) as u32;
            let y0 = ((sy * side as f32).round() as i32 + shift_y).max(0) as u32;
            let x1 = (((sx + POE2_CURRENCY_SLOT_SIZE) * side as f32).round() as i32 + shift_x)
                .clamp(0, side as i32) as u32;
            let y1 = (((sy + POE2_CURRENCY_SLOT_SIZE) * side as f32).round() as i32 + shift_y)
                .clamp(0, side as i32) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Rgba(col));
                }
            }
            (x0, y0, x1, y1)
        };

        // Paint dark recessed backgrounds for all 51 Currency slots so alignment locks onto the shifted grid
        for &(_, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
            paint_slot_bg(&mut canvas, sx, sy, [14, 14, 16, 255]);
        }
        for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
            paint_slot_bg(&mut canvas, sx, sy, [14, 14, 16, 255]);
        }

        // Populate 3 tiered / high-value dedicated slots with navy interior, orb highlight, and Fontin count
        let populated = [
            ("Orb of Transmutation", "469", [70, 145, 245, 255]),
            ("Greater Exalted Orb", "26", [225, 185, 85, 255]),
            ("Divine Orb", "19", [230, 215, 165, 255]),
        ];
        for (target_name, count_str, orb_col) in populated {
            let &(_, sx, sy) = POE2_CURRENCY_DEDICATED_SLOTS
                .iter()
                .find(|&&(n, _, _)| n == target_name)
                .expect("dedicated slot exists");
            let (x0, y0, x1, y1) = paint_slot_bg(&mut canvas, sx, sy, [12, 22, 48, 255]);
            let cx = (x0 + x1) / 2;
            let cy = (y0 + y1) / 2;
            for y in y0..y1 {
                for x in x0..x1 {
                    let dx = x as f32 - cx as f32;
                    let dy = y as f32 - cy as f32;
                    if dx * dx + dy * dy <= 13.0 * 13.0 {
                        canvas.put_pixel(x, y, image::Rgba(orb_col));
                    }
                }
            }
            paint_fontin_digits_into(&mut canvas, x0 + 4, y0 + 5, count_str, 10);
        }

        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(canvas)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .expect("encode synthetic currency screenshot");

        let mut prices = Poe2PriceTable {
            divine_exalted: 250.0,
            ..Default::default()
        };
        for (name, val) in [
            ("Orb of Transmutation", 0.05),
            ("Greater Exalted Orb", 12.0),
            ("Divine Orb", 250.0),
        ] {
            prices.by_name.insert(
                name.to_ascii_lowercase(),
                Poe2PriceEntry {
                    name: name.to_string(),
                    id: String::new(),
                    details_id: String::new(),
                    api_type: "Currency".to_string(),
                    category: "Currency".to_string(),
                    divine_value: val / 250.0,
                    exalted_value: val,
                    volume_divine: 100.0,
                    change_7d_pct: None,
                    sparkline: Vec::new(),
                    icon: String::new(),
                    base_type: String::new(),
                    scout_item_id: None,
                    listing_count: 10,
                },
            );
        }

        let res = parse_poe2_stash_screenshot_bytes(
            &png_bytes,
            "curr-1",
            "Currency",
            "synthetic-currency.png",
            &prices,
        )
        .expect("parse synthetic currency tab");

        assert_eq!(res.detected_slot_count, 3);
        assert_eq!(res.slots.len(), 3);

        let by_name: HashMap<&str, &ParsedScreenshotSlot> =
            res.slots.iter().map(|s| (s.name.as_str(), s)).collect();
        for (expected_name, expected_qty) in [
            ("Orb of Transmutation", 469u32),
            ("Greater Exalted Orb", 26u32),
            ("Divine Orb", 19u32),
        ] {
            let slot = by_name
                .get(expected_name)
                .unwrap_or_else(|| panic!("missing dedicated slot {expected_name}"));
            assert_eq!(slot.quantity, expected_qty, "slot {expected_name}");
            assert!(slot.match_confidence >= 0.98, "slot {expected_name}");
            assert!(!slot.qty_uncertain, "slot {expected_name} should be certain");
        }
    }
}
