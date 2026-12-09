use anyhow::{Context, Result};
use eframe::egui::ColorImage;
use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tokio::sync::Semaphore;

use crate::config::{atomic_write_cache_bytes, icons_cache_dir};
use crate::icons::{derive_native_hd_icon_url, icon_cache_key};
use crate::poe2_pricing::Poe2PriceTable;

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

const TMPL_SZ: usize = 28;
const TMPL_LEN: usize = TMPL_SZ * TMPL_SZ;
/// Number of pixels outside the top-left 14x9 stack-count digit mask (`28*28 - 14*9 = 658`).
const VALID_PIXELS: usize = TMPL_LEN - 14 * 9;
const SHIFT_OFFSETS: [(i32, i32); 5] = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];

/// Packed contiguous SoA icon descriptor with foreground weights pre-multiplied so template
/// scoring runs as a branchless, SIMD-friendly 658-element dot product.
struct CachedIconDesc {
    w_opp_0: [f32; VALID_PIXELS],
    w_opp_1: [f32; VALID_PIXELS],
    w_opp_2: [f32; VALID_PIXELS],
    w_gx: [f32; VALID_PIXELS],
    w_gy: [f32; VALID_PIXELS],
    weight: [f32; VALID_PIXELS],
    inv_opp_norm: f32,
    inv_grad_norm: f32,
}

struct IconTemplate {
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary_cat: bool,
    desc: Arc<CachedIconDesc>,
}

struct ShiftedPatchPlane {
    opp_0: [f32; VALID_PIXELS],
    opp_1: [f32; VALID_PIXELS],
    opp_2: [f32; VALID_PIXELS],
    opp_sq: [f32; VALID_PIXELS],
    gx: [f32; VALID_PIXELS],
    gy: [f32; VALID_PIXELS],
    grad_sq: [f32; VALID_PIXELS],
}

struct PreparedPatch {
    shifts: [ShiftedPatchPlane; 5],
}

type DescriptorCacheMap = HashMap<String, (u64, bool, Arc<CachedIconDesc>)>;

fn descriptor_cache() -> &'static parking_lot::Mutex<DescriptorCacheMap> {
    static CACHE: OnceLock<parking_lot::Mutex<DescriptorCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
}

fn primary_categories_for_tab_kind(tab_kind: &str) -> &'static [&'static str] {
    match tab_kind.trim() {
        "Currency" => &["Currency"],
        "Essence" => &["Essence"],
        "Delirium" => &["Delirium"],
        "Socketables" | "Augment" => &["Rune", "Soul Core", "Idol"],
        "Expedition" => &["Expedition", "Verisium"],
        "Breach" => &["Breach"],
        "Ritual" => &["Ritual"],
        "Fragment" => &["Fragment", "Abyss"],
        _ => &[],
    }
}

fn secondary_categories_for_tab_kind(tab_kind: &str) -> &'static [&'static str] {
    match tab_kind.trim() {
        // Currency tab has 14 generic bottom slots often holding Abyss bones, Splinters, Runes, Omens, etc.
        "Currency" => &[
            "Abyss",
            "Breach",
            "Delirium",
            "Ritual",
            "Fragment",
            "Rune",
            "Soul Core",
            "Idol",
            "Essence",
            "Expedition",
            "Verisium",
            "Vaal",
            "Uncut Gem",
            "Lineage Support",
        ],
        "Socketables" | "Augment" => &["Vaal", "Currency", "Ritual", "Verisium"],
        "Delirium" => &["Fragment"],
        "Expedition" => &["Fragment", "Currency"],
        "Breach" => &["Fragment"],
        "Ritual" => &["Fragment"],
        "Fragment" => &["Breach", "Delirium", "Ritual", "Expedition", "Verisium", "Currency"],
        "Essence" => &["Currency"],
        _ => &[],
    }
}

fn infer_static_item_category(name_lower: &str) -> Option<&'static str> {
    if name_lower.contains("soul core") {
        Some("Soul Core")
    } else if name_lower.starts_with("idol of ") || name_lower.contains("talisman") {
        Some("Idol")
    } else if name_lower.contains("rune") {
        Some("Rune")
    } else if name_lower.starts_with("omen of ")
        || name_lower.contains("petition splinter")
        || name_lower.contains("audience with the king")
        || name_lower == "sacred bloom"
        || name_lower == "head of the king"
    {
        Some("Ritual")
    } else if name_lower.contains("catalyst") || name_lower.contains("breach") {
        Some("Breach")
    } else if name_lower.contains("liquid ") || name_lower.contains("distilled ") {
        Some("Delirium")
    } else if name_lower.contains("essence") {
        Some("Essence")
    } else if name_lower.contains("jawbone")
        || name_lower.contains("collarbone")
        || name_lower.contains("cranium")
        || name_lower.contains("vertebrae")
        || name_lower.contains(" rib")
        || name_lower.ends_with("'s gaze")
    {
        Some("Abyss")
    } else if name_lower.contains("verisium")
        || name_lower.contains("alloy")
        || name_lower.contains("starlit ore")
        || name_lower.contains("crest of ")
    {
        Some("Verisium")
    } else if name_lower.contains("expedition")
        || name_lower.contains(" flux")
        || name_lower.contains("'s saga")
        || name_lower.contains("emergent ")
        || name_lower.contains("carved ")
    {
        Some("Expedition")
    } else if name_lower.contains("vaal ")
        || name_lower.contains("architect's orb")
        || name_lower.contains("thesis")
        || name_lower.contains("orb of sacrifice")
    {
        Some("Vaal")
    } else if name_lower.contains("simulacrum")
        || name_lower.contains("reliquary key")
        || name_lower.contains("crisis fragment")
        || name_lower.contains("calamity fragment")
        || name_lower.contains("runic splinter")
        || name_lower.contains("triskelion")
        || name_lower.contains("invitation")
        || name_lower.ends_with(" fate")
    {
        Some("Fragment")
    } else if name_lower.starts_with("uncut ") {
        Some("Uncut Gem")
    } else if name_lower.starts_with("waystone") {
        Some("Waystone")
    } else if name_lower.contains(" orb")
        || name_lower.starts_with("orb of ")
        || name_lower.contains(" shard")
        || name_lower.contains("scroll of ")
        || name_lower.contains("whetstone")
        || name_lower.contains("scrap")
        || name_lower.contains("etcher")
        || name_lower.contains("bauble")
        || name_lower.contains("prism")
        || name_lower.contains("kalandra")
        || name_lower.contains("hinekora")
        || name_lower.contains("cryptic key")
    {
        Some("Currency")
    } else {
        None
    }
}

