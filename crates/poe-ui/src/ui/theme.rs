//! Shared obsidian color palette, `ModeTheme`, typography, and formatting helpers.

use super::*;

pub(super) const BG_CANVAS: Color32 = Color32::from_rgb(11, 13, 17);
pub(super) const BG_RAIL: Color32 = Color32::from_rgb(16, 19, 25);
pub(super) const BG_CARD: Color32 = Color32::from_rgb(21, 25, 33);
pub(super) const BG_CARD_ALT: Color32 = Color32::from_rgb(17, 21, 28);
pub(super) const BG_INPUT: Color32 = Color32::from_rgb(12, 15, 20);
pub(super) const BG_HOVER: Color32 = Color32::from_rgb(29, 34, 46);
pub(super) const BG_HOVER_BLUE: Color32 = Color32::from_rgb(20, 27, 40);
pub(super) const BORDER_SUBTLE: Color32 = Color32::from_rgb(35, 41, 54);
pub(super) const BORDER_STRONG: Color32 = Color32::from_rgb(56, 65, 84);

pub(super) const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 239, 244);
pub(super) const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 160, 180);
pub(super) const TEXT_MUTED: Color32 = Color32::from_rgb(96, 107, 128);

pub(super) const ACCENT_GOLD: Color32 = Color32::from_rgb(212, 169, 91);
pub(super) const ACCENT_GOLD_DIM: Color32 = Color32::from_rgb(94, 76, 44);
pub(super) const POE2_ACCENT: Color32 = Color32::from_rgb(224, 138, 86);
pub(super) const POE2_ACCENT_DIM: Color32 = Color32::from_rgb(138, 79, 45);
pub(super) const POE2_ACCENT_FILL: Color32 = Color32::from_rgb(38, 23, 17);
pub(super) const ACCENT_HOVER_BLUE: Color32 = Color32::from_rgb(86, 165, 255);
pub(super) const ACCENT_GREEN: Color32 = Color32::from_rgb(78, 184, 137);
pub(super) const ACCENT_RED: Color32 = Color32::from_rgb(217, 107, 107);
pub(super) const ACCENT_AMBER: Color32 = Color32::from_rgb(217, 155, 78);


pub(super) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Gamma-correct premultiplied opacity scaling matching `egui::Painter::multiply_opacity`.
pub(super) fn multiply_shape_opacity(shape: &mut egui::Shape, opacity: f32) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity >= 0.999 {
        return;
    }
    if opacity <= 0.001 {
        *shape = egui::Shape::Noop;
        return;
    }
    egui::epaint::shape_transform::adjust_colors(shape, move |color| {
        if *color != Color32::PLACEHOLDER {
            *color = color.gamma_multiply(opacity);
        }
    });
}


