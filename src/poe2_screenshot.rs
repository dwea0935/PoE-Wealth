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
        // Currency tab has 14 generic bottom slots often holding Runes, Soul Cores, Omens, Essences, Fragments
        "Currency" => &[
            "Rune",
            "Soul Core",
            "Essence",
            "Ritual",
            "Fragment",
            "Delirium",
            "Breach",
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

/// Canonical 6x10 glyph bitmaps for crisp Fontin stack-count digits (`0`..`9`).
const DIGIT_TEMPLATES: [(&str, u32); 10] = [
    (
        ".####.\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         .####.",
        0,
    ),
    (
        "..##..\
         .###..\
         ..##..\
         ..##..\
         ..##..\
         ..##..\
         ..##..\
         ..##..\
         ..##..\
         .####.",
        1,
    ),
    (
        ".####.\
         ##..##\
         ....##\
         ...##.\
         ..##..\
         .##...\
         ##....\
         ##....\
         ##....\
         ######",
        2,
    ),
    (
        ".####.\
         ##..##\
         ....##\
         ..###.\
         ....##\
         ....##\
         ....##\
         ##..##\
         ##..##\
         .####.",
        3,
    ),
    (
        "...##.\
         ..###.\
         .##.##\
         ##..##\
         ##..##\
         ######\
         ....##\
         ....##\
         ....##\
         ....##",
        4,
    ),
    (
        "######\
         ##....\
         ##....\
         #####.\
         ....##\
         ....##\
         ....##\
         ##..##\
         ##..##\
         .####.",
        5,
    ),
    (
        ".####.\
         ##..##\
         ##....\
         #####.\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         .####.",
        6,
    ),
    (
        "######\
         ....##\
         ...##.\
         ...##.\
         ..##..\
         ..##..\
         ..##..\
         .##...\
         .##...\
         .##...",
        7,
    ),
    (
        ".####.\
         ##..##\
         ##..##\
         ##..##\
         .####.\
         ##..##\
         ##..##\
         ##..##\
         ##..##\
         .####.",
        8,
    ),
    (
        ".####.\
         ##..##\
         ##..##\
         ##..##\
         .#####\
         ....##\
         ....##\
         ##..##\
         ##..##\
         .####.",
        9,
    ),
];

fn match_digit_glyph(mask: &[bool], gw: usize, gh: usize) -> Option<(u32, f32)> {
    if gw == 0 || gh == 0 {
        return None;
    }
    // Very narrow vertical bar is strongly `'1'` in Fontin
    let aspect = gw as f32 / gh as f32;
    let mut best_digit = 0u32;
    let mut best_score = -1.0_f32;

    for &(pat, digit) in &DIGIT_TEMPLATES {
        let mut inter = 0.0_f32;
        let mut union = 0.0_f32;
        for ty in 0..10usize {
            let sy = ((ty as f32 + 0.5) * gh as f32 / 10.0)
                .floor()
                .clamp(0.0, (gh - 1) as f32) as usize;
            for tx in 0..6usize {
                let sx = ((tx as f32 + 0.5) * gw as f32 / 6.0)
                    .floor()
                    .clamp(0.0, (gw - 1) as f32) as usize;
                let a = mask[sy * gw + sx];
                let b = pat.as_bytes()[ty * 6 + tx] == b'#';
                if a && b {
                    inter += 1.0;
                }
                if a || b {
                    union += 1.0;
                }
            }
        }
        let mut iou = if union > 0.0 { inter / union } else { 0.0 };
        if digit == 1 && aspect < 0.42 {
            iou += 0.18;
        } else if digit != 1 && aspect < 0.32 {
            iou -= 0.15;
        }
        if iou > best_score {
            best_score = iou;
            best_digit = digit;
        }
    }
    if best_score >= 0.30 {
        Some((best_digit, best_score.clamp(0.0, 1.0)))
    } else {
        None
    }
}

/// Reads the top-left white/pale-gold Fontin stack count inside one slot patch.
/// Returns `(quantity, uncertain)`. Defaults to `(1, false)` when no clear multi-digit badge exists.
pub fn read_slot_stack_count(slot_patch: &RgbaImage) -> (u32, bool) {
    let sw = slot_patch.width();
    let sh = slot_patch.height();
    if sw < 14 || sh < 14 {
        return (1, true);
    }
    let rw = ((sw as f32 * 0.72).round() as usize).clamp(8, sw as usize);
    let rh = ((sh as f32 * 0.40).round() as usize).clamp(6, sh as usize);

    // Bright white/pale-yellow Fontin ink with a dark drop shadow nearby
    let mut fg = vec![false; rw * rh];
    let mut ink_count = 0usize;
    for y in 0..rh {
        for x in 0..rw {
            let p = slot_patch.get_pixel(x as u32, y as u32);
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            let sat = if vmax > 0 {
                (vmax - vmin) as f32 / vmax as f32
            } else {
                0.0
            };
            // White stack counts (`sat < 0.30`, `vmax >= 182`) or yellow full-stack counts (`r>=185, g>=170`)
            let is_bright_text = vmax >= 180 && (sat <= 0.34 || (p[0] >= 185 && p[1] >= 165));
            if !is_bright_text {
                continue;
            }
            // Verify dark outline/shadow pixel within 3px radius
            let mut has_dark = false;
            let y_lo = y.saturating_sub(3);
            let y_hi = (y + 3).min(rh - 1);
            let x_lo = x.saturating_sub(3);
            let x_hi = (x + 3).min(rw - 1);
            'shadow: for sy in y_lo..=y_hi {
                for sx in x_lo..=x_hi {
                    let sp = slot_patch.get_pixel(sx as u32, sy as u32);
                    let lum = (sp[0] as u32 * 299 + sp[1] as u32 * 587 + sp[2] as u32 * 114) / 1000;
                    if lum < 72 {
                        has_dark = true;
                        break 'shadow;
                    }
                }
            }
            if has_dark {
                fg[y * rw + x] = true;
                ink_count += 1;
            }
        }
    }

    if ink_count < 4 {
        return (1, false);
    }

    // Segment contiguous horizontal ink columns into glyph boxes
    let mut col_has_ink = vec![false; rw];
    for x in 0..rw {
        for y in 0..rh {
            if fg[y * rw + x] {
                col_has_ink[x] = true;
                break;
            }
        }
    }

    let mut glyphs: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut x = 0usize;
    while x < rw {
        while x < rw && !col_has_ink[x] {
            x += 1;
        }
        if x >= rw {
            break;
        }
        let gx0 = x;
        while x < rw && col_has_ink[x] {
            x += 1;
        }
        let gx1 = x;
        let mut gy0 = rh;
        let mut gy1 = 0usize;
        let mut pixels = 0usize;
        for yy in 0..rh {
            for xx in gx0..gx1 {
                if fg[yy * rw + xx] {
                    if yy < gy0 {
                        gy0 = yy;
                    }
                    if yy + 1 > gy1 {
                        gy1 = yy + 1;
                    }
                    pixels += 1;
                }
            }
        }
        let gw = gx1.saturating_sub(gx0);
        let gh = gy1.saturating_sub(gy0);
        if pixels >= 3 && gw >= 1 && gh >= 4 && gh <= (rh as f32 * 0.92) as usize {
            glyphs.push((gx0, gy0, gx1, gy1));
        }
    }

    if glyphs.is_empty() || glyphs.len() > 5 {
        return (1, !glyphs.is_empty());
    }

    // Filter out disconnected stray bright icon highlights far to the right of the top-left badge
    let first_y_mid = (glyphs[0].1 + glyphs[0].3) as f32 * 0.5;
    let max_gap = ((sh as f32 * 0.16).round() as usize).max(3);
    let mut badge_glyphs = Vec::with_capacity(glyphs.len());
    for g in glyphs {
        if let Some(prev) = badge_glyphs.last() {
            let &( _, _, px1, _): &(usize, usize, usize, usize) = prev;
            let y_mid = (g.1 + g.3) as f32 * 0.5;
            if g.0.saturating_sub(px1) > max_gap || (y_mid - first_y_mid).abs() > sh as f32 * 0.14 {
                break;
            }
        }
        badge_glyphs.push(g);
    }

    let mut value: u32 = 0;
    let mut min_conf = 1.0_f32;
    let mut recognized_any = false;
    for (gx0, gy0, gx1, gy1) in badge_glyphs {
        let gw = gx1 - gx0;
        let gh = gy1 - gy0;
        let mut sub = vec![false; gw * gh];
        for yy in 0..gh {
            for xx in 0..gw {
                sub[yy * gw + xx] = fg[(gy0 + yy) * rw + (gx0 + xx)];
            }
        }
        if let Some((digit, score)) = match_digit_glyph(&sub, gw, gh) {
            value = value.saturating_mul(10).saturating_add(digit);
            min_conf = min_conf.min(score);
            recognized_any = true;
        } else {
            min_conf = 0.0;
        }
    }

    if !recognized_any || value == 0 {
        (1, true)
    } else {
        (value.min(99_999), min_conf < 0.52)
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
    let boxes = detect_occupied_slot_boxes(&canvas, tab_kind);

    let mut slots: Vec<ParsedScreenshotSlot> = Vec::with_capacity(boxes.len());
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
        detected_slot_count: boxes.len(),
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

    fn paint_pattern_into(img: &mut RgbaImage, ox: u32, oy: u32, pat: &str, scale: u32) {
        for ty in 0..10u32 {
            for tx in 0..6u32 {
                if pat.as_bytes()[(ty * 6 + tx) as usize] == b'#' {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let x = ox + tx * scale + dx;
                            let y = oy + ty * scale + dy;
                            if x < img.width() && y < img.height() {
                                img.put_pixel(x, y, image::Rgba([242, 240, 232, 255]));
                            }
                        }
                    }
                }
            }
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

        // 2. Stack count reader decodes multi-digit counts ("42") cleanly on dark slot background
        let mut slot = RgbaImage::from_pixel(64, 64, image::Rgba([14, 16, 22, 255]));
        paint_pattern_into(&mut slot, 4, 3, DIGIT_TEMPLATES[4].0, 1);
        paint_pattern_into(&mut slot, 12, 3, DIGIT_TEMPLATES[2].0, 1);
        let (qty, uncertain) = read_slot_stack_count(&slot);
        assert_eq!(qty, 42);
        assert!(!uncertain);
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
        paint_pattern_into(&mut canvas, 2 * cell + 3, cell + 2, DIGIT_TEMPLATES[1].0, 1);
        paint_pattern_into(&mut canvas, 2 * cell + 11, cell + 2, DIGIT_TEMPLATES[5].0, 1);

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
}