fn title_case_item_name(name_lower: &str) -> String {
    const MINOR: &[&str] = &["of", "the", "with", "in", "to", "and", "a", "an"];
    name_lower
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            if i > 0 && MINOR.contains(&word) {
                word.to_string()
            } else {
                let mut chars = word.chars();
                match chars.next() {
                    Some(c) => {
                        let mut s = c.to_uppercase().to_string();
                        s.push_str(chars.as_str());
                        s
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct CandidateCatalogItem {
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary: bool,
}

fn collect_candidate_catalog_items(
    prices: &Poe2PriceTable,
    tab_kind: &str,
) -> Vec<CandidateCatalogItem> {
    let primary = primary_categories_for_tab_kind(tab_kind);
    let secondary = secondary_categories_for_tab_kind(tab_kind);
    let matches_cats = |cat: &str| -> (bool, bool) {
        if primary.is_empty() {
            return (true, true);
        }
        let is_p = primary.iter().any(|c| c.eq_ignore_ascii_case(cat));
        let is_s = secondary.iter().any(|c| c.eq_ignore_ascii_case(cat));
        (is_p || is_s, is_p)
    };

    let mut out = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // 1. All live-priced PoE 2 items matching the target tab categories
    for entry in prices.by_name.values() {
        let (keep, is_primary) = matches_cats(&entry.category);
        if !keep {
            continue;
        }
        let icon_url = prices.icon_for(&entry.name).unwrap_or(&entry.icon).trim();
        if icon_url.is_empty() {
            continue;
        }
        let lc = entry.name.to_ascii_lowercase();
        if seen_names.insert(lc) {
            out.push(CandidateCatalogItem {
                name: entry.name.clone(),
                category: entry.category.clone(),
                icon: icon_url.to_string(),
                unit_exalted: entry.exalted_value,
                is_primary,
            });
        }
    }

    // 2. Unpriced official GGG trade2/data/static items (so icons not yet listed on poe.ninja still match!)
    if !prices.static_catalog.is_empty() {
        for item in &prices.static_catalog {
            let lc = item.name.to_ascii_lowercase();
            if seen_names.contains(&lc) {
                continue;
            }
            let (keep, is_primary) = matches_cats(&item.category);
            if !keep || item.icon.trim().is_empty() {
                continue;
            }
            seen_names.insert(lc);
            out.push(CandidateCatalogItem {
                name: item.name.clone(),
                category: item.category.clone(),
                icon: item.icon.clone(),
                unit_exalted: 0.0,
                is_primary,
            });
        }
    } else {
        // Fallback for caches written before `static_catalog` existed: use `icons_by_name`
        for (lc, icon_url) in &prices.icons_by_name {
            if seen_names.contains(lc) || icon_url.trim().is_empty() {
                continue;
            }
            let Some(cat) = infer_static_item_category(lc) else {
                continue;
            };
            let (keep, is_primary) = matches_cats(cat);
            if !keep {
                continue;
            }
            seen_names.insert(lc.clone());
            out.push(CandidateCatalogItem {
                name: title_case_item_name(lc),
                category: cat.to_string(),
                icon: icon_url.clone(),
                unit_exalted: 0.0,
                is_primary,
            });
        }
    }

    out.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.unit_exalted.total_cmp(&a.unit_exalted))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// Ensures high-resolution cached PoE 2 CDN icon files exist locally for both priced and static
/// candidate items before offline matching. Upgrades low-res cached icons to native 108x108 HD
/// icons when available; skipped when offline or already warm.
pub async fn warm_poe2_icons_for_tab_kind(
    client: &reqwest::Client,
    prices: &Poe2PriceTable,
    tab_kind: &str,
) {
    let dir = icons_cache_dir();
    let _ = tokio::fs::create_dir_all(&dir).await;

    // Single async directory snapshot replaces hundreds of synchronous `Path::exists()` syscalls.
    let mut existing_files: HashSet<OsString> = HashSet::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            existing_files.insert(entry.file_name());
        }
    }

    let candidates = collect_candidate_catalog_items(prices, tab_kind);
    let mut jobs: Vec<(String, String, bool, bool)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for item in candidates {
        let url = item.icon.trim();
        if url.is_empty() || (!url.starts_with("https://") && !url.starts_with("http://")) {
            continue;
        }
        let key = icon_cache_key(url);
        let has_hd = existing_files.contains(std::ffi::OsStr::new(&format!("{key}_hd.img")));
        let has_std = existing_files.contains(std::ffi::OsStr::new(&format!("{key}.img")));
        let has_nohd = existing_files.contains(std::ffi::OsStr::new(&format!("{key}.nohd")));
        if has_hd || (has_std && has_nohd) {
            continue;
        }
        if seen.insert(url.to_string()) {
            jobs.push((url.to_string(), key, has_std, has_nohd));
        }
        if jobs.len() >= 260 {
            break;
        }
    }

    if jobs.is_empty() {
        return;
    }

    let sem = Arc::new(Semaphore::new(14));
    let mut handles = Vec::with_capacity(jobs.len());
    for (url, key, has_std, has_nohd) in jobs {
        let permit = match sem.clone().acquire_owned().await {
            Ok(p) => p,
            Err(_) => break,
        };
        let c = client.clone();
        let d = dir.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let hd_path = d.join(format!("{key}_hd.img"));
            let std_path = d.join(format!("{key}.img"));
            let nohd_path = d.join(format!("{key}.nohd"));

            if !has_nohd {
                if let Some((hd_url, _)) = derive_native_hd_icon_url(&url) {
                    if let Ok(resp) = c
                        .get(&hd_url)
                        .timeout(std::time::Duration::from_secs(5))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes().await {
                                let raw = bytes.to_vec();
                                let hd_out = hd_path.clone();
                                let saved = tokio::task::spawn_blocking(move || {
                                    if image::load_from_memory(&raw).is_ok() {
                                        atomic_write_cache_bytes(&hd_out, &raw).is_ok()
                                    } else {
                                        false
                                    }
                                })
                                .await
                                .unwrap_or(false);
                                if saved {
                                    return;
                                }
                            }
                        } else if matches!(resp.status().as_u16(), 403 | 404 | 410) {
                            let _ = tokio::fs::write(&nohd_path, b"").await;
                        }
                    }
                } else {
                    let _ = tokio::fs::write(&nohd_path, b"").await;
                }
            }

            if has_std {
                return;
            }

            if let Ok(resp) = c
                .get(&url)
                .timeout(std::time::Duration::from_secs(6))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        let raw = bytes.to_vec();
                        let std_out = std_path.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if image::load_from_memory(&raw).is_ok() {
                                let _ = atomic_write_cache_bytes(&std_out, &raw);
                            }
                        })
                        .await;
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
}

