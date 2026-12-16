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

use ocr::read_slot_stack_count_ex;
#[cfg(test)]
use ocr::{FONTIN_8X12_K, FONTIN_8X12_TEMPLATES};
#[cfg(test)]
pub use slots::crop_poe2_stash_canvas;
use slots::{
    align_poe2_abyss_grid, align_poe2_currency_grid, align_poe2_essence_grid, align_uniform_grid,
    crop_poe2_stash_canvas_owned, detect_augment_active_sub_tab, detect_occupied_slot_boxes,
    is_currency_slot_occupied, FixedGridAlignment, POE2_ABYSS_DEDICATED_SLOTS, POE2_ABYSS_SLOT_SIZE,
    POE2_CURRENCY_DEDICATED_SLOTS, POE2_CURRENCY_GENERIC_SLOTS, POE2_CURRENCY_SLOT_SIZE,
    POE2_ESSENCE_DEDICATED_SLOTS, POE2_ESSENCE_GENERIC_SLOTS, POE2_ESSENCE_SLOT_SIZE,
};
use templates::{
    disambiguate_tiered_currency_match, is_unstackable_tradeable_item, load_template_bank,
    match_best_template, prepare_slot_patch, primary_categories_for_tab_kind,
    score_template_against_prepared, IconTemplate,
};

use poe_core::models::storage::{
    canonicalize_poe2_augment_sub_tab, infer_poe2_augment_sub_tab, is_poe2_augment_tab_kind,
};

