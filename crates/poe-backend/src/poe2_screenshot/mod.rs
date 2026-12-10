mod ocr;
mod platform_io;
mod slots;
mod templates;

use anyhow::{Context, Result};
#[cfg(test)]
use image::RgbaImage;

use crate::config::icons_cache_dir;
use crate::poe2_pricing::Poe2PriceTable;

pub use ocr::read_slot_stack_count;
pub use platform_io::{
    capture_screen_area_screenshot, default_screenshots_dir, pick_screenshot_file_dialog,
    read_clipboard_image_bytes, CapturedScreenshot,
};
pub use templates::warm_poe2_icons_for_tab_kind;

#[cfg(test)]
use ocr::FONTIN_8X12_TEMPLATES;
#[cfg(test)]
pub use slots::crop_poe2_stash_canvas;
use slots::{
    align_poe2_currency_grid, crop_poe2_stash_canvas_owned, detect_occupied_slot_boxes,
    is_currency_slot_occupied, POE2_CURRENCY_DEDICATED_SLOTS, POE2_CURRENCY_GENERIC_SLOTS,
    POE2_CURRENCY_SLOT_SIZE,
};
use templates::{
    load_template_bank, match_best_template, prepare_slot_patch, primary_categories_for_tab_kind,
    score_template_against_prepared, IconTemplate,
};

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
    pub preview_rgba: Vec<u8>,
    pub preview_size: [usize; 2],
    pub slots: Vec<ParsedScreenshotSlot>,
    pub detected_slot_count: usize,
    pub template_count: usize,
    pub elapsed_ms: u64,
    /// Non-empty when the screenshot failed layout alignment or visual verification standards
    /// (in which case auto-matched slots are rejected so misaligned items are never applied).
    pub quality_warning: Option<String>,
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
    let mut quality_warning: Option<String> = None;

    let currency_slot_bounds = |sx: f32, sy: f32, dx: f32, dy: f32| -> Option<(u32, u32, u32, u32)> {
        let x0 = ((sx + dx) * cw as f32).round().max(0.0) as u32;
        let y0 = ((sy + dy) * ch as f32).round().max(0.0) as u32;
        let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * cw as f32)
            .round()
            .min(cw as f32) as u32;
        let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * ch as f32)
            .round()
            .min(ch as f32) as u32;
        (x1 > x0 + 6 && y1 > y0 + 6).then_some((x0, y0, x1, y1))
    };

    if tab_kind.eq_ignore_ascii_case("Currency") && cw >= 120 && ch >= 120 {
        // Exact 51-slot aligned Currency Tab parser (37 fixed dedicated slots + 14 generic 2x7 slots)
        let align = align_poe2_currency_grid(&canvas);
        let (dx, dy) = (align.dx, align.dy);

        if align.fit_fraction < 0.75 || align.mean_contrast < 0.40 {
            detected_slot_count = 0;
            quality_warning = Some(
                "The screenshot was imported, but it does not match the \"Currency\" tab layout (grid misaligned or wrong tab type). Make sure you selected the matching tab layout and imported the correct tab screenshot."
                    .to_string(),
            );
        } else {
            let mut occupied_count = 0usize;
            let mut dedicated_patches: Vec<(&'static str, image::RgbaImage)> = Vec::new();

            for &(item_name, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
                let Some((x0, y0, x1, y1)) = currency_slot_bounds(sx, sy, dx, dy) else {
                    continue;
                };
                let patch =
                    image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
                if !is_currency_slot_occupied(&patch) {
                    continue;
                }
                occupied_count += 1;
                let (qty, qty_uncertain) = read_slot_stack_count(&patch);
                dedicated_patches.push((item_name, patch));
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

            // Visually verify occupied dedicated Currency slots against cached Currency icons when available
            if !dedicated_patches.is_empty() {
                let templates = templates_opt
                    .get_or_insert_with(|| load_template_bank(prices, tab_kind, &cache_dir));
                if !templates.is_empty() {
                    let mut icon_scores: Vec<f32> = Vec::with_capacity(dedicated_patches.len());
                    for (item_name, patch) in &dedicated_patches {
                        if let Some(tmpl) = templates
                            .iter()
                            .find(|t| t.name.eq_ignore_ascii_case(item_name))
                        {
                            let prepared = prepare_slot_patch(patch);
                            icon_scores.push(score_template_against_prepared(tmpl, &prepared));
                        }
                    }
                    if !icon_scores.is_empty() {
                        let avg_ic =
                            icon_scores.iter().sum::<f32>() / icon_scores.len() as f32;
                        let strong_ic = icon_scores.iter().filter(|&&s| s >= 0.45).count();
                        if avg_ic < 0.52 || strong_ic * 2 < icon_scores.len() {
                            slots.clear();
                            quality_warning = Some(
                                "The screenshot was imported, but its icons did not match the \"Currency\" tab layout (misaligned grid or wrong tab type). Make sure you selected the matching tab layout and imported the correct tab screenshot."
                                    .to_string(),
                            );
                        }
                    }
                }
            }

            // Bottom 14 generic 2x7 slots: only scan if Currency layout passed verification
            if quality_warning.is_none() {
                for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
                    let Some((x0, y0, x1, y1)) = currency_slot_bounds(sx, sy, dx, dy) else {
                        continue;
                    };
                    let patch =
                        image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
                    if !is_currency_slot_occupied(&patch) {
                        continue;
                    }
                    occupied_count += 1;
                    let (qty, qty_uncertain) = read_slot_stack_count(&patch);
                    let templates = templates_opt
                        .get_or_insert_with(|| load_template_bank(prices, tab_kind, &cache_dir));
                    let prepared = prepare_slot_patch(&patch);
                    if let Some((tmpl, raw_score)) = match_best_template(templates, &prepared, 0.0)
                    {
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
            }
            detected_slot_count = occupied_count;
        }
    } else {
        // Cross-tab guard: catch a Currency tab screenshot accidentally scanned under another layout
        let looks_like_currency = !tab_kind.eq_ignore_ascii_case("Auto")
            && !tab_kind.eq_ignore_ascii_case("Currency")
            && cw >= 120
            && ch >= 120
            && {
                let ca = align_poe2_currency_grid(&canvas);
                ca.fit_fraction >= 0.84 && ca.mean_contrast >= 0.55
            };

        if looks_like_currency {
            detected_slot_count = 0;
            quality_warning = Some(format!(
                "The screenshot was imported, but it looks like a \"Currency\" tab rather than the \"{tab_kind}\" layout. Change this tab's layout to Currency or import a matching \"{tab_kind}\" screenshot."
            ));
        } else {
            let boxes = detect_occupied_slot_boxes(&canvas, tab_kind);
            detected_slot_count = boxes.len();
            if !boxes.is_empty() {
                let templates = templates_opt
                    .get_or_insert_with(|| load_template_bank(prices, tab_kind, &cache_dir));
                let has_primary_filter = !primary_categories_for_tab_kind(tab_kind).is_empty();
                let mut raw_scores: Vec<f32> = Vec::with_capacity(boxes.len());
                let mut primary_matches = 0usize;

                for &(x0, y0, x1, y1) in &boxes {
                    let bw = x1.saturating_sub(x0).max(1);
                    let bh = y1.saturating_sub(y0).max(1);
                    let slot_patch =
                        image::imageops::crop_imm(&canvas, x0, y0, bw, bh).to_image();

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

                    if let Some((tmpl, boosted_score)) = best_match {
                        let conf = boosted_score.clamp(0.0, 1.0);
                        if conf >= 0.34 {
                            let unbiased = if tmpl.is_primary_cat {
                                (boosted_score - 0.06).clamp(0.0, 1.0)
                            } else {
                                conf
                            };
                            raw_scores.push(unbiased);
                            if tmpl.is_primary_cat {
                                primary_matches += 1;
                            }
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

                // Quality gate: reject misaligned grids or mismatched specialty tab scans
                if !templates.is_empty() {
                    let failed_match_rate = slots.is_empty()
                        || (detected_slot_count >= 3 && slots.len() * 2 < detected_slot_count);
                    let failed_confidence = if raw_scores.is_empty() {
                        true
                    } else {
                        raw_scores.sort_by(|a, b| a.total_cmp(b));
                        let median_raw = raw_scores[raw_scores.len() / 2];
                        let mean_raw =
                            raw_scores.iter().sum::<f32>() / raw_scores.len() as f32;
                        median_raw < 0.65 || mean_raw < 0.63
                    };
                    let failed_primary_cat = has_primary_filter
                        && !slots.is_empty()
                        && primary_matches * 2 < slots.len();

                    if failed_match_rate || failed_confidence || failed_primary_cat {
                        slots.clear();
                        quality_warning = Some(format!(
                            "The screenshot was imported, but scan quality did not meet the verification standard for the \"{tab_kind}\" layout (misaligned grid or wrong tab type). Make sure you selected the right tab layout and imported the matching tab screenshot."
                        ));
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
    let preview_img = image::imageops::resize(
        &canvas,
        prev_w,
        prev_h,
        image::imageops::FilterType::Triangle,
    );

    Ok(ScreenshotParseResult {
        tab_id: tab_id.to_string(),
        tab_kind: tab_kind.to_string(),
        source_label: source_label.to_string(),
        preview_rgba: preview_img.into_raw(),
        preview_size: [prev_w as usize, prev_h as usize],
        slots,
        detected_slot_count,
        template_count,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        quality_warning,
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use super::templates::build_template_from_rgba;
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

    #[test]
    fn rejects_mismatched_currency_and_non_currency_layouts_with_quality_warning() {
        let prices = Poe2PriceTable {
            divine_exalted: 250.0,
            ..Default::default()
        };

        // 1. A non-Currency specialty layout (flat dark canvas with a few arbitrary navy boxes)
        // scanned under "Currency" fails the 51-slot Currency grid alignment check and rejects items.
        let mut wrong_tab = RgbaImage::from_pixel(600, 600, image::Rgba([24, 24, 28, 255]));
        for &(bx, by) in &[(40u32, 160u32), (120u32, 160u32), (200u32, 160u32)] {
            for y in by..(by + 54) {
                for x in bx..(bx + 54) {
                    wrong_tab.put_pixel(x, y, image::Rgba([14, 22, 52, 255]));
                }
            }
            for y in (by + 14)..(by + 40) {
                for x in (bx + 14)..(bx + 40) {
                    wrong_tab.put_pixel(x, y, image::Rgba([80, 175, 245, 255]));
                }
            }
        }
        let mut wrong_png = Vec::new();
        image::DynamicImage::ImageRgba8(wrong_tab)
            .write_to(&mut std::io::Cursor::new(&mut wrong_png), image::ImageFormat::Png)
            .expect("encode non-currency canvas");

        let res_wrong_curr = parse_poe2_stash_screenshot_bytes(
            &wrong_png,
            "curr-1",
            "Currency",
            "wrong_tab.png",
            &prices,
        )
        .expect("parse mismatched currency");
        assert!(
            res_wrong_curr.slots.is_empty(),
            "Misaligned non-Currency tab must reject auto-matched slots"
        );
        assert!(
            res_wrong_curr
                .quality_warning
                .as_deref()
                .is_some_and(|w| w.contains("Currency")),
            "Expected Currency layout mismatch warning, got {:?}",
            res_wrong_curr.quality_warning
        );

        // 2. A true 51-slot Currency canvas accidentally scanned under "Socketables" is flagged
        // specifically as looking like a Currency tab.
        let side = 600u32;
        let mut curr_canvas = RgbaImage::from_pixel(side, side, image::Rgba([42, 39, 34, 255]));
        for &(_, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
            let x0 = (sx * side as f32).round() as u32;
            let y0 = (sy * side as f32).round() as u32;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE) * side as f32).round().min(side as f32) as u32;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE) * side as f32).round().min(side as f32) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    curr_canvas.put_pixel(x, y, image::Rgba([12, 14, 18, 255]));
                }
            }
        }
        for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
            let x0 = (sx * side as f32).round() as u32;
            let y0 = (sy * side as f32).round() as u32;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE) * side as f32).round().min(side as f32) as u32;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE) * side as f32).round().min(side as f32) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    curr_canvas.put_pixel(x, y, image::Rgba([12, 14, 18, 255]));
                }
            }
        }
        let mut curr_png = Vec::new();
        image::DynamicImage::ImageRgba8(curr_canvas)
            .write_to(&mut std::io::Cursor::new(&mut curr_png), image::ImageFormat::Png)
            .expect("encode synthetic currency canvas");

        let res_curr_in_sock = parse_poe2_stash_screenshot_bytes(
            &curr_png,
            "sock-1",
            "Socketables",
            "currency_in_socketables.png",
            &prices,
        )
        .expect("parse currency in socketables");
        assert!(res_curr_in_sock.slots.is_empty());
        assert!(
            res_curr_in_sock
                .quality_warning
                .as_deref()
                .is_some_and(|w| w.contains("Currency") && w.contains("Socketables")),
            "Expected Currency-in-Socketables mismatch warning, got {:?}",
            res_curr_in_sock.quality_warning
        );
    }
}