/// Computes the inner stash crop box `(x0, y0, side, side)` when the image needs cropping,
/// returning `None` when the image is already a tight square stash canvas.
fn detect_poe2_stash_crop_rect(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return None;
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
        return Some((x0, y0, side, side));
    }

    // Detect crisp silver-gray inner stash frame borders inside Stash-window cutouts
    // (e.g. snips that include the top "STASH" header bar and/or right-hand tab list sidebar).
    if w >= 240 && h >= 240 {
        let wu = w as usize;
        let hu = h as usize;
        let raw = img.as_raw();
        let mut lum = Vec::with_capacity(wu * hu);
        for px in raw.as_chunks::<4>().0 {
            lum.push(0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32);
        }

        let ya = ((hu as f32 * 0.22).round() as usize).min(hu.saturating_sub(2));
        let yb = ((hu as f32 * 0.96).round() as usize).clamp(ya + 1, hu);
        let y_span = (yb - ya) as f32;

        // Row-major vertical edge accumulation (cache-friendly across wide cutouts)
        let mut v_hits = vec![0u32; wu];
        let x_end = wu.saturating_sub(2);
        for y in ya..yb {
            let row = &lum[y * wu..(y + 1) * wu];
            for x in 2..x_end {
                let adj_min = row[x - 2].min(row[x + 2]);
                if adj_min < 42.0 && (row[x] - adj_min) > 22.0 {
                    v_hits[x] += 1;
                }
            }
        }
        let inv_y_span = 1.0 / y_span;
        let v_scores: Vec<f32> = v_hits.iter().map(|&c| c as f32 * inv_y_span).collect();

        let lx_hi = ((wu as f32 * 0.15).round() as usize).clamp(4, wu.saturating_sub(2));
        let (mut left_x, mut left_s) = (2usize, -1.0_f32);
        for (x, &sc) in v_scores.iter().enumerate().take(lx_hi).skip(2) {
            if sc > left_s {
                left_s = sc;
                left_x = x;
            }
        }

        let rx_lo = ((wu as f32 * 0.55).round() as usize).clamp(lx_hi, wu.saturating_sub(2));
        let (mut right_x, mut right_s) = (rx_lo, -1.0_f32);
        for (x, &sc) in v_scores.iter().enumerate().take(wu - 2).skip(rx_lo) {
            if sc > right_s {
                right_s = sc;
                right_x = x;
            }
        }

        let side = right_x.saturating_sub(left_x);
        let min_side = (wu.min(hu) as f32 * 0.55).round() as usize;
        if left_s >= 0.45 && right_s >= 0.45 && side >= min_side && side <= hu {
            let est_y0 = hu.saturating_sub(side);
            let is_tight_crop = est_y0 <= (hu as f32 * 0.04).round() as usize
                && left_x <= (wu as f32 * 0.03).round() as usize
                && right_x >= (wu as f32 * 0.97).round() as usize;
            if !is_tight_crop && right_x > left_x + 24 {
                let y_lo = est_y0.saturating_sub((hu as f32 * 0.06).round() as usize).max(2);
                let y_hi = (est_y0 + (hu as f32 * 0.06).round() as usize).min(hu - 3);
                let xa = left_x + 10;
                let xb = right_x - 10;
                let x_span = (xb - xa) as f32;
                let (mut best_y, mut best_ys) = (est_y0, -1.0_f32);
                for y in y_lo..=y_hi {
                    let row_m2 = &lum[(y - 2) * wu..(y - 1) * wu];
                    let row_0 = &lum[y * wu..(y + 1) * wu];
                    let row_p2 = &lum[(y + 2) * wu..(y + 3) * wu];
                    let mut hits = 0u32;
                    for x in xa..xb {
                        let adj_min = row_m2[x].min(row_p2[x]);
                        if (row_0[x] - adj_min) > 22.0 {
                            hits += 1;
                        }
                    }
                    let sc = hits as f32 / x_span;
                    if sc > best_ys {
                        best_ys = sc;
                        best_y = y;
                    }
                }
                if best_ys >= 0.45 {
                    let side_u32 = (side as u32)
                        .min(w.saturating_sub(left_x as u32))
                        .min(h.saturating_sub(best_y as u32))
                        .max(1);
                    return Some((left_x as u32, best_y as u32, side_u32, side_u32));
                }
            }
        }
    }

    None
}

/// Crops the square PoE 2 stash canvas out of full-screen / ultrawide captures OR Stash-window
/// cutouts (including the top "STASH" banner and right tab list), while preserving tight inner-grid crops.
#[cfg(test)]
pub fn crop_poe2_stash_canvas(img: &RgbaImage) -> RgbaImage {
    if let Some((x0, y0, cw, ch)) = detect_poe2_stash_crop_rect(img) {
        image::imageops::crop_imm(img, x0, y0, cw, ch).to_image()
    } else {
        img.clone()
    }
}

fn crop_poe2_stash_canvas_owned(img: RgbaImage) -> RgbaImage {
    if let Some((x0, y0, cw, ch)) = detect_poe2_stash_crop_rect(&img) {
        image::imageops::crop_imm(&img, x0, y0, cw, ch).to_image()
    } else {
        img
    }
}

#[inline]
fn is_in_digit_mask(x: usize, y: usize) -> bool {
    // Top-left stack-count badge zone (~50% x 32% at 28x28) excluded from icon template correlation
    x < 14 && y < 9
}