/// Softly tones raw Path of Exile tab RGB colors onto deep obsidian so they match
/// WealthyExile's restrained, readable stash tab list aesthetic.
pub(super) fn toned_tab_fill(r: u8, g: u8, b: u8) -> Color32 {
    let mix =
        |c: u8, base: f32| -> u8 { ((c as f32 * 0.62) + (base * 0.38)).clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(mix(r, 18.0), mix(g, 20.0), mix(b, 26.0))
}

pub(super) fn brighten_color(c: Color32, delta: u8) -> Color32 {
    Color32::from_rgb(
        c.r().saturating_add(delta),
        c.g().saturating_add(delta),
        c.b().saturating_add(delta),
    )
}

pub(super) fn contrast_tab_text(bg: Color32) -> Color32 {
    let luma = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if luma > 108.0 {
        Color32::from_rgb(20, 23, 30)
    } else {
        Color32::from_rgb(238, 198, 134)
    }
}


/// Case-insensitive substring check (`needle_lower` must already be lowercased):
/// zero-allocation fast path when both strings are ASCII, full Unicode folding otherwise.
pub(super) fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let n = needle_lower.as_bytes();
        let h = haystack.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        h.windows(n.len())
            .any(|w| w.iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

pub(super) fn format_price_change_pair(
    item_name: &str,
    prev_chaos: f64,
    curr_chaos: f64,
    divine_chaos: f64,
) -> String {
    let div = divine_chaos.max(20.0);
    let max_c = prev_chaos.abs().max(curr_chaos.abs());
    let is_divine_orb = item_name.eq_ignore_ascii_case("Divine Orb");
    if !is_divine_orb && max_c >= div * 0.95 {
        let p_d = prev_chaos / div;
        let c_d = curr_chaos / div;
        let (ps, cs) = if p_d.abs().max(c_d.abs()) >= 100.0 {
            let a = format!("{p_d:.1} div");
            let b = format!("{c_d:.1} div");
            if a != b {
                (a, b)
            } else {
                (format!("{p_d:.2} div"), format!("{c_d:.2} div"))
            }
        } else {
            (format!("{p_d:.2} div"), format!("{c_d:.2} div"))
        };
        if ps != cs {
            return format!("{ps} -> {cs}");
        }
    }
    let both_near_int = (prev_chaos - prev_chaos.round()).abs() < 0.05
        && (curr_chaos - curr_chaos.round()).abs() < 0.05;
    if max_c >= 20.0 && both_near_int && prev_chaos.round() != curr_chaos.round() {
        return format!("{prev_chaos:.0}c -> {curr_chaos:.0}c");
    }
    let p1 = format!("{prev_chaos:.1}c");
    let c1 = format!("{curr_chaos:.1}c");
    if p1 != c1 {
        format!("{p1} -> {c1}")
    } else {
        format!("{prev_chaos:.2}c -> {curr_chaos:.2}c")
    }
}

pub(super) fn format_signed_chaos_or_div(chaos: f64, divine_chaos: f64) -> String {
    if chaos > 0.05 {
        format!("+{}", format_chaos_or_div(chaos, divine_chaos))
    } else if chaos < -0.05 {
        format!("-{}", format_chaos_or_div(-chaos, divine_chaos))
    } else {
        "0.0c".to_string()
    }
}


pub(super) fn format_relative_age_i18n(
    lang: AppLanguage,
    ts: chrono::DateTime<Utc>,
    now: chrono::DateTime<Utc>,
) -> String {
    let secs = now.signed_duration_since(ts).num_seconds().max(0);
    if secs < 60 {
        t(lang, "common.just_now").to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        if m == 1 {
            t(lang, "common.min_ago_one").to_string()
        } else {
            let ms = m.to_string();
            tf(lang, "common.min_ago_many", &[("m", &ms)])
        }
    } else if secs < 86_400 {
        let h = secs / 3600;
        if h == 1 {
            t(lang, "common.hour_ago_one").to_string()
        } else {
            let hs = h.to_string();
            tf(lang, "common.hour_ago_many", &[("h", &hs)])
        }
    } else {
        let d = secs / 86_400;
        if d == 1 {
            t(lang, "common.day_ago_one").to_string()
        } else {
            let ds = d.to_string();
            tf(lang, "common.day_ago_many", &[("d", &ds)])
        }
    }
}

#[cfg(test)]
pub(super) fn format_relative_age(ts: chrono::DateTime<Utc>, now: chrono::DateTime<Utc>) -> String {
    format_relative_age_i18n(AppLanguage::English, ts, now)
}

pub(super) fn category_color(cat: &str) -> Color32 {
    match cat {
        "Currency" => ACCENT_GOLD,
        "Delve" => Color32::from_rgb(92, 164, 214),
        "Unique" => Color32::from_rgb(199, 120, 64),
        "Fragment" | "Scarab" => Color32::from_rgb(156, 130, 214),
        "Div Card" => Color32::from_rgb(122, 178, 196),
        "Skill Gem" => Color32::from_rgb(76, 166, 158),
        "Viscera" => Color32::from_rgb(204, 102, 114),
        _ => Color32::from_rgb(112, 124, 146),
    }
}

pub(super) fn install_crisp_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let load_font = |paths: &[std::path::PathBuf]| -> Option<FontData> {
        for p in paths {
            if let Ok(bytes) = std::fs::read(p) {
                return Some(FontData::from_owned(bytes));
            }
        }
        None
    };

    #[cfg(target_os = "windows")]
    let (
        reg_paths,
        italic_paths,
        semi_paths,
        mono_paths,
        mono_bold_paths,
        serif_reg_paths,
        serif_bold_paths,
        serif_italic_paths,
    ) = {
        let win_fonts = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        (
            vec![win_fonts.join("segoeui.ttf"), win_fonts.join("arial.ttf")],
            vec![
                win_fonts.join("segoeuii.ttf"),
                win_fonts.join("ariali.ttf"),
            ],
            vec![
                win_fonts.join("seguisb.ttf"),
                win_fonts.join("segoeuib.ttf"),
                win_fonts.join("arialbd.ttf"),
            ],
            vec![
                win_fonts.join("consola.ttf"),
                win_fonts.join("CascadiaMono.ttf"),
                win_fonts.join("lucon.ttf"),
            ],
            vec![
                win_fonts.join("consolab.ttf"),
                win_fonts.join("consola.ttf"),
            ],
            vec![
                win_fonts.join("georgia.ttf"),
                win_fonts.join("times.ttf"),
            ],
            vec![
                win_fonts.join("georgiab.ttf"),
                win_fonts.join("timesbd.ttf"),
            ],
            vec![
                win_fonts.join("georgiai.ttf"),
                win_fonts.join("timesi.ttf"),
            ],
        )
    };

    #[cfg(not(target_os = "windows"))]
    let (
        reg_paths,
        italic_paths,
        semi_paths,
        mono_paths,
        mono_bold_paths,
        serif_reg_paths,
        serif_bold_paths,
        serif_italic_paths,
    ) = (
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Regular.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Italic.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Medium.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Bold.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSansMono.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            ),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSerif-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSerif-Regular.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSerif.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSerif-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSerif-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSerif-Bold.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSerif-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSerif-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSerif-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSerif-Italic.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSerif-Italic.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSerif-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf"),
        ],
    );

    if let Some(regular) = load_font(&reg_paths) {
        fonts.font_data.insert("ui_regular".into(), regular.into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui_regular".into());
    }

    let prop_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(semibold) = load_font(&semi_paths) {
        fonts
            .font_data
            .insert("ui_semibold".into(), semibold.into());
        let mut chain = vec!["ui_semibold".into()];
        chain.extend(prop_fallback.clone());
        fonts
            .families
            .insert(FontFamily::Name("SemiBold".into()), chain);
    } else {
        fonts
            .families
            .insert(FontFamily::Name("SemiBold".into()), prop_fallback.clone());
    }

    if let Some(italic) = load_font(&italic_paths) {
        fonts.font_data.insert("ui_italic".into(), italic.into());
        let mut chain = vec!["ui_italic".into(), "poe_fontin_italic".into()];
        chain.extend(prop_fallback.clone());
        fonts
            .families
            .insert(FontFamily::Name("Italic".into()), chain);
    } else {
        let mut chain = vec!["poe_fontin_italic".into()];
        chain.extend(prop_fallback.clone());
        fonts
            .families
            .insert(FontFamily::Name("Italic".into()), chain);
    }

    if let Some(mono) = load_font(&mono_paths) {
        fonts.font_data.insert("ui_mono".into(), mono.into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "ui_mono".into());
    }

    let mono_fallback = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    if let Some(mono_bold) = load_font(&mono_bold_paths) {
        fonts
            .font_data
            .insert("ui_mono_bold".into(), mono_bold.into());
        let mut chain = vec!["ui_mono_bold".into()];
        chain.extend(mono_fallback);
        fonts
            .families
            .insert(FontFamily::Name("MonoBold".into()), chain);
    } else {
        fonts
            .families
            .insert(FontFamily::Name("MonoBold".into()), mono_fallback);
    }

    // Bundle authentic in-game Path of Exile Fontin typefaces (embedded at compile time)
    fonts.font_data.insert(
        "poe_fontin_regular".into(),
        FontData::from_static(include_bytes!("../../../../assets/fonts/Fontin-Regular-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_bold".into(),
        FontData::from_static(include_bytes!("../../../../assets/fonts/Fontin-Bold-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_italic".into(),
        FontData::from_static(include_bytes!("../../../../assets/fonts/Fontin-Italic-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_smallcaps".into(),
        FontData::from_static(include_bytes!(
            "../../../../assets/fonts/Fontin-SmallCaps-Hinted.ttf"
        ))
        .into(),
    );
    // Optional system serif fallbacks for full Cyrillic/Ukrainian coverage (`Ґ ґ Є є І і Ї ї`)
    // in Path of Exile Fontin families while keeping Latin glyphs 100% authentic Fontin.
    let has_serif_reg = if let Some(sr) = load_font(&serif_reg_paths) {
        fonts.font_data.insert("ui_serif_reg".into(), sr.into());
        true
    } else {
        false
    };
    let has_serif_bold = if let Some(sb) = load_font(&serif_bold_paths) {
        fonts.font_data.insert("ui_serif_bold".into(), sb.into());
        true
    } else {
        false
    };
    let has_serif_italic = if let Some(si) = load_font(&serif_italic_paths) {
        fonts.font_data.insert("ui_serif_italic".into(), si.into());
        true
    } else {
        false
    };
    let has_ui_semibold = fonts.font_data.contains_key("ui_semibold");

    let mut poe_reg_chain = vec!["poe_fontin_regular".to_string()];
    if has_serif_reg {
        poe_reg_chain.push("ui_serif_reg".into());
    }
    poe_reg_chain.extend(prop_fallback.clone());
    fonts
        .families
        .insert(FontFamily::Name("PoeRegular".into()), poe_reg_chain);

    let mut poe_bold_chain = vec![
        "poe_fontin_bold".to_string(),
        "poe_fontin_regular".to_string(),
    ];
    if has_serif_bold {
        poe_bold_chain.push("ui_serif_bold".into());
    }
    if has_serif_reg {
        poe_bold_chain.push("ui_serif_reg".into());
    }
    if has_ui_semibold {
        poe_bold_chain.push("ui_semibold".into());
    }
    poe_bold_chain.extend(prop_fallback.clone());
    fonts
        .families
        .insert(FontFamily::Name("PoeBold".into()), poe_bold_chain);

    let mut poe_italic_chain = vec![
        "poe_fontin_italic".to_string(),
        "poe_fontin_regular".to_string(),
    ];
    if has_serif_italic {
        poe_italic_chain.push("ui_serif_italic".into());
    }
    if has_serif_reg {
        poe_italic_chain.push("ui_serif_reg".into());
    }
    poe_italic_chain.extend(prop_fallback.clone());
    fonts
        .families
        .insert(FontFamily::Name("PoeItalic".into()), poe_italic_chain);

    let mut poe_sc_chain = vec![
        "poe_fontin_smallcaps".to_string(),
        "poe_fontin_bold".to_string(),
        "poe_fontin_regular".to_string(),
    ];
    if has_serif_bold {
        poe_sc_chain.push("ui_serif_bold".into());
    }
    if has_serif_reg {
        poe_sc_chain.push("ui_serif_reg".into());
    }
    if has_ui_semibold {
        poe_sc_chain.push("ui_semibold".into());
    }
    poe_sc_chain.extend(prop_fallback);
    fonts
        .families
        .insert(FontFamily::Name("PoeSmallCaps".into()), poe_sc_chain);

    ctx.set_fonts(fonts);
}

pub(super) fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_CARD_ALT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = ACCENT_GOLD_DIM;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_GOLD);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_CARD_ALT;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    visuals.widgets.active.bg_fill = BG_HOVER;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    // Dedicated scrollbar gutter everywhere: sleek thin thumb that never overlaps text or numbers
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 6.0,
        floating_width: 4.0,
        floating_allocated_width: 14.0,
        bar_inner_margin: 6.0,
        bar_outer_margin: 2.0,
        handle_min_length: 24.0,
        foreground_color: true,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.32,
        dormant_handle_opacity: 0.32,
        active_handle_opacity: 0.65,
        interact_handle_opacity: 0.95,
    };
    // Disable accidental text highlighting/selection on static labels (inputs remain selectable)
    style.interaction.selectable_labels = false;
    ctx.set_style(style);
}


/// Semantic mode theme distinguishing Path of Exile 1 (obsidian-gold) vs Path of Exile 2 (obsidian-ember).
#[derive(Debug, Clone, Copy)]
pub(super) struct ModeTheme {
    pub accent: Color32,
    pub accent_dim: Color32,
    pub accent_fill: Color32,
    pub selection_bg: Color32,
}

impl ModeTheme {
    pub const fn poe1() -> Self {
        Self {
            accent: ACCENT_GOLD,
            accent_dim: ACCENT_GOLD_DIM,
            accent_fill: Color32::from_rgb(36, 31, 20),
            selection_bg: ACCENT_GOLD_DIM,
        }
    }

    pub const fn poe2() -> Self {
        Self {
            accent: POE2_ACCENT,
            accent_dim: POE2_ACCENT_DIM,
            accent_fill: POE2_ACCENT_FILL,
            selection_bg: Color32::from_rgb(104, 54, 30),
        }
    }

    pub const fn for_mode(mode: GameMode) -> Self {
        match mode {
            GameMode::Poe1 => Self::poe1(),
            GameMode::Poe2 => Self::poe2(),
        }
    }
}

/// Synchronizes global egui selection & active-widget accent visuals with the active game mode
/// so `selectable_label` pills (Divine / Exalted, Chaos), ComboBoxes, and active strokes match
/// PoE 1 (gold) or PoE 2 (ember copper) without per-widget overrides.
pub(super) fn apply_mode_visuals(ctx: &egui::Context, mode: GameMode) {
    let theme = ModeTheme::for_mode(mode);
    let needs_update = {
        let style = ctx.style();
        style.visuals.selection.stroke.color != theme.accent
            || style.visuals.selection.bg_fill != theme.selection_bg
            || style.visuals.widgets.active.bg_stroke.color != theme.accent
    };
    if !needs_update {
        return;
    }
    ctx.style_mut(|style| {
        style.visuals.selection.bg_fill = theme.selection_bg;
        style.visuals.selection.stroke = Stroke::new(1.0_f32, theme.accent);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, theme.accent);
    });
}