pub const POE2_TAB_KINDS: &[&str] = &[
    "Currency",
    "Essence",
    "Abyss",
    "Delirium",
    "Augment",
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
    /// Target `Augment` sub-tab (`Runes`, `Kalguuran Runes`, `Soul Cores`, `Idols`, `Ancient Augments`),
    /// or empty string for single-page tabs.
    pub sub_tab: String,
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
    sub_tab: &str,
    source_label: &str,
    prices: &Poe2PriceTable,
) -> Result<ScreenshotParseResult> {
    let t0 = std::time::Instant::now();
    let dyn_img = image::load_from_memory(image_bytes)
        .context("Could not decode screenshot (expected PNG, JPG, or WebP)")?;
    let full_rgba = dyn_img.into_rgba8();
    let canvas = crop_poe2_stash_canvas_owned(full_rgba, tab_kind);
    let cw = canvas.width().max(1);
    let ch = canvas.height().max(1);

    let cache_dir = icons_cache_dir();
    let mut templates_opt: Option<Vec<IconTemplate>> = None;

    let mut slots: Vec<ParsedScreenshotSlot> = Vec::new();
    let detected_slot_count: usize;
    let mut quality_warning: Option<String> = None;

    // Resolve "Auto" layout by testing structural grid signatures (Currency -> Essence -> Abyss -> Normal 12x12)
    let effective_kind: &str = if tab_kind.eq_ignore_ascii_case("Auto") && cw >= 120 && ch >= 120 {
        let ca = align_poe2_currency_grid(&canvas);
        if ca.fit_fraction >= 0.82 && ca.mean_contrast >= 0.50 {
            "Currency"
        } else {
            let ea = align_poe2_essence_grid(&canvas);
            if ea.fit_fraction >= 0.72 && ea.mean_contrast >= 0.32 {
                "Essence"
            } else {
                let aa = align_poe2_abyss_grid(&canvas);
                if aa.fit_fraction >= 0.86 && aa.mean_contrast >= 0.48 {
                    "Abyss"
                } else if align_uniform_grid(&canvas, 12).is_grid {
                    "Normal 12x12"
                } else {
                    tab_kind
                }
            }
        }
    } else {
        tab_kind
    };

    let is_fixed_currency = effective_kind.eq_ignore_ascii_case("Currency") && cw >= 120 && ch >= 120;
    let is_fixed_essence = effective_kind.eq_ignore_ascii_case("Essence") && cw >= 120 && ch >= 120;
    let is_fixed_abyss = effective_kind.eq_ignore_ascii_case("Abyss") && cw >= 120 && ch >= 120;
    let is_uniform_grid =
        effective_kind.eq_ignore_ascii_case("Normal 12x12") || effective_kind.eq_ignore_ascii_case("Quad 24x24");
    // For Augment tabs, detect the highlighted sub-tab button directly from the top 5-icon bar
    // BEFORE template loading so scanning Soul Cores / Kalguuran Runes / Idols / Ancient Augments
    // while another sub-tab is selected in PoE Wealth loads the exact right primary template bank.
    let visual_augment_sub_tab = if is_poe2_augment_tab_kind(effective_kind) {
        detect_augment_active_sub_tab(&canvas)
    } else {
        None
    };
    let effective_sub_tab = visual_augment_sub_tab.unwrap_or(sub_tab);

    if is_fixed_currency || is_fixed_essence || is_fixed_abyss {
        struct FixedLayoutSpec<'a> {
            layout_name: &'a str,
            dedicated_spec: &'a [(&'static str, f32, f32)],
            generic_spec: &'a [(f32, f32)],
            slot_size: f32,
            align: FixedGridAlignment,
            min_fit: f32,
            min_contrast: f32,
            default_cat: &'a str,
        }
        let spec = if is_fixed_currency {
            FixedLayoutSpec {
                layout_name: "Currency",
                dedicated_spec: POE2_CURRENCY_DEDICATED_SLOTS,
                generic_spec: POE2_CURRENCY_GENERIC_SLOTS,
                slot_size: POE2_CURRENCY_SLOT_SIZE,
                align: align_poe2_currency_grid(&canvas),
                min_fit: 0.75,
                min_contrast: 0.40,
                default_cat: "Currency",
            }
        } else if is_fixed_essence {
            FixedLayoutSpec {
                layout_name: "Essence",
                dedicated_spec: POE2_ESSENCE_DEDICATED_SLOTS,
                generic_spec: POE2_ESSENCE_GENERIC_SLOTS,
                slot_size: POE2_ESSENCE_SLOT_SIZE,
                align: align_poe2_essence_grid(&canvas),
                min_fit: 0.65,
                min_contrast: 0.28,
                default_cat: "Essence",
            }
        } else {
            FixedLayoutSpec {
                layout_name: "Abyss",
                dedicated_spec: POE2_ABYSS_DEDICATED_SLOTS,
                generic_spec: &[],
                slot_size: POE2_ABYSS_SLOT_SIZE,
                align: align_poe2_abyss_grid(&canvas),
                min_fit: 0.68,
                min_contrast: 0.30,
                default_cat: "Abyss",
            }
        };
        let FixedLayoutSpec {
            layout_name,
            dedicated_spec,
            generic_spec,
            slot_size,
            align,
            min_fit,
            min_contrast,
            default_cat,
        } = spec;

        if align.fit_fraction < min_fit || align.mean_contrast < min_contrast {
            detected_slot_count = 0;
            quality_warning = Some(format!(
                "The screenshot was imported, but it does not match the \"{layout_name}\" tab layout (grid misaligned or wrong tab type). Make sure you selected the matching tab layout and imported the correct tab screenshot."
            ));
        } else {
            let mut occupied_count = 0usize;
            let mut dedicated_patches: Vec<(&'static str, image::RgbaImage)> = Vec::new();

            for &(item_name, sx, sy) in dedicated_spec {
                let Some((x0, y0, x1, y1)) = align.slot_bounds(sx, sy, slot_size, cw, ch) else {
                    continue;
                };
                let patch =
                    image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
                if !is_currency_slot_occupied(&patch) {
                    continue;
                }
                let (qty, qty_uncertain, has_badge) = read_slot_stack_count_ex(&patch);
                let is_unstackable_dedicated = is_unstackable_tradeable_item(item_name, default_cat);
                // Every occupied stackable Currency/Essence/Abyss slot renders a top-left stack
                // count (even `1`). Skipping badge-less stackable slots rejects empty ghost icons
                // overlaid by hover tooltips, while still allowing unstackable dedicated items
                // such as `Kulemak's Invitation` when their navy occupied backdrop is present.
                if !has_badge {
                    if !is_unstackable_dedicated {
                        continue;
                    }
                    let total_px = (patch.width() * patch.height()).max(1) as f32;
                    let navy_px = patch
                        .as_raw()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| {
                            p[0] < 48
                                && p[1] < 58
                                && p[2] > 20
                                && (p[2] as i32 - p[0] as i32) >= 7
                        })
                        .count() as f32;
                    if navy_px / total_px < 0.12 {
                        continue;
                    }
                }
                let (final_qty, final_unc) = if is_unstackable_dedicated && !has_badge {
                    (1, false)
                } else {
                    (qty.max(1), qty_uncertain)
                };
                occupied_count += 1;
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
                    .unwrap_or_else(|| default_cat.to_string());
                slots.push(ParsedScreenshotSlot {
                    name: item_name.to_string(),
                    category,
                    icon,
                    quantity: final_qty,
                    unit_exalted,
                    match_confidence: 0.99,
                    qty_uncertain: final_unc,
                    norm_rect: [
                        x0 as f32 / cw as f32,
                        y0 as f32 / ch as f32,
                        x1 as f32 / cw as f32,
                        y1 as f32 / ch as f32,
                    ],
                });
            }

            // Visually verify occupied dedicated slots against cached icons when available
            if !dedicated_patches.is_empty() {
                let templates = templates_opt
                    .get_or_insert_with(|| load_template_bank(prices, effective_kind, sub_tab, &cache_dir));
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
                        if avg_ic < 0.50 || strong_ic * 2 < icon_scores.len() {
                            slots.clear();
                            quality_warning = Some(format!(
                                "The screenshot was imported, but its icons did not match the \"{layout_name}\" tab layout (misaligned grid or wrong tab type). Make sure you selected the matching tab layout and imported the correct tab screenshot."
                            ));
                        }
                    }
                }
            }

            // Generic wildcard slots (bottom 2x7 on Currency, center 2x2 on Essence)
            if quality_warning.is_none() {
                for &(sx, sy) in generic_spec {
                    let Some((x0, y0, x1, y1)) = align.slot_bounds(sx, sy, slot_size, cw, ch) else {
                        continue;
                    };
                    let patch =
                        image::imageops::crop_imm(&canvas, x0, y0, x1 - x0, y1 - y0).to_image();
                    if !is_currency_slot_occupied(&patch) {
                        continue;
                    }
                    occupied_count += 1;
                    let (qty, qty_uncertain, has_badge) = read_slot_stack_count_ex(&patch);
                    let templates = templates_opt.get_or_insert_with(|| {
                        load_template_bank(prices, effective_kind, sub_tab, &cache_dir)
                    });
                    let prepared = prepare_slot_patch(&patch);
                    if let Some((raw_tmpl, raw_score)) =
                        match_best_template(templates, &prepared, 0.0)
                    {
                        let tmpl = disambiguate_tiered_currency_match(templates, raw_tmpl, &patch);
                        let conf = raw_score.clamp(0.0, 1.0);
                        let is_unstackable =
                            is_unstackable_tradeable_item(&tmpl.name, &tmpl.category);
                        let accepted = if has_badge {
                            conf >= 0.62
                        } else {
                            is_unstackable && conf >= 0.82
                        };
                        if accepted {
                            let (final_qty, final_unc) = if is_unstackable {
                                (1, false)
                            } else {
                                (qty.max(1), qty_uncertain)
                            };
                            slots.push(ParsedScreenshotSlot {
                                name: tmpl.name.clone(),
                                category: tmpl.category.clone(),
                                icon: tmpl.icon.clone(),
                                quantity: final_qty,
                                unit_exalted: tmpl.unit_exalted,
                                match_confidence: conf,
                                qty_uncertain: final_unc,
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
        // Cross-tab guard: catch a Currency, Essence, or Abyss screenshot accidentally scanned under another layout
        let looks_like_currency = !tab_kind.eq_ignore_ascii_case("Auto")
            && !effective_kind.eq_ignore_ascii_case("Currency")
            && cw >= 120
            && ch >= 120
            && {
                let ca = align_poe2_currency_grid(&canvas);
                ca.fit_fraction >= 0.84 && ca.mean_contrast >= 0.55
            };
        let looks_like_essence = !looks_like_currency
            && !tab_kind.eq_ignore_ascii_case("Auto")
            && !effective_kind.eq_ignore_ascii_case("Essence")
            && cw >= 120
            && ch >= 120
            && {
                let ea = align_poe2_essence_grid(&canvas);
                ea.fit_fraction >= 0.78 && ea.mean_contrast >= 0.42
            };
        let looks_like_abyss = !looks_like_currency
            && !looks_like_essence
            && !tab_kind.eq_ignore_ascii_case("Auto")
            && !effective_kind.eq_ignore_ascii_case("Abyss")
            && cw >= 120
            && ch >= 120
            && {
                let aa = align_poe2_abyss_grid(&canvas);
                aa.fit_fraction >= 0.80 && aa.mean_contrast >= 0.45
            };

        if looks_like_currency {
            detected_slot_count = 0;
            quality_warning = Some(format!(
                "The screenshot was imported, but it looks like a \"Currency\" tab rather than the \"{tab_kind}\" layout. Change this tab's layout to Currency or import a matching \"{tab_kind}\" screenshot."
            ));
        } else if looks_like_essence {
            detected_slot_count = 0;
            quality_warning = Some(format!(
                "The screenshot was imported, but it looks like an \"Essence\" tab rather than the \"{tab_kind}\" layout. Change this tab's layout to Essence or import a matching \"{tab_kind}\" screenshot."
            ));
        } else if looks_like_abyss {
            detected_slot_count = 0;
            quality_warning = Some(format!(
                "The screenshot was imported, but it looks like an \"Abyss\" tab rather than the \"{tab_kind}\" layout. Change this tab's layout to Abyss or import a matching \"{tab_kind}\" screenshot."
            ));
        } else if is_uniform_grid {
            // Regular 12x12 / Quad 24x24 mixed stash tab: players routinely mix gear, Waystones,
            // and Inscribed Ultimatums alongside stackable currency, Runes, Soul Cores, Catalysts,
            // Omens, and Abyss bones. Match only high-confidence stackable/tradeable economy items
            // instead of rejecting the tab or mispricing gear as expensive Uniques.
            let grid_n: u32 = if effective_kind.eq_ignore_ascii_case("Quad 24x24") {
                24
            } else {
                12
            };
            let grid_align = align_uniform_grid(&canvas, grid_n);
            let boxes = detect_occupied_slot_boxes(&canvas, effective_kind);
            detected_slot_count = boxes.len();

            if !boxes.is_empty() {
                let templates = templates_opt
                    .get_or_insert_with(|| load_template_bank(prices, effective_kind, sub_tab, &cache_dir));
                let mut matched_scores: Vec<f32> = Vec::with_capacity(boxes.len());
                let mut badged_cells = 0usize;

                for &(x0, y0, x1, y1) in &boxes {
                    let bw = x1.saturating_sub(x0).max(1);
                    let bh = y1.saturating_sub(y0).max(1);
                    let slot_patch =
                        image::imageops::crop_imm(&canvas, x0, y0, bw, bh).to_image();
                    let (qty, qty_uncertain, has_badge) = read_slot_stack_count_ex(&slot_patch);
                    if has_badge {
                        badged_cells += 1;
                    }

                    let prepared = prepare_slot_patch(&slot_patch);
                    if let Some((raw_tmpl, raw_score)) =
                        match_best_template(templates, &prepared, 0.0)
                    {
                        let tmpl =
                            disambiguate_tiered_currency_match(templates, raw_tmpl, &slot_patch);
                        let conf = raw_score.clamp(0.0, 1.0);
                        let is_unstackable =
                            is_unstackable_tradeable_item(&tmpl.name, &tmpl.category);
                        let accepted = if has_badge {
                            conf >= 0.68
                        } else {
                            is_unstackable && conf >= 0.85
                        };
                        if accepted {
                            let (final_qty, final_unc) = if is_unstackable {
                                (1, false)
                            } else {
                                (qty.max(1), qty_uncertain)
                            };
                            matched_scores.push(conf);
                            slots.push(ParsedScreenshotSlot {
                                name: tmpl.name.clone(),
                                category: tmpl.category.clone(),
                                icon: tmpl.icon.clone(),
                                quantity: final_qty,
                                unit_exalted: tmpl.unit_exalted,
                                match_confidence: conf,
                                qty_uncertain: final_unc,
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

                if !templates.is_empty() {
                    let median_conf = if matched_scores.is_empty() {
                        0.0
                    } else {
                        matched_scores.sort_by(|a, b| a.total_cmp(b));
                        matched_scores[matched_scores.len() / 2]
                    };
                    let bad_non_grid = !grid_align.is_grid
                        && (slots.is_empty() || median_conf < 0.72);
                    let bad_empty_grid = grid_align.is_grid
                        && badged_cells >= 4
                        && slots.is_empty();
                    if bad_non_grid || bad_empty_grid {
                        slots.clear();
                        quality_warning = Some(format!(
                            "The screenshot was imported, but scan quality did not meet the verification standard for the \"{tab_kind}\" layout (misaligned grid or wrong tab type). Make sure you selected the right tab layout and imported the matching tab screenshot."
                        ));
                    }
                }
            }
        } else {
            let boxes = detect_occupied_slot_boxes(&canvas, effective_kind);
            detected_slot_count = boxes.len();
            if !boxes.is_empty() {
                let templates = templates_opt.get_or_insert_with(|| {
                    load_template_bank(prices, effective_kind, effective_sub_tab, &cache_dir)
                });
                let has_primary_filter = !primary_categories_for_tab_kind(effective_kind).is_empty();
                let mut raw_scores: Vec<f32> = Vec::with_capacity(boxes.len());
                let mut primary_matches = 0usize;

                for &(x0, y0, x1, y1) in &boxes {
                    let bw = x1.saturating_sub(x0).max(1);
                    let bh = y1.saturating_sub(y0).max(1);
                    let slot_patch =
                        image::imageops::crop_imm(&canvas, x0, y0, bw, bh).to_image();

                    // Read top-left stack count
                    let (qty, qty_uncertain, _) = read_slot_stack_count_ex(&slot_patch);

                    // Match inner artwork against cached PoE 2 icon templates
                    let prepared = prepare_slot_patch(&slot_patch);
                    let best_match = match_best_template(templates, &prepared, 0.06);

                    let norm_rect = [
                        x0 as f32 / cw as f32,
                        y0 as f32 / ch as f32,
                        x1 as f32 / cw as f32,
                        y1 as f32 / ch as f32,
                    ];

                    if let Some((raw_tmpl, boosted_score)) = best_match {
                        let tmpl =
                            disambiguate_tiered_currency_match(templates, raw_tmpl, &slot_patch);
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

    let resolved_sub_tab = if let Some(visual) = visual_augment_sub_tab {
        visual.to_string()
    } else {
        resolve_augment_sub_tab(effective_kind, sub_tab, &slots)
    };

    Ok(ScreenshotParseResult {
        tab_id: tab_id.to_string(),
        tab_kind: tab_kind.to_string(),
        sub_tab: resolved_sub_tab,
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

/// Resolves which of the 5 `Augment` sub-tabs a parsed screenshot belongs to.
/// Respects an explicitly requested sub-tab unless zero matched items belong to it and
/// at least 75% of matched items agree on a different sub-tab.
fn resolve_augment_sub_tab(
    tab_kind: &str,
    requested_sub_tab: &str,
    slots: &[ParsedScreenshotSlot],
) -> String {
    if !is_poe2_augment_tab_kind(tab_kind) {
        return String::new();
    }
    let req = canonicalize_poe2_augment_sub_tab(requested_sub_tab);
    let mut counts: [(&'static str, usize); 5] = [
        ("Runes", 0),
        ("Kalguuran Runes", 0),
        ("Soul Cores", 0),
        ("Idols", 0),
        ("Ancient Augments", 0),
    ];
    for s in slots {
        let inferred = infer_poe2_augment_sub_tab(&s.name, &s.category);
        if let Some(entry) = counts.iter_mut().find(|(k, _)| *k == inferred) {
            entry.1 += 1;
        }
    }
    let best = counts
        .iter()
        .max_by_key(|(_, c)| *c)
        .copied()
        .unwrap_or(("Runes", 0));

    if !req.is_empty() {
        let req_count = counts
            .iter()
            .find(|(k, _)| *k == req)
            .map(|(_, c)| *c)
            .unwrap_or(0);
        if !slots.is_empty() && req_count == 0 && best.1 * 4 >= slots.len() * 3 {
            best.0.to_string()
        } else {
            req.to_string()
        }
    } else if best.1 > 0 {
        best.0.to_string()
    } else {
        "Runes".to_string()
    }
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
            "",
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
        let detected = detect_occupied_slot_boxes(&tab, "Augment");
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
            "",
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
            "Augment",
            "Runes",
            "currency_in_augment.png",
            &prices,
        )
        .expect("parse currency in augment");
        assert!(res_curr_in_sock.slots.is_empty());
        assert_eq!(res_curr_in_sock.sub_tab, "Runes");
        assert!(
            res_curr_in_sock
                .quality_warning
                .as_deref()
                .is_some_and(|w| w.contains("Currency") && w.contains("Augment")),
            "Expected Currency-in-Augment mismatch warning, got {:?}",
            res_curr_in_sock.quality_warning
        );
    }

    #[test]
    fn reads_abbreviated_k_stack_counts_and_distinguishes_unbadged_slots() {
        let paint_glyph = |img: &mut RgbaImage, ox: u32, oy: u32, asp: f32, tmpl: &[u8; 96], gh: u32| -> u32 {
            let gw = ((gh as f32 * asp).round() as u32).max(3);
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
                    let v = (tmpl[iy0 * 8 + ix0] as f32 * (1.0 - wx)
                        + tmpl[iy0 * 8 + ix1] as f32 * wx)
                        * (1.0 - wy)
                        + (tmpl[iy1 * 8 + ix0] as f32 * (1.0 - wx)
                            + tmpl[iy1 * 8 + ix1] as f32 * wx)
                            * wy;
                    let px = ox + dx;
                    let py = oy + dy;
                    if px < img.width() && py < img.height() && v > 18.0 {
                        let c = (136.0 + (v / 255.0).clamp(0.0, 1.0) * 119.0)
                            .round()
                            .min(255.0) as u8;
                        img.put_pixel(px, py, image::Rgba([c, c, c, 255]));
                    }
                }
            }
            ox + gw + 2
        };

        // 1. "49.5K" -> 49_500 with has_badge = true
        let mut slot_k = RgbaImage::from_pixel(64, 64, image::Rgba([14, 18, 34, 255]));
        let gh = 11u32;
        let oy = 5u32;
        let mut ox = 4u32;
        ox = paint_glyph(&mut slot_k, ox, oy, FONTIN_8X12_TEMPLATES[4].0, &FONTIN_8X12_TEMPLATES[4].1, gh);
        ox = paint_glyph(&mut slot_k, ox, oy, FONTIN_8X12_TEMPLATES[9].0, &FONTIN_8X12_TEMPLATES[9].1, gh);
        // Baseline decimal dot `.`
        for y in (oy + gh - 2)..(oy + gh) {
            for x in ox..(ox + 2) {
                slot_k.put_pixel(x, y, image::Rgba([248, 248, 248, 255]));
            }
        }
        ox += 4;
        ox = paint_glyph(&mut slot_k, ox, oy, FONTIN_8X12_TEMPLATES[5].0, &FONTIN_8X12_TEMPLATES[5].1, gh);
        let _ = paint_glyph(&mut slot_k, ox, oy, FONTIN_8X12_K.0, &FONTIN_8X12_K.1, gh);

        let (qty_k, unc_k, badge_k) = read_slot_stack_count_ex(&slot_k);
        assert_eq!(qty_k, 49_500);
        assert!(!unc_k);
        assert!(badge_k);

        // 2. Unbadged slot (no stack count text) -> (1, false, false)
        let unbadged = RgbaImage::from_pixel(64, 64, image::Rgba([14, 18, 34, 255]));
        let (qty_u, _, badge_u) = read_slot_stack_count_ex(&unbadged);
        assert_eq!(qty_u, 1);
        assert!(!badge_u);
    }

    #[test]
    fn aligns_essence_82_slot_grid_and_snaps_bordered_12x12_without_subcropping() {
        // 1. Synthetic 626x626 PoE 2 Essence tab with 3 populated dedicated slots across left/right/corrupted
        let side = 626u32;
        let mut ess = RgbaImage::from_pixel(side, side, image::Rgba([42, 42, 46, 255]));
        let paint_ess_slot = |img: &mut RgbaImage, sx: f32, sy: f32, col: [u8; 4]| {
            let x0 = (sx * side as f32).round() as u32;
            let y0 = (sy * side as f32).round() as u32;
            let x1 = ((sx + POE2_ESSENCE_SLOT_SIZE) * side as f32)
                .round()
                .min(side as f32) as u32;
            let y1 = ((sy + POE2_ESSENCE_SLOT_SIZE) * side as f32)
                .round()
                .min(side as f32) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Rgba(col));
                }
            }
            (x0, y0, x1, y1)
        };
        for &(_, sx, sy) in POE2_ESSENCE_DEDICATED_SLOTS {
            paint_ess_slot(&mut ess, sx, sy, [14, 14, 16, 255]);
        }
        for &(sx, sy) in POE2_ESSENCE_GENERIC_SLOTS {
            paint_ess_slot(&mut ess, sx, sy, [14, 14, 16, 255]);
        }
        for &(name, cnt, col) in &[
            ("Greater Essence of the Body", "41", [220, 65, 65, 255]),
            ("Perfect Essence of Seeking", "12", [235, 210, 120, 255]),
            ("Essence of the Abyss", "49", [95, 230, 85, 255]),
        ] {
            let &(_, sx, sy) = POE2_ESSENCE_DEDICATED_SLOTS
                .iter()
                .find(|&&(n, _, _)| n == name)
                .expect("dedicated essence slot exists");
            let (x0, y0, x1, y1) = paint_ess_slot(&mut ess, sx, sy, [12, 22, 48, 255]);
            let cx = (x0 + x1) / 2;
            let cy = (y0 + y1) / 2;
            for y in y0..y1 {
                for x in x0..x1 {
                    let dx = x as f32 - cx as f32;
                    let dy = y as f32 - cy as f32;
                    if dx * dx + dy * dy <= 11.0 * 11.0 {
                        ess.put_pixel(x, y, image::Rgba(col));
                    }
                }
            }
            paint_fontin_digits_into(&mut ess, x0 + 4, y0 + 5, cnt, 10);
        }

        let mut ess_png = Vec::new();
        image::DynamicImage::ImageRgba8(ess)
            .write_to(&mut std::io::Cursor::new(&mut ess_png), image::ImageFormat::Png)
            .expect("encode synthetic essence tab");
        let prices = Poe2PriceTable {
            divine_exalted: 250.0,
            ..Default::default()
        };

        for kind in ["Essence", "Auto"] {
            let res =
                parse_poe2_stash_screenshot_bytes(&ess_png, "ess-1", kind, "", "ess.png", &prices)
                    .expect("parse synthetic essence tab");
            assert!(res.quality_warning.is_none(), "kind={kind}: {:?}", res.quality_warning);
            assert_eq!(res.slots.len(), 3, "kind={kind}");
            let by_name: HashMap<&str, u32> =
                res.slots.iter().map(|s| (s.name.as_str(), s.quantity)).collect();
            assert_eq!(by_name.get("Greater Essence of the Body"), Some(&41));
            assert_eq!(by_name.get("Perfect Essence of Seeking"), Some(&12));
            assert_eq!(by_name.get("Essence of the Abyss"), Some(&49));
        }

        // 2. Tight square 644x635 Normal 12x12 cutout with an 8px left border must NOT be
        // sub-cropped on an internal grid line, and align_uniform_grid must lock onto x=[8..640].
        let mut grid_img = RgbaImage::from_pixel(644, 635, image::Rgba([8, 8, 10, 255]));
        let gx0 = 8u32;
        let gx1 = 640u32;
        let gy0 = 1u32;
        let gy1 = 633u32;
        for k in 0..=12u32 {
            let lx = gx0 + (k * (gx1 - gx0)) / 12;
            for y in gy0..=gy1 {
                grid_img.put_pixel(lx, y, image::Rgba([54, 46, 30, 255]));
            }
            let ly = gy0 + (k * (gy1 - gy0)) / 12;
            for x in gx0..=gx1 {
                grid_img.put_pixel(x, ly, image::Rgba([54, 46, 30, 255]));
            }
        }
        let cropped = crop_poe2_stash_canvas(&grid_img);
        assert_eq!(
            cropped.dimensions(),
            (644, 635),
            "Square 12x12 cutout must not be sub-cropped on internal grid lines"
        );
        let align = align_uniform_grid(&cropped, 12);
        assert!(align.is_grid, "Expected verified 12x12 grid alignment: {align:?}");
        assert!((align.x0 as i32 - gx0 as i32).abs() <= 2);
        assert!((align.x1 as i32 - (gx1 + 1) as i32).abs() <= 2);
    }

    #[test]
    fn unstackable_fragment_classification_covers_1_0_pinnacle_fragments_and_excludes_stackables() {
        for name in [
            "Head of the King",
            "Origin Core",
            "Origin Cradle",
            "Origin Spark",
            "Shattered Triskelion",
            "The Triskelion Reforged",
            "Cowardly Fate",
            "Deadly Fate",
            "Victorious Fate",
            "Ancient Crisis Fragment",
            "Twilight Reliquary Key",
            "An Audience with the King",
            "Kulemak's Invitation",
        ] {
            assert!(
                is_unstackable_tradeable_item(name, "Fragment"),
                "{name} should be classified as unstackable tradeable fragment"
            );
        }
        assert!(is_unstackable_tradeable_item("Cryptic Key", "Currency"));
        assert!(!is_unstackable_tradeable_item("Breach Splinter", "Fragment"));
        assert!(!is_unstackable_tradeable_item("Simulacrum Splinter", "Fragment"));
        assert!(!is_unstackable_tradeable_item("Call of the Shadows", "Fragment"));
        assert!(!is_unstackable_tradeable_item("Exalted Orb", "Currency"));
    }

    #[test]
    fn crops_tab_strip_currency_cutout_and_reads_high_res_digits() {
        // 1. Synthesize an 874x909 Currency cutout that includes the ~47px top tab strip
        // (`aspect = 0.961`, silver outer frame at x=10..857, y=47..894 -> 847x847 inner square).
        let mut snip = RgbaImage::from_pixel(874, 909, image::Rgba([14, 14, 15, 255]));
        let silver = image::Rgba([170, 165, 156, 255]);
        for x in 10..=857u32 {
            snip.put_pixel(x, 47, silver);
            snip.put_pixel(x, 894, silver);
        }
        for y in 47..=894u32 {
            snip.put_pixel(10, y, silver);
            snip.put_pixel(857, y, silver);
        }
        let cropped = crop_poe2_stash_canvas(&snip);
        assert_eq!(cropped.width(), cropped.height());
        assert!(
            (cropped.width() as i32 - 847).abs() <= 2,
            "Expected ~847x847 cropped Currency canvas without top tab strip, got {}x{}",
            cropped.width(),
            cropped.height()
        );

        // 2. Verify high-res (72x72 slot) Fontin OCR handles ascender + short pair (`80`),
        // `34` / `4`, and short + tall-ascender pair (`26` with bright chin artwork below `y=20`)
        // cleanly without clipping the top hook of `6` or splitting it into `215` / `23`.
        for &(label, expected) in &[("80", 80u32), ("34", 34), ("4", 4), ("69", 69)] {
            let mut slot = RgbaImage::from_pixel(72, 72, image::Rgba([14, 22, 48, 255]));
            paint_fontin_digits_into(&mut slot, 7, 5, label, 14);
            let (qty, unc, has_badge) = read_slot_stack_count_ex(&slot);
            assert!(has_badge, "expected stack badge for {label}");
            assert_eq!(qty, expected, "OCR mismatch for {label} (unc={unc})");
        }

        let mut exalt_26 = RgbaImage::from_pixel(72, 72, image::Rgba([14, 22, 48, 255]));
        // Short `2` at y=7..19 followed by tall ascender `6` at y=5..19, plus bright orb chin at y=20..24
        paint_fontin_digits_into(&mut exalt_26, 10, 7, "2", 12);
        paint_fontin_digits_into(&mut exalt_26, 20, 5, "6", 14);
        for y in 20..24u32 {
            for x in 10..22u32 {
                exalt_26.put_pixel(x, y, image::Rgba([225, 215, 195, 255]));
            }
        }
        let (qty_26, unc_26, badge_26) = read_slot_stack_count_ex(&exalt_26);
        assert!(badge_26);
        assert_eq!(qty_26, 26, "Expected 26 with bright lower orb chin, got {qty_26} (unc={unc_26})");
    }

    #[test]
    fn resolves_augment_sub_tabs_across_all_five_categories() {
        let mk = |name: &str, category: &str| ParsedScreenshotSlot {
            name: name.to_string(),
            category: category.to_string(),
            icon: String::new(),
            quantity: 3,
            unit_exalted: 1.0,
            match_confidence: 0.9,
            qty_uncertain: false,
            norm_rect: [0.0; 4],
        };

        assert_eq!(
            resolve_augment_sub_tab("Augment", "", &[mk("Greater Body Rune", "Rune")]),
            "Runes"
        );
        assert_eq!(
            resolve_augment_sub_tab(
                "Augment",
                "",
                &[
                    mk("Warding Rune of Armature", "Rune"),
                    mk("Ancient Rune of Prowess", "Rune"),
                    mk("Ancient Rune of Control", "Rune"),
                    mk("Rune of Renown", "Rune"),
                    mk("Aldur's Legacy", "Rune"),
                ],
            ),
            "Kalguuran Runes"
        );
        assert_eq!(
            resolve_augment_sub_tab(
                "Augment",
                "",
                &[mk("Soul Core of Azcapa", "Soul Core"), mk("Jiquani's Soul Core of Munitions", "Soul Core")],
            ),
            "Soul Cores"
        );
        assert_eq!(
            resolve_augment_sub_tab(
                "Augment",
                "",
                &[mk("Bear Idol", "Idol"), mk("Idol of Oak", "Idol")],
            ),
            "Idols"
        );
        assert_eq!(
            resolve_augment_sub_tab(
                "Augment",
                "",
                &[
                    mk("Amanamu's Gaze", "Abyss"),
                    mk("Guatelitzi's Thesis", "Soul Core"),
                    mk("Emergent Vigour", "Rune"),
                    mk("Carved Majesty", "Idol"),
                ],
            ),
            "Ancient Augments"
        );
        // Auto-switches away from mismatched explicit sub-tab when 100% of items belong to another
        assert_eq!(
            resolve_augment_sub_tab(
                "Augment",
                "Runes",
                &[mk("Soul Core of Atmohua", "Soul Core"), mk("Soul Core of Xopec", "Soul Core")],
            ),
            "Soul Cores"
        );
        // Respects explicit sub-tab when scan is empty
        assert_eq!(resolve_augment_sub_tab("Augment", "Idols", &[]), "Idols");
        // Single-page tabs stay empty
        assert_eq!(
            resolve_augment_sub_tab("Currency", "Runes", &[mk("Exalted Orb", "Currency")]),
            ""
        );
    }

    #[test]
    fn aligns_abyss_21_slot_grid_and_crops_near_square_sidebar_cutout() {
        // Synthesize a 1024x981 near-square STASH + right tab-list sidebar cutout (`aspect = 1.044`)
        // including a decoy bright right-hand scrollbar at x=1013 and the true silver outer frame
        // at x=18..786, y=150..918 (`side = 768`).
        let mut snip = RgbaImage::from_pixel(1024, 981, image::Rgba([20, 20, 22, 255]));
        let (fx0, fy0, side) = (18u32, 150u32, 768u32);
        let fx1 = fx0 + side;
        let fy1 = fy0 + side;
        // Fill inner canvas with subtle dark green-charcoal Abyss background
        for y in fy0..=fy1 {
            for x in fx0..=fx1 {
                snip.put_pixel(x, y, image::Rgba([38, 42, 36, 255]));
            }
        }
        // Crisp silver outer stash frame
        let silver = image::Rgba([168, 162, 148, 255]);
        for x in fx0..=fx1 {
            snip.put_pixel(x, fy0, silver);
            snip.put_pixel(x, fy1, silver);
        }
        for y in fy0..=fy1 {
            snip.put_pixel(fx0, y, silver);
            snip.put_pixel(fx1, y, silver);
        }
        // Decoy right-hand tab-list scrollbar at x=1013 (must NOT shadow the true right frame x=786)
        for y in 120..960u32 {
            snip.put_pixel(1013, y, image::Rgba([190, 178, 140, 255]));
        }

        let paint_abyss_slot = |img: &mut RgbaImage, sx: f32, sy: f32, col: [u8; 4]| {
            let x0 = fx0 + (sx * side as f32).round() as u32;
            let y0 = fy0 + (sy * side as f32).round() as u32;
            let x1 = fx0 + ((sx + POE2_ABYSS_SLOT_SIZE) * side as f32).round() as u32;
            let y1 = fy0 + ((sy + POE2_ABYSS_SLOT_SIZE) * side as f32).round() as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    img.put_pixel(x, y, image::Rgba(col));
                }
            }
            (x0, y0, x1, y1)
        };
        for &(_, sx, sy) in POE2_ABYSS_DEDICATED_SLOTS {
            paint_abyss_slot(&mut snip, sx, sy, [12, 13, 15, 255]);
        }

        // Populate 3 stackable Abyss items + 1 unbadged unstackable Kulemak's Invitation
        for &(name, cnt, col) in &[
            ("Preserved Jawbone", Some("15"), [215, 210, 195, 255]),
            ("Omen of the Sovereign", Some("2"), [150, 235, 95, 255]),
            ("Omen of Dextral Necromancy", Some("1"), [135, 225, 110, 255]),
            ("Kulemak's Invitation", None, [180, 230, 135, 255]),
        ] {
            let &(_, sx, sy) = POE2_ABYSS_DEDICATED_SLOTS
                .iter()
                .find(|&&(n, _, _)| n == name)
                .expect("dedicated abyss slot exists");
            let (x0, y0, x1, y1) = paint_abyss_slot(&mut snip, sx, sy, [14, 24, 54, 255]);
            let cx = (x0 + x1) / 2;
            let cy = (y0 + y1) / 2;
            for y in y0..y1 {
                for x in x0..x1 {
                    let dx = x as f32 - cx as f32;
                    let dy = y as f32 - cy as f32;
                    if dx * dx + dy * dy <= 12.0 * 12.0 {
                        snip.put_pixel(x, y, image::Rgba(col));
                    }
                }
            }
            if let Some(digits) = cnt {
                paint_fontin_digits_into(&mut snip, x0 + 5, y0 + 5, digits, 12);
            }
        }

        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(snip)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .expect("encode synthetic abyss tab");
        let prices = Poe2PriceTable {
            divine_exalted: 250.0,
            ..Default::default()
        };

        for kind in ["Abyss", "Auto"] {
            let res = parse_poe2_stash_screenshot_bytes(
                &png_bytes,
                "abyss-1",
                kind,
                "",
                "abyss.png",
                &prices,
            )
            .expect("parse synthetic abyss tab");
            assert!(
                res.quality_warning.is_none(),
                "kind={kind} unexpected warning: {:?}",
                res.quality_warning
            );
            assert_eq!(res.slots.len(), 4, "kind={kind} slots={:?}", res.slots);
            let by_name: HashMap<&str, u32> =
                res.slots.iter().map(|s| (s.name.as_str(), s.quantity)).collect();
            assert_eq!(by_name.get("Preserved Jawbone"), Some(&15));
            assert_eq!(by_name.get("Omen of the Sovereign"), Some(&2));
            assert_eq!(by_name.get("Omen of Dextral Necromancy"), Some(&1));
            assert_eq!(by_name.get("Kulemak's Invitation"), Some(&1));
        }
    }

    #[test]
    fn preserves_displaced_augment_footer_rune_and_ignores_upgrade_button() {
        // Synthesize an 874x965 Augment (Runes) snip:
        // - Top tab strip y=0..46
        // - Silver outer frame at x=10..857, y=47..894 (side=847 -> bottom frame sits at y=850
        //   if side=803, so use x=35..838, y=47..850 with side=803 and a 115px footer below).
        let mut snip = RgbaImage::from_pixel(874, 965, image::Rgba([14, 14, 15, 255]));
        let (fx0, fy0, side) = (35u32, 47u32, 803u32);
        let fx1 = fx0 + side;
        let fy1 = fy0 + side;
        for y in fy0..=fy1 {
            for x in fx0..=fx1 {
                snip.put_pixel(x, y, image::Rgba([34, 34, 38, 255]));
            }
        }
        let silver = image::Rgba([168, 164, 154, 255]);
        for x in fx0..=fx1 {
            snip.put_pixel(x, fy0, silver);
            snip.put_pixel(x, fy1, silver);
        }
        for y in fy0..=fy1 {
            snip.put_pixel(fx0, y, silver);
            snip.put_pixel(fx1, y, silver);
        }

        // 1. Standard occupied rune slot inside the main Augment canvas (`68x68`)
        let (ix0, iy0) = (fx0 + 185, fy0 + 135);
        for y in iy0..(iy0 + 68) {
            for x in ix0..(ix0 + 68) {
                snip.put_pixel(x, y, image::Rgba([12, 22, 54, 255]));
            }
        }
        for y in (iy0 + 16)..(iy0 + 56) {
            for x in (ix0 + 14)..(ix0 + 54) {
                let ddx = x as f32 - (ix0 + 34) as f32;
                let ddy = y as f32 - (iy0 + 36) as f32;
                let r2 = ddx * ddx + ddy * ddy;
                if (120.0..=320.0).contains(&r2) {
                    snip.put_pixel(x, y, image::Rgba([115, 195, 255, 255]));
                }
            }
        }
        paint_fontin_digits_into(&mut snip, ix0 + 5, iy0 + 5, "10", 12);

        // 2. Displaced smaller Greater Vision Rune slot (`52x50`) below the bottom border (`y=860..910`)
        let (dx0, dy0, dw, dh) = (fx0 + 150, fy1 + 10, 52u32, 50u32);
        for y in dy0..(dy0 + dh) {
            for x in dx0..(dx0 + dw) {
                snip.put_pixel(x, y, image::Rgba([12, 22, 54, 255]));
            }
        }
        // Bright blue rune glow right beneath the stack digit `2`
        for y in (dy0 + 14)..(dy0 + 42) {
            for x in (dx0 + 8)..(dx0 + 44) {
                let ddx = x as f32 - (dx0 + 26) as f32;
                let ddy = y as f32 - (dy0 + 28) as f32;
                let r2 = ddx * ddx + ddy * ddy;
                if (121.0..=256.0).contains(&r2) {
                    snip.put_pixel(x, y, image::Rgba([115, 195, 255, 255]));
                }
            }
        }
        paint_fontin_digits_into(&mut snip, dx0 + 4, dy0 + 4, "2", 10);

        // 3. Decoy centered bronze UPGRADE button (`170x48`) in the footer (must NOT be detected)
        for y in (fy1 + 35)..(fy1 + 83) {
            for x in (fx0 + 315)..(fx0 + 485) {
                let border = y == fy1 + 35 || y == fy1 + 82 || x == fx0 + 315 || x == fx0 + 484;
                snip.put_pixel(
                    x,
                    y,
                    if border {
                        image::Rgba([130, 114, 82, 255])
                    } else {
                        image::Rgba([28, 25, 20, 255])
                    },
                );
            }
        }

        let cropped = crop_poe2_stash_canvas_owned(snip, "Augment");
        assert!(
            cropped.height() > cropped.width() + 24,
            "Augment crop must preserve bottom footer for displaced rune, got {}x{}",
            cropped.width(),
            cropped.height()
        );
        let boxes = detect_occupied_slot_boxes(&cropped, "Augment");
        assert_eq!(
            boxes.len(),
            2,
            "Expected interior rune + displaced footer rune only (no UPGRADE button), got {boxes:?}"
        );
        let footer_box = boxes
            .iter()
            .copied()
            .find(|&(_, y0, _, _)| y0 >= cropped.width())
            .expect("displaced footer rune slot must be detected below main frame");
        let footer_patch = image::imageops::crop_imm(
            &cropped,
            footer_box.0,
            footer_box.1,
            footer_box.2 - footer_box.0,
            footer_box.3 - footer_box.1,
        )
        .to_image();
        let (qty, _, has_badge) = read_slot_stack_count_ex(&footer_patch);
        assert!(has_badge, "expected stack badge on displaced footer rune");
        assert_eq!(qty, 2, "expected exact stack count 2 on displaced footer rune");
    }

    #[test]
    fn detects_active_augment_sub_tab_glow_and_rejects_crystal_and_speck_ocr_noise() {
        // 1. Visual active-button glow detection across all 5 Augment sub-tabs
        const CENTERS: [f32; 5] = [0.304, 0.402, 0.500, 0.598, 0.696];
        const EXPECTED: [&str; 5] = [
            "Runes",
            "Kalguuran Runes",
            "Soul Cores",
            "Idols",
            "Ancient Augments",
        ];
        for (idx, (&cx, &expected)) in CENTERS.iter().zip(EXPECTED.iter()).enumerate() {
            let mut canvas = RgbaImage::from_pixel(600, 600, image::Rgba([20, 22, 26, 255]));
            let bx = (cx * 600.0).round() as u32;
            for y in 36..52u32 {
                for x in (bx - 16)..(bx + 16) {
                    canvas.put_pixel(x, y, image::Rgba([215, 130, 38, 255]));
                }
            }
            assert_eq!(
                detect_augment_active_sub_tab(&canvas),
                Some(expected),
                "button index {idx} should resolve to {expected}"
            );
        }

        // 2. Fontin `3` beside a solid bright-white Perfect Essence crystal piercing below the
        // baseline must read `3` and never carve a phantom trailing `1` (`31` / `313`).
        let mut ess3 = RgbaImage::from_pixel(66, 66, image::Rgba([14, 22, 48, 255]));
        paint_fontin_digits_into(&mut ess3, 7, 7, "3", 12);
        // Solid bright neutral-white crystal mass starting at x=16 and piercing straight down to y=30
        for y in 5..30u32 {
            for x in 16..27u32 {
                ess3.put_pixel(x, y, image::Rgba([238, 236, 232, 255]));
            }
        }
        let (q3, _, b3) = read_slot_stack_count_ex(&ess3);
        assert!(b3);
        assert_eq!(q3, 3, "Expected 3 beside white crystal spike, got {q3}");

        // 3. Fontin `1` with a tiny disconnected bottom-left rune sparkle must still read `1` (not `3`).
        let mut rune1 = RgbaImage::from_pixel(68, 68, image::Rgba([14, 22, 48, 255]));
        paint_fontin_digits_into(&mut rune1, 10, 8, "1", 12);
        for y in 18..20u32 {
            for x in 7..9u32 {
                rune1.put_pixel(x, y, image::Rgba([235, 240, 245, 255]));
            }
        }
        let (q1, _, b1) = read_slot_stack_count_ex(&rune1);
        assert!(b1);
        assert_eq!(q1, 1, "Expected 1 with disconnected bottom-left sparkle, got {q1}");
    }
}