#[inline]
fn rgb_to_opponent(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lum = (0.299 * r + 0.587 * g + 0.114 * b - 0.055).max(0.0);
    let rg = (r - g) * 1.6;
    let yb = (0.5 * (r + g) - b) * 1.4;
    [lum, rg, yb]
}

fn build_icon_descriptor_from_rgba(rgba: &RgbaImage) -> Option<CachedIconDesc> {
    let resized = image::imageops::resize(
        rgba,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::CatmullRom,
    );
    let raw = resized.as_raw();
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    let mut weight = [0.0_f32; TMPL_LEN];
    let mut valid_count = 0usize;
    let mut opaque_count = 0usize;

    for y in 0..TMPL_SZ {
        let row = y * TMPL_SZ;
        for x in 0..TMPL_SZ {
            let idx = row + x;
            let o = idx * 4;
            let p = [raw[o], raw[o + 1], raw[o + 2], raw[o + 3]];
            let a = p[3] as f32 * (1.0 / 255.0);
            // Composite onto authentic PoE 2 occupied-slot navy `(12, 20, 44)` so transparent margins align
            let inv_a = 1.0 - a;
            let r = (p[0] as f32 * a + 12.0 * inv_a) * (1.0 / 255.0);
            let g = (p[1] as f32 * a + 20.0 * inv_a) * (1.0 / 255.0);
            let b = (p[2] as f32 * a + 44.0 * inv_a) * (1.0 / 255.0);
            opp[idx] = rgb_to_opponent(r, g, b);
            lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
            weight[idx] = 0.22 + 0.78 * a;
            if !is_in_digit_mask(x, y) {
                valid_count += 1;
                if p[3] >= 36 {
                    opaque_count += 1;
                }
            }
        }
    }
    if opaque_count < 24 || valid_count < 64 {
        return None;
    }

    let mut grad_xy = [[0.0_f32; 2]; TMPL_LEN];
    for y in 1..(TMPL_SZ - 1) {
        let row = y * TMPL_SZ;
        for x in 1..(TMPL_SZ - 1) {
            let idx = row + x;
            let gx = (lum[idx + 1] - lum[idx - 1])
                + 0.5 * (lum[idx - TMPL_SZ + 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx + TMPL_SZ - 1]);
            let gy = (lum[idx + TMPL_SZ] - lum[idx - TMPL_SZ])
                + 0.5 * (lum[idx + TMPL_SZ - 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx - TMPL_SZ + 1]);
            grad_xy[idx] = [gx, gy];
        }
    }

    let mut w_opp_0 = [0.0_f32; VALID_PIXELS];
    let mut w_opp_1 = [0.0_f32; VALID_PIXELS];
    let mut w_opp_2 = [0.0_f32; VALID_PIXELS];
    let mut w_gx = [0.0_f32; VALID_PIXELS];
    let mut w_gy = [0.0_f32; VALID_PIXELS];
    let mut packed_w = [0.0_f32; VALID_PIXELS];
    let mut opp_sq = 0.0_f32;
    let mut grad_sq = 0.0_f32;
    let mut k = 0usize;

    for y in 0..TMPL_SZ {
        let row = y * TMPL_SZ;
        for x in 0..TMPL_SZ {
            if is_in_digit_mask(x, y) {
                continue;
            }
            let i = row + x;
            let w = weight[i];
            let o = opp[i];
            let g = grad_xy[i];
            w_opp_0[k] = w * o[0];
            w_opp_1[k] = w * o[1];
            w_opp_2[k] = w * o[2];
            w_gx[k] = w * g[0];
            w_gy[k] = w * g[1];
            packed_w[k] = w;
            opp_sq += w * (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]);
            grad_sq += w * (g[0] * g[0] + g[1] * g[1]);
            k += 1;
        }
    }

    Some(CachedIconDesc {
        w_opp_0,
        w_opp_1,
        w_opp_2,
        w_gx,
        w_gy,
        weight: packed_w,
        inv_opp_norm: 1.0 / opp_sq.sqrt().max(1e-5),
        inv_grad_norm: 1.0 / grad_sq.sqrt().max(1e-5),
    })
}

#[cfg(test)]
fn build_template_from_rgba(
    rgba: &RgbaImage,
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary_cat: bool,
) -> Option<IconTemplate> {
    let desc = Arc::new(build_icon_descriptor_from_rgba(rgba)?);
    Some(IconTemplate {
        name,
        category,
        icon,
        unit_exalted,
        is_primary_cat,
        desc,
    })
}

fn load_template_bank(
    prices: &Poe2PriceTable,
    tab_kind: &str,
    cache_dir: &Path,
) -> Vec<IconTemplate> {
    let candidates = collect_candidate_catalog_items(prices, tab_kind);
    let mut bank = Vec::with_capacity(candidates.len());

    for item in candidates {
        let key = icon_cache_key(&item.icon);
        let hd_path = cache_dir.join(format!("{key}_hd.img"));
        let std_path = cache_dir.join(format!("{key}.img"));
        let chosen = if let Ok(meta) = std::fs::metadata(&hd_path) {
            Some((hd_path, meta.len(), true))
        } else if let Ok(meta) = std::fs::metadata(&std_path) {
            Some((std_path, meta.len(), false))
        } else {
            None
        };
        let Some((path, file_len, is_hd)) = chosen else {
            continue;
        };

        let cached = {
            let guard = descriptor_cache().lock();
            guard.get(&key).and_then(|(len, hd, desc)| {
                (*len == file_len && *hd == is_hd).then(|| Arc::clone(desc))
            })
        };

        let desc = if let Some(hit) = cached {
            hit
        } else {
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            let Ok(dyn_img) = image::load_from_memory(&raw) else {
                continue;
            };
            let rgba = dyn_img.into_rgba8();
            let Some(built) = build_icon_descriptor_from_rgba(&rgba) else {
                continue;
            };
            let arc = Arc::new(built);
            let mut guard = descriptor_cache().lock();
            if guard.len() >= 2048 {
                guard.clear();
            }
            guard.insert(key, (file_len, is_hd, Arc::clone(&arc)));
            arc
        };

        bank.push(IconTemplate {
            name: item.name,
            category: item.category,
            icon: item.icon,
            unit_exalted: item.unit_exalted,
            is_primary_cat: item.is_primary,
            desc,
        });
    }
    bank
}

fn prepare_slot_patch(patch: &RgbaImage) -> PreparedPatch {
    let resized = image::imageops::resize(
        patch,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::CatmullRom,
    );
    let raw = resized.as_raw();
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    for (idx, px) in raw.as_chunks::<4>().0.iter().take(TMPL_LEN).enumerate() {
        let r = px[0] as f32 * (1.0 / 255.0);
        let g = px[1] as f32 * (1.0 / 255.0);
        let b = px[2] as f32 * (1.0 / 255.0);
        opp[idx] = rgb_to_opponent(r, g, b);
        lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
    }
    let mut grad_xy = [[0.0_f32; 2]; TMPL_LEN];
    for y in 1..(TMPL_SZ - 1) {
        let row = y * TMPL_SZ;
        for x in 1..(TMPL_SZ - 1) {
            let idx = row + x;
            let gx = (lum[idx + 1] - lum[idx - 1])
                + 0.5 * (lum[idx - TMPL_SZ + 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx + TMPL_SZ - 1]);
            let gy = (lum[idx + TMPL_SZ] - lum[idx - TMPL_SZ])
                + 0.5 * (lum[idx + TMPL_SZ - 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx - TMPL_SZ + 1]);
            grad_xy[idx] = [gx, gy];
        }
    }

    let build_plane = |(dx, dy): (i32, i32)| -> ShiftedPatchPlane {
        let mut opp_0 = [0.0_f32; VALID_PIXELS];
        let mut opp_1 = [0.0_f32; VALID_PIXELS];
        let mut opp_2 = [0.0_f32; VALID_PIXELS];
        let mut opp_sq = [0.0_f32; VALID_PIXELS];
        let mut gx = [0.0_f32; VALID_PIXELS];
        let mut gy = [0.0_f32; VALID_PIXELS];
        let mut grad_sq = [0.0_f32; VALID_PIXELS];
        let mut k = 0usize;
        for y in 0..TMPL_SZ {
            let sy = (y as i32 + dy).clamp(0, (TMPL_SZ - 1) as i32) as usize;
            let s_row = sy * TMPL_SZ;
            for x in 0..TMPL_SZ {
                if is_in_digit_mask(x, y) {
                    continue;
                }
                let sx = (x as i32 + dx).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                let si = s_row + sx;
                let po = opp[si];
                let pg = grad_xy[si];
                opp_0[k] = po[0];
                opp_1[k] = po[1];
                opp_2[k] = po[2];
                opp_sq[k] = po[0] * po[0] + po[1] * po[1] + po[2] * po[2];
                gx[k] = pg[0];
                gy[k] = pg[1];
                grad_sq[k] = pg[0] * pg[0] + pg[1] * pg[1];
                k += 1;
            }
        }
        ShiftedPatchPlane {
            opp_0,
            opp_1,
            opp_2,
            opp_sq,
            gx,
            gy,
            grad_sq,
        }
    };

    PreparedPatch {
        shifts: [
            build_plane(SHIFT_OFFSETS[0]),
            build_plane(SHIFT_OFFSETS[1]),
            build_plane(SHIFT_OFFSETS[2]),
            build_plane(SHIFT_OFFSETS[3]),
            build_plane(SHIFT_OFFSETS[4]),
        ],
    }
}

#[inline]
fn score_template_shift(d: &CachedIconDesc, p: &ShiftedPatchPlane) -> f32 {
    let mut opp_dot = 0.0_f32;
    let mut p_opp_sq = 0.0_f32;
    let mut g_dot = 0.0_f32;
    let mut pg_sq = 0.0_f32;
    for k in 0..VALID_PIXELS {
        opp_dot +=
            d.w_opp_0[k] * p.opp_0[k] + d.w_opp_1[k] * p.opp_1[k] + d.w_opp_2[k] * p.opp_2[k];
        p_opp_sq += d.weight[k] * p.opp_sq[k];
        g_dot += d.w_gx[k] * p.gx[k] + d.w_gy[k] * p.gy[k];
        pg_sq += d.weight[k] * p.grad_sq[k];
    }
    let opp_cos = opp_dot * d.inv_opp_norm / p_opp_sq.sqrt().max(1e-5);
    let grad_cos = g_dot * d.inv_grad_norm / pg_sq.sqrt().max(1e-5);
    0.62 * opp_cos + 0.38 * grad_cos
}

#[cfg(test)]
fn score_template_against_prepared(tmpl: &IconTemplate, prepared: &PreparedPatch) -> f32 {
    let mut best = -1.0_f32;
    for plane in &prepared.shifts {
        let sc = score_template_shift(&tmpl.desc, plane);
        if sc > best {
            best = sc;
        }
    }
    best
}

/// Two-stage coarse-to-fine template matcher: evaluates `(0, 0)` alignment across the full bank
/// first, then runs the `+-1px` 4-neighbor refinement strictly on the top 24 candidates.
fn match_best_template<'a>(
    templates: &'a [IconTemplate],
    prepared: &PreparedPatch,
    primary_bonus: f32,
) -> Option<(&'a IconTemplate, f32)> {
    if templates.is_empty() {
        return None;
    }
    let center = &prepared.shifts[0];
    let mut coarse: Vec<(f32, usize)> = Vec::with_capacity(templates.len());
    for (idx, tmpl) in templates.iter().enumerate() {
        let bonus = if tmpl.is_primary_cat {
            primary_bonus
        } else {
            0.0
        };
        let sc0 = score_template_shift(&tmpl.desc, center) + bonus;
        coarse.push((sc0, idx));
    }

    const REFINE_TOP_K: usize = 24;
    let top_n = coarse.len().min(REFINE_TOP_K);
    if coarse.len() > REFINE_TOP_K {
        coarse.select_nth_unstable_by(REFINE_TOP_K - 1, |a, b| b.0.total_cmp(&a.0));
    }

    let mut best: Option<(&'a IconTemplate, f32)> = None;
    for &(sc0, idx) in coarse.iter().take(top_n) {
        let tmpl = &templates[idx];
        let bonus = if tmpl.is_primary_cat {
            primary_bonus
        } else {
            0.0
        };
        let mut best_sc = sc0;
        for plane in &prepared.shifts[1..] {
            let sc = score_template_shift(&tmpl.desc, plane) + bonus;
            if sc > best_sc {
                best_sc = sc;
            }
        }
        if best.is_none_or(|(_, bsc)| best_sc > bsc) {
            best = Some((tmpl, best_sc));
        }
    }
    best
}

/// Detects occupied 1x1 PoE 2 specialty stash slots using integer 2D integral images over deep-navy
/// occupied-slot interiors (`r < 36, g < 44, b in 24..=96, b - r >= 12, b - g >= 8`),
/// top-left white Fontin stack ink, and dark/bronze border ring suppression + NMS.
/// Avoids merging adjacent touching slots (e.g. 3-column Runes grids) and returns 0 boxes on empty tabs.
fn detect_specialty_navy_slots(canvas: &RgbaImage, tab_kind: &str) -> Vec<(u32, u32, u32, u32)> {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    let s = ((w as f32 * 0.0858).round() as usize).max(16);
    if w <= s + 6 || h <= s + 6 {
        return Vec::new();
    }

    let stride = w + 1;
    let mut ii_navy = vec![0u32; (h + 1) * stride];
    let mut ii_white = vec![0u32; (h + 1) * stride];
    let mut ii_bright = vec![0u32; (h + 1) * stride];
    let raw = canvas.as_raw();

    for y in 0..h {
        let mut r_navy = 0u32;
        let mut r_white = 0u32;
        let mut r_bright = 0u32;
        let prev_row = y * stride;
        let cur_row = (y + 1) * stride;
        let px_row = &raw[y * w * 4..(y + 1) * w * 4];
        for (x, p) in px_row.as_chunks::<4>().0.iter().enumerate() {
            let r = p[0];
            let g = p[1];
            let b = p[2];
            let vmax = r.max(g).max(b);
            let vmin = r.min(g).min(b);
            if r < 36
                && g < 44
                && (24..=96).contains(&b)
                && (b as i32 - r as i32) >= 12
                && (b as i32 - g as i32) >= 8
            {
                r_navy += 1;
            }
            if vmax >= 175 && u32::from(vmax - vmin) * 100 <= u32::from(vmax) * 34 {
                r_white += 1;
            }
            if vmax > 110 {
                r_bright += 1;
            }
            ii_navy[cur_row + x + 1] = ii_navy[prev_row + x + 1] + r_navy;
            ii_white[cur_row + x + 1] = ii_white[prev_row + x + 1] + r_white;
            ii_bright[cur_row + x + 1] = ii_bright[prev_row + x + 1] + r_bright;
        }
    }

    let box_sum = |ii: &[u32], x0: usize, y0: usize, x1: usize, y1: usize| -> f32 {
        let xa = x0.min(w);
        let xb = x1.min(w);
        let ya = y0.min(h);
        let yb = y1.min(h);
        if xb <= xa || yb <= ya {
            return 0.0;
        }
        (ii[yb * stride + xb] + ii[ya * stride + xa]
            - ii[ya * stride + xb]
            - ii[yb * stride + xa]) as f32
    };

    let pad = ((s as f32 * 0.06).round() as usize).max(2);
    let top_cut_frac = match tab_kind.trim() {
        "Socketables" | "Augment" | "Breach" | "Fragment" => 0.115_f32,
        _ => 0.015_f32,
    };
    let top_cut = ((h as f32 * top_cut_frac).round() as usize).max(2);
    let bot_cut = h.saturating_sub(s + 2);
    let right_cut = w.saturating_sub(s + 2);
    if bot_cut <= top_cut || right_cut <= 2 {
        return Vec::new();
    }

    let area = ((s - 2) * (s - 2)) as f32;
    let tl_h = ((s as f32 * 0.38).round() as usize).max(6);
    let tl_w = ((s as f32 * 0.68).round() as usize).max(8);
    let step = (s / 24).max(2);

    let mut cands: Vec<(f32, usize, usize)> = Vec::new();
    let mut y = top_cut;
    while y < bot_cut {
        let mut x = 2usize;
        while x < right_cut {
            let inner = box_sum(&ii_navy, x + 1, y + 1, x + s - 1, y + s - 1);
            let navy_frac = inner / area;
            if navy_frac >= 0.14 {
                let outer = box_sum(
                    &ii_navy,
                    x.saturating_sub(pad),
                    y.saturating_sub(pad),
                    (x + s + pad).min(w),
                    (y + s + pad).min(h),
                );
                let full = box_sum(&ii_navy, x, y, x + s, y + s);
                let ring = (outer - full).max(0.0);
                if ring <= inner * 0.30 {
                    let tlw = box_sum(&ii_white, x + 1, y + 1, x + tl_w, y + tl_h);
                    let br_frac = box_sum(&ii_bright, x + 1, y + 1, x + s - 1, y + s - 1) / area;
                    if (tlw >= 4.0 && br_frac >= 0.03) || (navy_frac >= 0.28 && br_frac >= 0.15) {
                        let sc = inner - 3.2 * ring + tlw.min(25.0) * 8.0;
                        cands.push((sc, x, y));
                    }
                }
            }
            x += step;
        }
        y += step;
    }

    cands.sort_by(|a, b| b.0.total_cmp(&a.0));

    let min_dist = (s as f32 * 0.85).round() as isize;
    let refine_rad = step as isize;
    let mut picked: Vec<(u32, u32, u32, u32)> = Vec::new();
    for (sc, cx, cy) in cands {
        if picked.iter().any(|&(px, py, _, _)| {
            (cx as isize - px as isize).abs() < min_dist
                && (cy as isize - py as isize).abs() < min_dist
        }) {
            continue;
        }

        // Local 1px refinement around the coarse NMS peak
        let mut best_sc = sc;
        let mut bx = cx;
        let mut by = cy;
        for dy in -refine_rad..=refine_rad {
            let ny = cy as isize + dy;
            if ny < top_cut as isize || ny as usize + s + 2 >= h {
                continue;
            }
            let ny = ny as usize;
            for dx in -refine_rad..=refine_rad {
                let nx = cx as isize + dx;
                if nx < 2 || nx as usize + s + 2 >= w {
                    continue;
                }
                let nx = nx as usize;
                let inn = box_sum(&ii_navy, nx + 1, ny + 1, nx + s - 1, ny + s - 1);
                let out = box_sum(
                    &ii_navy,
                    nx.saturating_sub(pad),
                    ny.saturating_sub(pad),
                    (nx + s + pad).min(w),
                    (ny + s + pad).min(h),
                );
                let rng = (out - box_sum(&ii_navy, nx, ny, nx + s, ny + s)).max(0.0);
                let tlw = box_sum(&ii_white, nx + 1, ny + 1, nx + tl_w, y_tl_end(ny, tl_h));
                let s2 = inn - 3.2 * rng + tlw.min(25.0) * 8.0;
                if s2 > best_sc {
                    best_sc = s2;
                    bx = nx;
                    by = ny;
                }
            }
        }

        let inn = box_sum(&ii_navy, bx + 1, by + 1, bx + s - 1, by + s - 1);
        let out = box_sum(
            &ii_navy,
            bx.saturating_sub(pad),
            by.saturating_sub(pad),
            (bx + s + pad).min(w),
            (by + s + pad).min(h),
        );
        let rng = (out - box_sum(&ii_navy, bx, by, bx + s, by + s)).max(0.0);
        let tlw = box_sum(&ii_white, bx + 1, by + 1, bx + tl_w, by + tl_h);
        let br_v = box_sum(&ii_bright, bx + 1, by + 1, bx + s - 1, by + s - 1);
        let passes_occ =
            (inn / area >= 0.14 && tlw >= 4.0) || (inn / area >= 0.28 && br_v / area >= 0.15);
        let overlaps_existing = picked.iter().any(|&(px, py, _, _)| {
            (bx as isize - px as isize).abs() < min_dist
                && (by as isize - py as isize).abs() < min_dist
        });
        if rng <= inn * 0.30 && passes_occ && !overlaps_existing {
            picked.push((bx as u32, by as u32, (bx + s) as u32, (by + s) as u32));
        }
    }

    // Sort cleanly top-to-bottom, left-to-right (row-major)
    let row_bin = (s as f32 * 0.65).max(8.0);
    picked.sort_by(|a, b| {
        let ra = ((a.1 + a.3) as f32 * 0.5 / row_bin).round() as i32;
        let rb = ((b.1 + b.3) as f32 * 0.5 / row_bin).round() as i32;
        ra.cmp(&rb).then_with(|| a.0.cmp(&b.0))
    });
    picked
}

#[inline]
fn y_tl_end(y: usize, tl_h: usize) -> usize {
    y + tl_h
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

    // 2. High-res PoE 2 specialty tabs: exact 2D integral-image deep-navy slot detection
    if w >= 180 && h >= 180 {
        return detect_specialty_navy_slots(canvas, tab_kind);
    }

    // 3. Low-resolution fallback (< 180px): morphological connected-component detection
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

fn normalized_fontin_templates() -> &'static [(f32, [f32; 96]); 10] {
    static NORM: OnceLock<[(f32, [f32; 96]); 10]> = OnceLock::new();
    NORM.get_or_init(|| {
        let mut out = [(0.0_f32, [0.0_f32; 96]); 10];
        for (idx, &(t_asp, ref tmpl)) in FONTIN_8X12_TEMPLATES.iter().enumerate() {
            let mut t_sum = 0.0_f32;
            for &b in tmpl {
                t_sum += b as f32 * (1.0 / 255.0);
            }
            let t_mean = t_sum * (1.0 / 96.0);
            let mut unit = [0.0_f32; 96];
            let mut t_sq = 0.0_f32;
            for i in 0..96 {
                let tv = tmpl[i] as f32 * (1.0 / 255.0) - t_mean;
                unit[i] = tv;
                t_sq += tv * tv;
            }
            let inv_t_norm = 1.0 / t_sq.sqrt().max(1e-5);
            for v in &mut unit {
                *v *= inv_t_norm;
            }
            out[idx] = (t_asp, unit);
        }
        out
    })
}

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

    let templates = normalized_fontin_templates();
    let score_grid = |grid: &[f32; 96]| -> (u32, f32) {
        let mut best_sc = f32::NEG_INFINITY;
        let mut best_d = 0u32;
        for dy in -1i32..=1 {
            let mut gs = [0.0_f32; 96];
            let mut g_sum = 0.0_f32;
            for ty in 0..12usize {
                let sy = ty as i32 - dy;
                if (0..12).contains(&sy) {
                    let src_off = sy as usize * 8;
                    let dst_off = ty * 8;
                    for tx in 0..8usize {
                        let v = grid[src_off + tx];
                        gs[dst_off + tx] = v;
                        g_sum += v;
                    }
                }
            }
            let g_mean = g_sum * (1.0 / 96.0);
            let mut g_sq = 0.0_f32;
            for v in &mut gs {
                let d = *v - g_mean;
                *v = d;
                g_sq += d * d;
            }
            let inv_g_norm = 1.0 / g_sq.sqrt().max(1e-5);
            for v in &mut gs {
                *v *= inv_g_norm;
            }
            let dy_pen = dy.unsigned_abs() as f32 * 0.02;

            for (digit_idx, &(t_asp, ref t_unit)) in templates.iter().enumerate() {
                let mut ncc = 0.0_f32;
                for i in 0..96 {
                    ncc += gs[i] * t_unit[i];
                }
                let sc = ncc - (asp - t_asp).abs() * 0.25 - dy_pen;
                if sc > best_sc {
                    best_sc = sc;
                    best_d = digit_idx as u32;
                }
            }
        }
        (best_d, best_sc)
    };

    let (mut best_d, mut best_sc) = score_grid(&g);

    // Thin 1px Fontin strokes (e.g. 1440p/4K captures downscaled to ~1024px) have lower fill density
    // than native 1080p bold strokes; gently thicken thin glyphs horizontally and take the cleaner match.
    let raw_mean = g.iter().sum::<f32>() / 96.0;
    if raw_mean < 0.29 {
        let mut g_thick = [0.0_f32; 96];
        for ty in 0..12usize {
            let row = ty * 8;
            for tx in 0..8usize {
                let mut v = g[row + tx];
                if tx > 0 {
                    v = v.max(g[row + tx - 1] * 0.58);
                }
                if tx + 1 < 8 {
                    v = v.max(g[row + tx + 1] * 0.58);
                }
                g_thick[row + tx] = v;
            }
        }
        let (td, tsc) = score_grid(&g_thick);
        if tsc - 0.03 > best_sc {
            best_d = td;
            best_sc = tsc - 0.03;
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

    // Slice `ink` and `core` directly without copying band buffers
    let band = &ink[ty0 * rw..(ty1 + 1) * rw];
    let core_b = &core[ty0 * rw..(ty1 + 1) * rw];
    let mut col_sum = vec![0.0_f32; bw];
    let mut col_max = vec![0.0_f32; bw];
    for y in 0..bh {
        let row = &band[y * bw..(y + 1) * bw];
        for x in 0..bw {
            let v = row[x];
            col_sum[x] += v;
            if v > col_max[x] {
                col_max[x] = v;
            }
        }
    }

    let max_gap = ((bh as f32 * 0.34).round() as usize).max(2);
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
            if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, a, b) {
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
                    if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, cur, b) {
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
                        if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, sx, ex) {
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
    let full_rgba = dyn_img.into_rgba8();
    let canvas = crop_poe2_stash_canvas_owned(full_rgba);
    let cw = canvas.width().max(1);
    let ch = canvas.height().max(1);

    let cache_dir = icons_cache_dir();
    let mut templates_opt: Option<Vec<IconTemplate>> = None;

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

        // Bottom 14 generic 2x7 slots: lazily load template bank ONLY if at least one generic slot is occupied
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
            let templates =
                templates_opt.get_or_insert_with(|| load_template_bank(prices, tab_kind, &cache_dir));
            let prepared = prepare_slot_patch(&patch);
            if let Some((tmpl, raw_score)) = match_best_template(templates, &prepared, 0.0) {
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
        if !boxes.is_empty() {
            let templates =
                templates_opt.get_or_insert_with(|| load_template_bank(prices, tab_kind, &cache_dir));
            for &(x0, y0, x1, y1) in &boxes {
                let bw = x1.saturating_sub(x0).max(1);
                let bh = y1.saturating_sub(y0).max(1);
                let slot_patch = image::imageops::crop_imm(&canvas, x0, y0, bw, bh).to_image();

                // Read top-left stack count
                let (qty, qty_uncertain) = read_slot_stack_count(&slot_patch);

                // Match inner artwork against cached PoE 2 icon templates
                let prepared = prepare_slot_patch(&slot_patch);
                let best_match = match_best_template(templates, &prepared, 0.06);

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
    }

    let template_count = templates_opt.as_ref().map_or(0, Vec::len);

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
        template_count,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Opens the desktop's native file picker without linking any GTK/Win32 GUI library dynamically.
pub fn pick_screenshot_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        match std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select PoE 2 Stash Screenshot",
                "--file-filter=Image files | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
        {
            Ok(out) => {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
                // User dismissed `zenity` (exit code 1): do not open a second `kdialog` picker.
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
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
        use std::sync::atomic::{AtomicU64, Ordering};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        static CLIP_SEQ: AtomicU64 = AtomicU64::new(1);
        struct TempFileGuard(PathBuf);
        impl Drop for TempFileGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let tmp = std::env::temp_dir().join(format!(
            "poe-wealth-clip-{}-{}.png",
            std::process::id(),
            CLIP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _guard = TempFileGuard(tmp.clone());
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
            if let Ok(b) = std::fs::read(&tmp) {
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
    use crate::poe2_pricing::Poe2PriceEntry;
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

        let prepared = prepare_slot_patch(&patch);
        let s_gold = score_template_against_prepared(&t_gold, &prepared);
        let s_cyan = score_template_against_prepared(&t_cyan, &prepared);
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

    #[test]
    fn crops_stash_header_sidebar_cutout_and_detects_adjacent_navy_specialty_slots() {
        // 1. Synthesize a 1024x877 Stash window + header + right sidebar cutout with silver frame
        let mut cutout = RgbaImage::from_pixel(1024, 877, image::Rgba([16, 15, 14, 255]));
        // Draw crisp silver-gray frame borders around (17, 144) .. (750, 876) => 733x733 square
        let border = image::Rgba([165, 160, 150, 255]);
        for y in 144..877u32 {
            cutout.put_pixel(17, y, border);
            cutout.put_pixel(750, y, border);
        }
        for x in 17..=750u32 {
            cutout.put_pixel(x, 144, border);
            cutout.put_pixel(x, 876, border);
        }
        let cropped = crop_poe2_stash_canvas(&cutout);
        assert_eq!(cropped.width(), cropped.height());
        assert!(
            (cropped.width() as i32 - 733).abs() <= 4,
            "Expected ~733x733 inner stash canvas, got {}x{}",
            cropped.width(),
            cropped.height()
        );

        // 2. Empty specialty tab yields zero occupied boxes
        let empty = RgbaImage::from_pixel(733, 733, image::Rgba([22, 22, 24, 255]));
        assert!(detect_occupied_slot_boxes(&empty, "Fragment").is_empty());

        // 3. Two adjacent occupied deep-navy specialty slots (separated by thin 6px bronze border)
        // must be detected as 2 distinct slots without merging.
        let mut tab = RgbaImage::from_pixel(733, 733, image::Rgba([22, 22, 24, 255]));
        for &(sx, sy, label) in &[(40u32, 160u32, "3"), (110u32, 160u32, "17")] {
            for y in sy..(sy + 63) {
                for x in sx..(sx + 63) {
                    tab.put_pixel(x, y, image::Rgba([12, 20, 48, 255]));
                }
            }
            for y in (sy + 18)..(sy + 48) {
                for x in (sx + 18)..(sx + 48) {
                    tab.put_pixel(x, y, image::Rgba([70, 165, 240, 255]));
                }
            }
            paint_fontin_digits_into(&mut tab, sx + 4, sy + 5, label, 11);
        }
        let detected = detect_occupied_slot_boxes(&tab, "Socketables");
        assert_eq!(
            detected.len(),
            2,
            "Adjacent deep-navy specialty slots must not merge; got {detected:?}"
        );
    }
}
