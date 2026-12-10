//! Path of Exile item tooltip rendering (Stash hover, Divination Cards, Goal tooltips, markup parser).

use super::*;

pub(super) const POE_BG: Color32 = Color32::from_rgb(6, 7, 10);
pub(super) const POE_MOD_BLUE: Color32 = Color32::from_rgb(136, 136, 255);
pub(super) const POE_GEM_DESC_COL: Color32 = Color32::from_rgb(112, 198, 190);
pub(super) const POE_ENCHANT_COL: Color32 = Color32::from_rgb(180, 180, 255);
pub(super) const POE_FRACTURED_COL: Color32 = Color32::from_rgb(162, 145, 98);
pub(super) const POE_CRAFTED_COL: Color32 = Color32::from_rgb(184, 218, 242);
pub(super) const POE_FLAVOUR_COL: Color32 = Color32::from_rgb(175, 96, 37);
pub(super) const POE_CORRUPT_COL: Color32 = Color32::from_rgb(210, 48, 48);
pub(super) const POE_MIRROR_COL: Color32 = Color32::from_rgb(154, 210, 236);

pub(super) fn clean_tooltip_line(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.contains('[') || raw.contains('<') || raw.contains('{') {
        std::borrow::Cow::Owned(crate::poe_api::strip_poe_markup(raw))
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Paints an ornate PoE rarity separator line with vertical breathing room.
pub(super) fn paint_poe_tooltip_sep(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    item_class: u8,
    border_col: Color32,
    pad: f32,
    sep_h: f32,
) {
    ui.add_space(pad);
    let w = ui.available_width().max(60.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, sep_h), egui::Sense::hover());
    icons.paint_poe_separator(ui.painter(), r, item_class, border_col);
    ui.add_space(pad);
}

/// Paints the 3-piece GGG rarity header banner with centered Fontin-SmallCaps title and optional base subtitle.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_poe_tooltip_header(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    plate_w: f32,
    item_class: u8,
    title_col: Color32,
    border_col: Color32,
    header_bg: Color32,
    header_title: &str,
    sub_base: &str,
    title_font_sz: f32,
    sub_font_sz: f32,
    endcap_two_line: f32,
    endcap_one_line: f32,
    sub_gap: f32,
    hdr_pad: f32,
    min_hdr_two_line: f32,
    min_hdr_one_line: f32,
) {
    let has_sub = !sub_base.is_empty();
    let endcap_pad = (if has_sub {
        endcap_two_line
    } else {
        endcap_one_line
    })
    .min(plate_w * 0.24);
    let title_max_w = (plate_w - endcap_pad * 2.0).max(80.0);

    let layout_centered = |ui: &egui::Ui, text: &str, font: FontId, col: Color32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat {
                font_id: font,
                color: col,
                ..Default::default()
            },
        );
        job.halign = egui::Align::Center;
        job.wrap.max_width = title_max_w;
        ui.painter().layout_job(job)
    };

    let name_g = layout_centered(
        ui,
        header_title,
        PoeWealthApp::font_poe_smallcaps(title_font_sz),
        title_col,
    );
    let sub_g = has_sub.then(|| {
        layout_centered(
            ui,
            sub_base,
            PoeWealthApp::font_poe_smallcaps(sub_font_sz),
            title_col,
        )
    });
    let text_block_h =
        name_g.size().y + sub_g.as_ref().map(|g| sub_gap + g.size().y).unwrap_or(0.0);
    let min_hdr = if has_sub {
        min_hdr_two_line
    } else {
        min_hdr_one_line
    };
    let header_h = (text_block_h + hdr_pad).max(min_hdr);

    let (header_rect, _) =
        ui.allocate_exact_size(Vec2::new(plate_w, header_h), egui::Sense::hover());
    icons.paint_poe_header(ui.painter(), header_rect, item_class, header_bg, border_col);
    let mut cur_y = header_rect.center().y - text_block_h * 0.5;
    let hp = ui.painter_at(header_rect);
    hp.galley(
        egui::pos2(header_rect.center().x, cur_y),
        name_g.clone(),
        title_col,
    );
    cur_y += name_g.size().y + sub_gap;
    if let Some(sg) = sub_g {
        hp.galley(egui::pos2(header_rect.center().x, cur_y), sg, title_col);
    }
}

#[derive(Clone, Copy)]
pub(super) struct TooltipPlateStyle {
    pub font_scale: f32,
    pub min_font: f32,
    pub title_sz: f32,
    pub sub_sz: f32,
    pub prop_sz: f32,
    pub sec_descr_sz: f32,
    pub mod_sz: f32,
    pub hybrid_title_sz: f32,
    pub hybrid_prop_sz: f32,
    pub flavour_sz: f32,
    pub descr_sz: f32,
    pub h_margin: i8,
    pub endcap_two: f32,
    pub endcap_one: f32,
    pub min_hdr_two: f32,
    pub min_hdr_one: f32,
    pub border_alpha: u8,
    pub shadow_alpha: u8,
    pub veiled_col: Color32,
    pub crucible_col: Color32,
    pub div_card_explicit_tint: bool,
    pub character_spacing: bool,
}

impl TooltipPlateStyle {
    pub(super) fn stash(font_scale: f32) -> Self {
        Self {
            font_scale,
            min_font: 7.5,
            title_sz: 15.5,
            sub_sz: 12.5,
            prop_sz: 12.0,
            sec_descr_sz: 12.0,
            mod_sz: 12.5,
            hybrid_title_sz: 13.5,
            hybrid_prop_sz: 11.5,
            flavour_sz: 12.0,
            descr_sz: 11.5,
            h_margin: 12,
            endcap_two: 44.0,
            endcap_one: 30.0,
            min_hdr_two: 50.0,
            min_hdr_one: 34.0,
            border_alpha: 210,
            shadow_alpha: 190,
            veiled_col: Color32::from_rgb(129, 199, 132),
            crucible_col: Color32::from_rgb(255, 130, 62),
            div_card_explicit_tint: true,
            character_spacing: false,
        }
    }

    pub(super) fn character(font_scale: f32) -> Self {
        Self {
            font_scale,
            min_font: 10.0,
            title_sz: 18.5,
            sub_sz: 15.0,
            prop_sz: 14.5,
            sec_descr_sz: 14.0,
            mod_sz: 15.0,
            hybrid_title_sz: 16.0,
            hybrid_prop_sz: 14.0,
            flavour_sz: 14.0,
            descr_sz: 13.5,
            h_margin: 16,
            endcap_two: 50.0,
            endcap_one: 34.0,
            min_hdr_two: 58.0,
            min_hdr_one: 40.0,
            border_alpha: 215,
            shadow_alpha: 195,
            veiled_col: Color32::from_rgb(156, 196, 172),
            crucible_col: Color32::from_rgb(228, 142, 76),
            div_card_explicit_tint: false,
            character_spacing: true,
        }
    }

    pub(super) fn fs(&self, base: f32) -> f32 {
        (base * self.font_scale).max(self.min_font)
    }
}

pub(super) struct ItemTooltipPlateData<'a> {
    pub item_class: u8,
    pub header_title: &'a str,
    pub sub_base: &'a str,
    pub top_icon_url: Option<&'a str>,
    pub prop_lines: &'a [crate::poe_api::StyledTooltipLine],
    pub ilvl_line: Option<&'a crate::poe_api::StyledTooltipLine>,
    pub req_lines: &'a [crate::poe_api::StyledTooltipLine],
    pub sec_descr_text: &'a str,
    pub enchant_mods: &'a [String],
    pub implicit_mods: &'a [String],
    pub utility_mods: &'a [String],
    pub fractured_mods: &'a [String],
    pub explicit_mods: &'a [String],
    pub crafted_mods: &'a [String],
    pub veiled_mods: &'a [String],
    pub crucible_mods: &'a [String],
    pub hybrid_title: &'a str,
    pub styled_hybrid_properties: &'a [crate::poe_api::StyledTooltipLine],
    pub hybrid_properties: &'a [String],
    pub hybrid_sec_descr: &'a str,
    pub hybrid_explicit_mods: &'a [String],
    pub flag_lines: &'a [(String, Color32)],
    pub flavour_lines: &'a [String],
    pub descr_text: &'a str,
}

/// Shared PoE item tooltip plate renderer powering both Stash and Character hover plates.
pub(super) fn render_item_tooltip_plate_shared(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    plate_w: f32,
    style: TooltipPlateStyle,
    data: &ItemTooltipPlateData<'_>,
    render_footer: impl FnOnce(
        &mut egui::Ui,
        &mut IconCache,
        bool,
        &dyn Fn(&mut egui::Ui, &mut IconCache),
    ),
) {
    let font_scale = style.font_scale;
    let compact = font_scale < 0.94;
    let item_class = data.item_class;
    let (title_col, border_col, header_bg) = poe_rarity_palette(item_class);

    let (sep_pad, sep_h) = if style.character_spacing {
        (
            if compact {
                (2.2 * font_scale).max(1.0)
            } else {
                (3.5 * font_scale).max(2.0)
            },
            if compact {
                (7.5 * font_scale).max(5.0)
            } else {
                (10.0 * font_scale).max(7.0)
            },
        )
    } else {
        (
            if compact {
                (2.0 * font_scale).max(1.0)
            } else {
                (3.0 * font_scale).max(1.5)
            },
            if compact {
                (7.0 * font_scale).max(4.5)
            } else {
                (9.0 * font_scale).max(6.0)
            },
        )
    };
    let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
        paint_poe_tooltip_sep(ui, icons, item_class, border_col, sep_pad, sep_h);
    };

    egui::Frame::new()
        .fill(POE_BG)
        .corner_radius(CornerRadius::same(2))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(
                border_col.r(),
                border_col.g(),
                border_col.b(),
                style.border_alpha,
            ),
        ))
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 22,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, style.shadow_alpha),
        })
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_width(plate_w);
            ui.set_max_width(plate_w);

            let sub_gap = if style.character_spacing {
                2.0
            } else {
                (2.0 * font_scale).max(1.0)
            };
            let hdr_pad = if style.character_spacing {
                16.0
            } else {
                (14.0 * font_scale).max(6.0)
            };
            let min_hdr_two = if style.character_spacing {
                style.min_hdr_two * font_scale
            } else {
                (style.min_hdr_two * font_scale).max(30.0)
            };
            let min_hdr_one = if style.character_spacing {
                style.min_hdr_one * font_scale
            } else {
                (style.min_hdr_one * font_scale).max(22.0)
            };
            paint_poe_tooltip_header(
                ui,
                icons,
                plate_w,
                item_class,
                title_col,
                border_col,
                header_bg,
                clean_tooltip_line(data.header_title).as_ref(),
                clean_tooltip_line(data.sub_base).as_ref(),
                style.fs(style.title_sz),
                style.fs(style.sub_sz),
                style.endcap_two,
                style.endcap_one,
                sub_gap,
                hdr_pad,
                min_hdr_two,
                min_hdr_one,
            );

            let v_margin = if style.character_spacing {
                if compact {
                    (6.5 * font_scale).round().max(4.0) as i8
                } else {
                    (10.0 * font_scale).round() as i8
                }
            } else {
                ((8.0 * font_scale).round() as i8).max(4)
            };
            egui::Frame::new()
                .inner_margin(Margin::symmetric(style.h_margin, v_margin))
                .show(ui, |ui| {
                    ui.set_min_width((plate_w - (style.h_margin as f32) * 2.0).max(100.0));
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = if style.character_spacing {
                            if compact {
                                (1.4 * font_scale).max(0.8)
                            } else {
                                (2.2 * font_scale).max(1.2)
                            }
                        } else if compact {
                            (1.5 * font_scale).max(0.5)
                        } else {
                            1.5
                        };

                        if let Some(url) = data.top_icon_url.filter(|u| !u.is_empty()) {
                            let (art_r, _) = ui.allocate_exact_size(
                                Vec2::new(
                                    (50.0 * font_scale).max(24.0),
                                    (34.0 * font_scale).max(18.0),
                                ),
                                egui::Sense::hover(),
                            );
                            icons.paint_icon_in_rect(ui.painter(), art_r, url);
                            ui.add_space((3.0 * font_scale).max(1.0));
                        }

                        let mut has_section = false;
                        let emit_mod_lines =
                            |ui: &mut egui::Ui, lines: &[String], col: Color32, font: FontId| {
                                for m in lines {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(font.clone())
                                                .color(col),
                                        )
                                        .wrap(),
                                    );
                                }
                            };

                        // Section 1: Properties
                        if !data.prop_lines.is_empty() {
                            for prop in data.prop_lines {
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        prop,
                                        PoeWealthApp::font_poe_smallcaps(style.fs(style.prop_sz)),
                                    ))
                                    .wrap(),
                                );
                            }
                            has_section = true;
                        }

                        // Section 2: Item Level & Requirements
                        if data.ilvl_line.is_some() || !data.req_lines.is_empty() {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            if let Some(ilvl) = data.ilvl_line {
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        ilvl,
                                        PoeWealthApp::font_poe_smallcaps(style.fs(style.prop_sz)),
                                    ))
                                    .wrap(),
                                );
                            }
                            for req in data.req_lines {
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        req,
                                        PoeWealthApp::font_poe_smallcaps(style.fs(style.prop_sz)),
                                    ))
                                    .wrap(),
                                );
                            }
                            has_section = true;
                        }

                        // Section 3: Gem secondary description
                        if !data.sec_descr_text.is_empty() {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(clean_tooltip_line(data.sec_descr_text).as_ref())
                                        .font(PoeWealthApp::font_poe_smallcaps(
                                            style.fs(style.sec_descr_sz),
                                        ))
                                        .color(POE_GEM_DESC_COL),
                                )
                                .wrap(),
                            );
                            has_section = true;
                        }

                        // Sections 4-6: Enchant, Implicit, Utility mods
                        let mod_font = PoeWealthApp::font_poe_smallcaps(style.fs(style.mod_sz));
                        for (mods, col) in [
                            (data.enchant_mods, POE_ENCHANT_COL),
                            (data.implicit_mods, POE_MOD_BLUE),
                            (data.utility_mods, POE_MOD_BLUE),
                        ] {
                            if !mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, icons);
                                }
                                emit_mod_lines(ui, mods, col, mod_font.clone());
                                has_section = true;
                            }
                        }

                        // Section 7: Fractured / Explicit / Crafted / Veiled / Crucible mods
                        if !data.fractured_mods.is_empty()
                            || !data.explicit_mods.is_empty()
                            || !data.crafted_mods.is_empty()
                            || !data.veiled_mods.is_empty()
                            || !data.crucible_mods.is_empty()
                        {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            emit_mod_lines(
                                ui,
                                data.fractured_mods,
                                POE_FRACTURED_COL,
                                mod_font.clone(),
                            );
                            for m in data.explicit_mods {
                                let clean_m = clean_tooltip_line(m);
                                let line_col = if style.div_card_explicit_tint && item_class == 6 {
                                    if clean_m.eq_ignore_ascii_case("Corrupted") {
                                        POE_CORRUPT_COL
                                    } else {
                                        Color32::from_rgb(199, 114, 52)
                                    }
                                } else {
                                    POE_MOD_BLUE
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(clean_m.as_ref())
                                            .font(mod_font.clone())
                                            .color(line_col),
                                    )
                                    .wrap(),
                                );
                            }
                            emit_mod_lines(ui, data.crafted_mods, POE_CRAFTED_COL, mod_font.clone());
                            emit_mod_lines(ui, data.veiled_mods, style.veiled_col, mod_font.clone());
                            emit_mod_lines(
                                ui,
                                data.crucible_mods,
                                style.crucible_col,
                                mod_font.clone(),
                            );
                            has_section = true;
                        }

                        // Section 8: Hybrid Vaal skill sub-section
                        if !data.hybrid_title.is_empty()
                            && (!data.styled_hybrid_properties.is_empty()
                                || !data.hybrid_properties.is_empty()
                                || !data.hybrid_sec_descr.is_empty()
                                || !data.hybrid_explicit_mods.is_empty())
                        {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            ui.label(
                                RichText::new(clean_tooltip_line(data.hybrid_title).as_ref())
                                    .font(PoeWealthApp::font_poe_smallcaps(
                                        style.fs(style.hybrid_title_sz),
                                    ))
                                    .color(title_col),
                            );
                            let h_props: Vec<crate::poe_api::StyledTooltipLine> =
                                if !data.styled_hybrid_properties.is_empty() {
                                    data.styled_hybrid_properties.to_vec()
                                } else {
                                    data.hybrid_properties
                                        .iter()
                                        .map(|p| crate::poe_api::style_plain_property_line(p))
                                        .filter(|l| !l.is_empty())
                                        .collect()
                                };
                            if !h_props.is_empty() {
                                paint_sep(ui, icons);
                                for hp in &h_props {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            hp,
                                            PoeWealthApp::font_poe_smallcaps(
                                                style.fs(style.hybrid_prop_sz),
                                            ),
                                        ))
                                        .wrap(),
                                    );
                                }
                            }
                            if !data.hybrid_sec_descr.is_empty() {
                                paint_sep(ui, icons);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            clean_tooltip_line(data.hybrid_sec_descr).as_ref(),
                                        )
                                        .font(PoeWealthApp::font_poe_smallcaps(
                                            style.fs(style.hybrid_prop_sz),
                                        ))
                                        .color(POE_GEM_DESC_COL),
                                    )
                                    .wrap(),
                                );
                            }
                            if !data.hybrid_explicit_mods.is_empty() {
                                paint_sep(ui, icons);
                                emit_mod_lines(
                                    ui,
                                    data.hybrid_explicit_mods,
                                    POE_MOD_BLUE,
                                    mod_font.clone(),
                                );
                            }
                            has_section = true;
                        }

                        // Section 9: Status & Influence flags
                        if !data.flag_lines.is_empty() {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            for (txt, col) in data.flag_lines {
                                ui.label(RichText::new(txt).font(mod_font.clone()).color(*col));
                            }
                            has_section = true;
                        }

                        // Section 10: Flavour text
                        if !data.flavour_lines.is_empty() {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            let flav_font =
                                PoeWealthApp::font_poe_italic(style.fs(style.flavour_sz));
                            emit_mod_lines(ui, data.flavour_lines, POE_FLAVOUR_COL, flav_font);
                            has_section = true;
                        }

                        // Section 11: Description text
                        if !data.descr_text.is_empty() {
                            if has_section {
                                paint_sep(ui, icons);
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(clean_tooltip_line(data.descr_text).as_ref())
                                        .font(PoeWealthApp::font_poe_italic(
                                            style.fs(style.descr_sz),
                                        ))
                                        .color(Color32::from_rgb(154, 154, 162)),
                                )
                                .wrap(),
                            );
                            has_section = true;
                        }

                        render_footer(ui, icons, has_section, &paint_sep);
                    });
                });
        });
}

pub(super) fn tooltip_span_color(style: crate::poe_api::TooltipSpanStyle) -> Color32 {
    use crate::poe_api::TooltipSpanStyle;
    match style {
        TooltipSpanStyle::Label => Color32::from_rgb(138, 138, 146),
        TooltipSpanStyle::Default => Color32::WHITE,
        TooltipSpanStyle::Augmented => Color32::from_rgb(136, 136, 255),
        TooltipSpanStyle::Unmet => Color32::from_rgb(210, 48, 48),
        TooltipSpanStyle::Fire => Color32::from_rgb(210, 68, 52),
        TooltipSpanStyle::Cold => Color32::from_rgb(84, 152, 224),
        TooltipSpanStyle::Lightning => Color32::from_rgb(255, 215, 0),
        TooltipSpanStyle::Chaos => Color32::from_rgb(208, 32, 144),
    }
}

pub(super) fn styled_tooltip_layout_job(
    spans: &[crate::poe_api::TooltipSpan],
    font: FontId,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..Default::default()
    };
    for sp in spans {
        job.append(
            &sp.text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: tooltip_span_color(sp.style),
                ..Default::default()
            },
        );
    }
    job
}

/// Removes any legacy `"Item Level: ..."` line from a styled properties list so Item Level
/// always renders cleanly below the horizontal separator right alongside Requirements.
pub(super) fn extract_ilvl_from_styled_props(
    lines: &mut Vec<crate::poe_api::StyledTooltipLine>,
) -> Option<crate::poe_api::StyledTooltipLine> {
    let idx = lines.iter().position(|line| {
        crate::poe_api::styled_line_to_plain(line)
            .to_ascii_lowercase()
            .starts_with("item level:")
    })?;
    Some(lines.remove(idx))
}

pub(super) fn poe_markup_tag_color(tag: &str) -> Option<Color32> {
    match tag.trim().to_ascii_lowercase().as_str() {
        "uniqueitem" | "unique" => Some(Color32::from_rgb(199, 114, 52)),
        "currencyitem" | "currency" => Some(Color32::from_rgb(196, 176, 132)),
        "gemitem" | "gem" => Some(Color32::from_rgb(36, 178, 168)),
        "rareitem" | "rare" => Some(Color32::from_rgb(235, 224, 118)),
        "magicitem" | "magic" | "augmented" => Some(Color32::from_rgb(136, 136, 255)),
        "whiteitem" | "normal" => Some(Color32::from_rgb(218, 220, 228)),
        "divination" => Some(Color32::from_rgb(102, 188, 224)),
        "corrupted" => Some(Color32::from_rgb(210, 48, 48)),
        "default" => Some(Color32::from_rgb(148, 148, 156)),
        "enchanted" | "crafted" => Some(Color32::from_rgb(184, 218, 242)),
        _ => None,
    }
}

/// Parses GGG rich-text markup (`<currencyitem>{2x Divine Orb}`, `<default>{Item Level:} <normal>{100}`)
/// into colored `LayoutJob` spans for authentic in-game Divination Card rewards.
pub(super) fn append_poe_markup_line(
    job: &mut egui::text::LayoutJob,
    raw: &str,
    font: &FontId,
    default_col: Color32,
) {
    let mut color_stack = vec![default_col];
    let mut pending_tag_col: Option<Color32> = None;
    let mut buf = String::new();
    let flush = |job: &mut egui::text::LayoutJob, buf: &mut String, col: Color32| {
        if !buf.is_empty() {
            job.append(
                buf,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: col,
                    ..Default::default()
                },
            );
            buf.clear();
        }
    };

    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for nc in chars.by_ref() {
                if nc == '>' {
                    break;
                }
                tag.push(nc);
            }
            if let Some(col) = poe_markup_tag_color(&tag) {
                pending_tag_col = Some(col);
            }
        } else if c == '{' {
            let cur = *color_stack.last().unwrap_or(&default_col);
            flush(job, &mut buf, cur);
            color_stack.push(pending_tag_col.take().unwrap_or(cur));
        } else if c == '}' {
            let cur = *color_stack.last().unwrap_or(&default_col);
            flush(job, &mut buf, cur);
            if color_stack.len() > 1 {
                color_stack.pop();
            }
        } else if c != '\r' {
            buf.push(c);
        }
    }
    let cur = *color_stack.last().unwrap_or(&default_col);
    flush(job, &mut buf, cur);
}

pub(super) fn infer_div_card_line_color(line: &str) -> Color32 {
    let l = line.trim().to_ascii_lowercase();
    if l == "corrupted" || l.contains("corrupted") {
        Color32::from_rgb(210, 48, 48)
    } else if l.starts_with("item level:") || l.starts_with("quality:") {
        Color32::from_rgb(156, 156, 166)
    } else if l.starts_with("level ") || l.contains("support") || l.contains("skill gem") {
        Color32::from_rgb(36, 178, 168)
    } else if [
        "orb",
        "mirror",
        "shard",
        "scroll",
        "essence",
        "fossil",
        "scarab",
        "oil",
        "catalyst",
        "tattoo",
        "omen",
        "sextant",
        "coin",
        "splinter",
        "resonator",
    ]
    .iter()
    .any(|kw| l.contains(kw))
    {
        Color32::from_rgb(196, 176, 132)
    } else {
        Color32::from_rgb(199, 114, 52)
    }
}

pub(super) fn divination_card_art_url(row: &PricedItemRow) -> Option<String> {
    if row.effective_item_class() != 6 {
        return None;
    }
    if !row.tooltip.card_art.is_empty() {
        return Some(row.tooltip.card_art.clone());
    }
    let pascal: String = row
        .name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), cs.as_str()),
                None => String::new(),
            }
        })
        .collect();
    if pascal.is_empty() {
        None
    } else {
        Some(format!(
            "https://web.poecdn.com/image/divination-card/{pascal}.png"
        ))
    }
}

pub(super) fn poe_rarity_palette(item_class: u8) -> (Color32, Color32, Color32) {
    match item_class {
        // Normal / Map / Invitation / Flask (crisp PoE white)
        0 => (
            Color32::from_rgb(208, 210, 218),
            Color32::from_rgb(104, 108, 120),
            Color32::from_rgb(26, 28, 34),
        ),
        // Magic (PoE sapphire blue)
        1 => (
            Color32::from_rgb(136, 136, 255),
            Color32::from_rgb(64, 78, 152),
            Color32::from_rgb(15, 20, 42),
        ),
        // Rare / Valdo Map / Cluster Jewel / Beast (PoE golden yellow)
        2 => (
            Color32::from_rgb(235, 224, 118),
            Color32::from_rgb(132, 118, 48),
            Color32::from_rgb(38, 34, 15),
        ),
        // Unique / Relic / Foil / Foulborn Unique (warm authentic PoE bronze/orange)
        3 | 9 | 10 => (
            Color32::from_rgb(199, 114, 52),
            Color32::from_rgb(122, 68, 30),
            Color32::from_rgb(36, 20, 11),
        ),
        // Skill Gem (PoE teal)
        4 => (
            Color32::from_rgb(36, 178, 168),
            Color32::from_rgb(28, 102, 98),
            Color32::from_rgb(12, 32, 34),
        ),
        // Divination Card (PoE pale blue)
        6 => (
            Color32::from_rgb(102, 188, 224),
            Color32::from_rgb(56, 108, 138),
            Color32::from_rgb(16, 28, 38),
        ),
        // Viscera (Covens of Umbra crimson-sanguine)
        15 => (
            Color32::from_rgb(228, 134, 142),
            Color32::from_rgb(148, 62, 74),
            Color32::from_rgb(38, 14, 20),
        ),
        // Currency / Fragment / Stackable (PoE antique currency gold)
        _ => (
            Color32::from_rgb(206, 184, 134),
            Color32::from_rgb(112, 96, 62),
            Color32::from_rgb(30, 26, 18),
        ),
    }
}

/// First-frame estimate of a PoE tooltip's vertical height before `ScrollArea` measures exact pixels.
pub(super) fn estimate_tooltip_natural_height(goal: &TrackedGoal) -> f32 {
    let has_sub = !goal.base_type.is_empty() && !goal.base_type.eq_ignore_ascii_case(&goal.name)
        || !goal.variant.is_empty();
    let header_h = if has_sub { 54.0 } else { 36.0 };
    let icon_h = if goal.icon.is_empty() { 0.0 } else { 44.0 };
    let meta_lines = goal.properties.len()
        + usize::from(
            !goal.variant.is_empty() && !goal.variant.eq_ignore_ascii_case(&goal.base_type),
        )
        + usize::from(goal.level_required.is_some());
    let mod_lines = goal.implicit_mods.len() + goal.explicit_mods.len();
    let extra_lines = usize::from(!goal.flavour_text.is_empty()) * 2
        + usize::from(!goal.description.is_empty()) * 3;
    let sections = usize::from(meta_lines > 0)
        + usize::from(!goal.implicit_mods.is_empty())
        + usize::from(!goal.explicit_mods.is_empty())
        + usize::from(!goal.flavour_text.is_empty())
        + usize::from(!goal.description.is_empty());
    let seps = sections.saturating_sub(1) as f32 * 18.0;
    header_h + 18.0 + icon_h + (meta_lines + mod_lines + extra_lines) as f32 * 18.5 + seps
}


/// Computes an authentic dynamic width for Stash hover tooltips (matching the Character tab):
/// compact (`340px..400px`) for normal items, expanding up to `720px` for tall gems / hybrid skills
/// / long descriptions so wrapped text collapses onto fewer vertical lines inside `STASH VALUATION`.
pub(super) fn compute_preferred_stash_tooltip_width(row: &PricedItemRow, max_avail_w: f32) -> f32 {
    let tt = &row.tooltip;
    let mut max_chars = row.name.chars().count().max(row.base_type.chars().count());
    let mut inspect_len = |s: &str| {
        max_chars = max_chars.max(s.chars().count());
    };
    for p in &tt.properties {
        inspect_len(p);
    }
    for r in &tt.requirements {
        inspect_len(r);
    }
    inspect_len(&tt.sec_descr_text);
    for m in tt
        .enchant_mods
        .iter()
        .chain(tt.implicit_mods.iter())
        .chain(tt.utility_mods.iter())
        .chain(tt.fractured_mods.iter())
        .chain(tt.explicit_mods.iter())
        .chain(tt.crafted_mods.iter())
        .chain(tt.veiled_mods.iter())
        .chain(tt.crucible_mods.iter())
        .chain(tt.hybrid_properties.iter())
        .chain(tt.hybrid_explicit_mods.iter())
        .chain(tt.flavour_text.iter())
    {
        inspect_len(m);
    }
    inspect_len(&tt.hybrid_sec_descr);
    inspect_len(&tt.descr_text);

    let logical_lines = tt.styled_properties.len().max(tt.properties.len())
        + tt.styled_requirements.len().max(tt.requirements.len())
        + tt.enchant_mods.len()
        + tt.implicit_mods.len()
        + tt.utility_mods.len()
        + tt.fractured_mods.len()
        + tt.explicit_mods.len()
        + tt.crafted_mods.len()
        + tt.veiled_mods.len()
        + tt.crucible_mods.len()
        + tt.styled_hybrid_properties.len().max(tt.hybrid_properties.len())
        + tt.hybrid_explicit_mods.len()
        + tt.flavour_text.len()
        + usize::from(!tt.sec_descr_text.is_empty()) * 2
        + usize::from(!tt.hybrid_sec_descr.is_empty()) * 3
        + usize::from(!tt.descr_text.is_empty()) * 2
        + 2; // valuation footer lines

    let tall_extra = ((logical_lines as f32 - 14.0).max(0.0) * 16.0).min(280.0);
    let wide_line_extra = ((max_chars as f32 - 52.0).max(0.0) * 2.6).min(220.0);
    let hybrid_floor = if !tt.hybrid_title.is_empty() && logical_lines >= 16 {
        560.0_f32
    } else {
        340.0_f32
    };
    let desired = (340.0 + tall_extra.max(wide_line_extra)).max(hybrid_floor);
    desired.clamp(240.0, max_avail_w.clamp(240.0, 720.0))
}

/// Fast pre-layout height estimate for Stash hover tooltips so tall gems and hybrid skills
/// widen & scale cleanly on frame 1 before converging on exact measured height.
pub(super) fn estimate_stash_tooltip_height(row: &PricedItemRow, plate_w: f32, scale: f32) -> f32 {
    let tt = &row.tooltip;
    let has_sub = tt.display_title_override.is_empty()
        && !row.base_type.is_empty()
        && !row.base_type.eq_ignore_ascii_case(&row.name);
    let header_h = if has_sub { 50.0 } else { 34.0 };
    let icon_h = if row.icon.is_empty() { 0.0 } else { 37.0 };
    let chars_per_line = (((plate_w - 28.0) / (6.8 * scale.max(0.50))).floor() as usize).max(20);
    let wrap_lines = |s: &str| -> usize {
        if s.is_empty() {
            0
        } else {
            s.chars().count().div_ceil(chars_per_line).max(1)
        }
    };
    let mut wrapped_count = tt.styled_properties.len().max(tt.properties.len())
        + tt.styled_requirements.len().max(tt.requirements.len())
        + usize::from(row.ilvl > 0 && !matches!(row.effective_item_class(), 4..=6))
        + wrap_lines(&tt.sec_descr_text)
        + wrap_lines(&tt.hybrid_sec_descr)
        + wrap_lines(&tt.descr_text)
        + usize::from(!tt.hybrid_title.is_empty())
        + tt.styled_hybrid_properties.len().max(tt.hybrid_properties.len())
        + usize::from(row.corrupted || tt.twice_corrupted || !row.identified)
        + 2; // valuation footer
    for m in tt
        .enchant_mods
        .iter()
        .chain(tt.implicit_mods.iter())
        .chain(tt.utility_mods.iter())
        .chain(tt.fractured_mods.iter())
        .chain(tt.explicit_mods.iter())
        .chain(tt.crafted_mods.iter())
        .chain(tt.veiled_mods.iter())
        .chain(tt.crucible_mods.iter())
        .chain(tt.hybrid_explicit_mods.iter())
        .chain(tt.flavour_text.iter())
    {
        wrapped_count += wrap_lines(m);
    }
    let sep_count = 3
        + usize::from(!tt.sec_descr_text.is_empty())
        + usize::from(!tt.hybrid_title.is_empty()) * 3
        + usize::from(!tt.flavour_text.is_empty())
        + usize::from(!tt.descr_text.is_empty());
    let sep_each = if scale < 0.94 { 11.0 } else { 15.0 };
    (header_h + icon_h + 20.0 + wrapped_count as f32 * 17.5 + sep_count as f32 * sep_each) * scale
}


impl PoeWealthApp {
    /// Shows an authentic Path of Exile floating tooltip strictly after hovering & holding
    /// the pointer over an item's icon or name in the Stash table for at least 3 seconds.
    /// Confined strictly inside the `STASH VALUATION` card bounds, widening horizontally and
    /// scaling typography down for tall items/hybrid gems (matching the Character tab).
    pub(super) fn update_and_render_stash_hover_tooltip(
        &mut self,
        ctx: &egui::Context,
        state: &TrackerState,
        hovered: Option<(String, &PricedItemRow, egui::Pos2)>,
        div_rate: f64,
        card_bounds: egui::Rect,
    ) {
        const HOLD_DELAY: Duration = Duration::from_secs(3);
        const FADE_IN_SECS: f32 = 0.16;

        let Some((key, row, pos)) = hovered else {
            self.stash_hover_key = None;
            self.stash_hover_scale = 0.0;
            self.stash_hover_width = 0.0;
            return;
        };

        let same_item = self.stash_hover_key.as_deref() == Some(key.as_str());
        if !same_item {
            self.stash_hover_key = Some(key);
            self.stash_hover_since = Instant::now();
            self.stash_hover_pos = pos;
            self.stash_hover_size = Vec2::ZERO;
            self.stash_hover_scale = 0.0;
            self.stash_hover_width = 0.0;
        }

        let is_div_card = row.effective_item_class() == 6;
        let card_art_url = divination_card_art_url(row);

        let held = self.stash_hover_since.elapsed();
        if held < HOLD_DELAY {
            // Warm Divination Card frame, separator, and artwork during the 3s hold for zero pop-in!
            if is_div_card {
                let _ = self.icons.get_or_request(POE_DIV_CARD_FRAME_URL);
                let _ = self.icons.get_or_request(POE_DIV_CARD_SEP_URL);
                if let Some(ref art_url) = card_art_url {
                    let _ = self.icons.get_or_request(art_url);
                }
            }
            // Passive single timer wakeup: 0% CPU while waiting for the 3-second hold!
            self.stash_hover_pos = pos;
            ctx.request_repaint_after(HOLD_DELAY.saturating_sub(held));
            return;
        }

        let fade_t = ((held - HOLD_DELAY).as_secs_f32() / FADE_IN_SECS).clamp(0.0, 1.0);
        if fade_t < 1.0 {
            ctx.request_repaint();
        }
        let alpha = 1.0 - (1.0 - fade_t).powi(3);

        // Strictly confine floating tooltips inside the STASH VALUATION card bounds
        let screen = ctx.screen_rect().shrink(6.0);
        let bounds = card_bounds.intersect(screen).shrink2(Vec2::new(8.0, 8.0));
        let max_h = bounds.height().max(180.0);
        let max_w = bounds.width().max(220.0);

        let (card_w, card_h, total_w, font_scale) = if is_div_card {
            let avail_card_h = (max_h - 54.0).clamp(220.0, 442.0);
            let w = (avail_card_h * (440.0 / 668.0))
                .round()
                .min(max_w.max(200.0));
            let h = (w * (668.0 / 440.0)).round().min(avail_card_h);
            (w, h, w, 1.0_f32)
        } else {
            let base_plate_w = compute_preferred_stash_tooltip_width(row, max_w);
            let mut plate_w = if same_item && self.stash_hover_width >= base_plate_w {
                self.stash_hover_width.min(max_w.min(740.0))
            } else {
                base_plate_w
            };
            let scale = if same_item && self.stash_hover_scale > 0.1 {
                self.stash_hover_scale
            } else {
                let natural_est_h = estimate_stash_tooltip_height(row, plate_w, 1.0);
                if natural_est_h > max_h - 4.0 {
                    // First expand horizontally (matching the Character tab!) to collapse
                    // wrapped skill descriptions & flavour lines before shrinking font scale.
                    plate_w = (plate_w + 160.0).min(max_w.min(720.0));
                    let widened_est_h = estimate_stash_tooltip_height(row, plate_w, 1.0);
                    if widened_est_h > max_h - 4.0 {
                        plate_w = (plate_w + 160.0).min(max_w.min(740.0));
                        let widest_est_h = estimate_stash_tooltip_height(row, plate_w, 1.0);
                        if widest_est_h > max_h - 4.0 {
                            ((max_h - 10.0) / widest_est_h.max(1.0)).clamp(0.55, 0.96)
                        } else {
                            1.0
                        }
                    } else {
                        1.0
                    }
                } else {
                    1.0
                }
            };
            (plate_w, 0.0, plate_w, scale)
        };

        let est_h = if is_div_card {
            (card_h + 52.0).min(max_h)
        } else if same_item && self.stash_hover_size.y > 40.0 {
            self.stash_hover_size.y.clamp(100.0, max_h)
        } else {
            estimate_stash_tooltip_height(row, total_w, font_scale).clamp(100.0, max_h)
        };

        let mut x = self.stash_hover_pos.x + 22.0;
        if x + total_w > bounds.right() {
            x = self.stash_hover_pos.x - total_w - 18.0;
        }
        x = x.clamp(bounds.left(), (bounds.right() - total_w).max(bounds.left()));
        let max_y = (bounds.bottom() - est_h).max(bounds.top());
        let y = (self.stash_hover_pos.y - 24.0).clamp(bounds.top(), max_y);

        let area_resp = egui::Area::new(egui::Id::new("stash_item_hover_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x.round(), y.round()))
            .constrain_to(bounds)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_min_width(total_w);
                ui.set_max_width(total_w);
                let start_idx = next_shape_idx(ctx, ui.layer_id());
                if is_div_card {
                    let art_url = card_art_url.as_deref().unwrap_or("");
                    self.render_full_divination_card_tooltip(
                        ui, state, row, art_url, div_rate, card_w, card_h,
                    );
                } else {
                    self.render_stash_item_tooltip_plate(
                        ui, state, row, div_rate, total_w, font_scale, false,
                    );
                }
                if alpha < 0.995 {
                    let layer_id = ui.layer_id();
                    ctx.graphics_mut(|g| {
                        if let Some(pl) = g.get_mut(layer_id) {
                            let end_idx = pl.next_idx().0;
                            for idx in start_idx.0..end_idx {
                                pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                                    multiply_shape_opacity(&mut cs.shape, alpha);
                                });
                            }
                        }
                    });
                }
            });
        let measured = area_resp.response.rect.size();
        if measured.x > 60.0 && measured.y > 40.0 {
            self.stash_hover_size = measured;
            if !is_div_card {
                if measured.y > max_h - 1.0 {
                    let next_w = (total_w + 110.0).min(max_w.min(740.0));
                    let ratio = (max_h - 6.0) / measured.y.max(1.0);
                    let next_scale = if next_w > total_w + 12.0 {
                        (font_scale * ratio.max(0.88)).clamp(0.52, 1.0)
                    } else {
                        (font_scale * ratio * 0.975).clamp(0.52, 1.0)
                    };
                    self.stash_hover_width = next_w;
                    self.stash_hover_scale = next_scale;
                    if (next_scale - font_scale).abs() > 0.008 || (next_w - total_w).abs() > 4.0 {
                        ctx.request_repaint();
                    }
                } else {
                    self.stash_hover_width = total_w;
                    self.stash_hover_scale = font_scale;
                }
            }
        }
    }

    /// Renders a full authentic in-game Path of Exile Divination Card (`440x668` official ornate
    /// frame, card art inside the beveled window, inked title ribbon, stack count crest, colored
    /// reward text, official separator, and italic bronze flavour text) with a compact valuation
    /// footer neatly tucked underneath.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_full_divination_card_tooltip(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        row: &PricedItemRow,
        art_url: &str,
        div_rate: f64,
        card_w: f32,
        card_h: f32,
    ) {
        let goal_fallback = (row.tooltip.explicit_mods.is_empty()
            && row.tooltip.flavour_text.is_empty())
        .then(|| {
            state
                .goals
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(&row.name))
        })
        .flatten();

        let stack_text = row
            .tooltip
            .properties
            .iter()
            .find_map(|p| {
                p.strip_prefix("Stack Size:")
                    .or_else(|| p.strip_prefix("stack size:"))
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}", row.quantity));

        let explicit_mods: Vec<String> = if !row.tooltip.explicit_mods.is_empty() {
            row.tooltip.explicit_mods.clone()
        } else if let Some(g) = goal_fallback {
            g.explicit_mods.clone()
        } else {
            Vec::new()
        };
        let flavour_lines: Vec<String> = if !row.tooltip.flavour_text.is_empty() {
            row.tooltip.flavour_text.clone()
        } else if let Some(g) = goal_fallback.filter(|g| !g.flavour_text.is_empty()) {
            vec![g.flavour_text.clone()]
        } else {
            Vec::new()
        };

        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let s = card_w / 440.0;

        ui.vertical(|ui| {
            ui.set_min_width(card_w);
            ui.set_max_width(card_w);
            ui.spacing_mut().item_spacing.y = 5.0;

            let (card_rect, _) =
                ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::hover());
            let sub = |x: f32, y: f32, w: f32, h: f32| -> egui::Rect {
                egui::Rect::from_min_size(
                    egui::pos2(card_rect.left() + x * s, card_rect.top() + y * s),
                    Vec2::new(w * s, h * s),
                )
            };

            // Soft ambient drop shadow behind the ornate card
            ui.painter().rect_filled(
                card_rect.translate(Vec2::new(0.0, 5.0)).expand(2.0),
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(0, 0, 0, 130),
            );

            // 1. Card artwork inside GGG's official `26, 56, 390x280` art recess
            let art_rect = sub(26.0, 56.0, 390.0, 280.0);
            ui.painter()
                .rect_filled(art_rect, CornerRadius::ZERO, Color32::from_rgb(22, 22, 24));
            if !art_url.is_empty() {
                if let Some(tex) = self.icons.get_or_request(art_url) {
                    ui.painter_at(art_rect)
                        .image(tex.id(), art_rect, uv, Color32::WHITE);
                }
            }

            // 2. Official in-game Divination Card ornate frame (`440x668` alpha cutout)
            if let Some(frame_tex) = self.icons.get_or_request(POE_DIV_CARD_FRAME_URL) {
                ui.painter()
                    .image(frame_tex.id(), card_rect, uv, Color32::WHITE);
            } else {
                // Clean offline vector fallback preserving exact PoE card structure
                let lower_bg = sub(10.0, 326.0, 420.0, 332.0);
                ui.painter().rect_filled(
                    lower_bg,
                    CornerRadius::same(2),
                    Color32::from_rgb(16, 15, 18),
                );
                let ribbon = sub(16.0, 14.0, 408.0, 42.0);
                ui.painter().rect_filled(
                    ribbon,
                    CornerRadius::same(2),
                    Color32::from_rgb(198, 186, 160),
                );
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(3),
                    Stroke::new(2.0_f32, Color32::from_rgb(122, 108, 86)),
                    egui::StrokeKind::Inside,
                );
                let stack_bg = sub(42.0, 309.0, 70.0, 38.0);
                ui.painter().rect(
                    stack_bg,
                    CornerRadius::same(2),
                    Color32::from_rgb(14, 14, 18),
                    Stroke::new(1.2_f32, Color32::from_rgb(142, 126, 98)),
                    egui::StrokeKind::Inside,
                );
            }

            // 3. Card Title inked on the top parchment ribbon (`top: 14, h: 42`)
            let header_rect = sub(34.0, 14.0, 372.0, 42.0);
            let mut title_job = egui::text::LayoutJob::single_section(
                row.name.clone(),
                egui::TextFormat {
                    font_id: Self::font_poe_smallcaps((19.5 * s).clamp(11.0, 14.5)),
                    color: Color32::from_rgb(12, 10, 8),
                    ..Default::default()
                },
            );
            title_job.halign = egui::Align::Center;
            title_job.wrap.max_width = header_rect.width();
            let title_g = ui.painter().layout_job(title_job);
            ui.painter_at(header_rect).galley(
                egui::pos2(
                    header_rect.center().x,
                    header_rect.center().y - title_g.size().y * 0.5,
                ),
                title_g,
                Color32::from_rgb(12, 10, 8),
            );

            // 4. Stack Size crest badge (`left: 42, top: 309, 70x38`)
            let stack_rect = sub(42.0, 309.0, 70.0, 38.0);
            let mut stack_job = egui::text::LayoutJob::single_section(
                stack_text,
                egui::TextFormat {
                    font_id: Self::font_poe_smallcaps((15.5 * s).clamp(9.5, 12.0)),
                    color: Color32::WHITE,
                    ..Default::default()
                },
            );
            stack_job.halign = egui::Align::Center;
            let stack_g = ui.painter().layout_job(stack_job);
            ui.painter_at(stack_rect).galley(
                egui::pos2(
                    stack_rect.center().x,
                    stack_rect.center().y - stack_g.size().y * 0.5,
                ),
                stack_g,
                Color32::WHITE,
            );

            // 5. Lower Card Face (`left: 36, top: 350, 368x282`): Reward + Separator + Flavour
            let face_rect = sub(36.0, 350.0, 368.0, 282.0);
            let face_max_w = (face_rect.width() - 12.0).max(100.0);
            let flavour_joined = flavour_lines.join("\n");
            let has_reward = !row.tooltip.card_reward_raw.is_empty() || !explicit_mods.is_empty();
            let has_flavour = !flavour_joined.is_empty();
            let sep_h = (3.0 * s).max(2.0);

            let build_face_galleys = |font_scale: f32| {
                let reward_font =
                    Self::font_poe_smallcaps((16.5 * s * font_scale).clamp(9.5, 13.0));
                let flavour_font = Self::font_poe_italic((15.5 * s * font_scale).clamp(9.0, 12.5));

                let reward_g = has_reward.then(|| {
                    let mut job = egui::text::LayoutJob {
                        halign: egui::Align::Center,
                        ..Default::default()
                    };
                    job.wrap.max_width = face_max_w;
                    if !row.tooltip.card_reward_raw.is_empty() {
                        for (idx, raw_line) in row.tooltip.card_reward_raw.iter().enumerate() {
                            if idx > 0 {
                                job.append(
                                    "\n",
                                    0.0,
                                    egui::TextFormat {
                                        font_id: reward_font.clone(),
                                        color: Color32::from_rgb(199, 114, 52),
                                        ..Default::default()
                                    },
                                );
                            }
                            append_poe_markup_line(
                                &mut job,
                                raw_line,
                                &reward_font,
                                Color32::from_rgb(199, 114, 52),
                            );
                        }
                    } else {
                        for (idx, line) in explicit_mods.iter().enumerate() {
                            if idx > 0 {
                                job.append(
                                    "\n",
                                    0.0,
                                    egui::TextFormat {
                                        font_id: reward_font.clone(),
                                        color: Color32::from_rgb(199, 114, 52),
                                        ..Default::default()
                                    },
                                );
                            }
                            let col = infer_div_card_line_color(line);
                            job.append(
                                line,
                                0.0,
                                egui::TextFormat {
                                    font_id: reward_font.clone(),
                                    color: col,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                    ui.painter().layout_job(job)
                });

                let flavour_g = has_flavour.then(|| {
                    let mut job = egui::text::LayoutJob::single_section(
                        flavour_joined.clone(),
                        egui::TextFormat {
                            font_id: flavour_font,
                            color: Color32::from_rgb(175, 96, 37),
                            ..Default::default()
                        },
                    );
                    job.halign = egui::Align::Center;
                    job.wrap.max_width = face_max_w;
                    ui.painter().layout_job(job)
                });
                (reward_g, flavour_g)
            };

            // Auto-fit font scale slightly for rare ultra-verbose cards so nothing ever clips the stone frame
            let mut chosen = build_face_galleys(1.0);
            for scale_try in [0.88_f32, 0.78_f32] {
                let rh = chosen.0.as_ref().map(|g| g.size().y).unwrap_or(0.0);
                let fh = chosen.1.as_ref().map(|g| g.size().y).unwrap_or(0.0);
                let needed = rh
                    + fh
                    + if has_reward && has_flavour {
                        sep_h + 24.0
                    } else {
                        8.0
                    };
                if needed <= face_rect.height() - 10.0 {
                    break;
                }
                chosen = build_face_galleys(scale_try);
            }

            let (reward_g, flavour_g) = chosen;
            let rh = reward_g.as_ref().map(|g| g.size().y).unwrap_or(0.0);
            let fh = flavour_g.as_ref().map(|g| g.size().y).unwrap_or(0.0);
            let show_sep = has_reward && has_flavour;
            let gap = if show_sep {
                ((face_rect.height() - rh - fh - sep_h) / 3.8).clamp(8.0, 24.0)
            } else {
                0.0
            };
            let content_h = rh + fh + if show_sep { sep_h + gap * 2.0 } else { 0.0 };
            let mut cur_y = face_rect.top() + ((face_rect.height() - content_h) * 0.46).max(6.0);
            let fp = ui.painter_at(face_rect);

            if let Some(rg) = reward_g {
                fp.galley(
                    egui::pos2(face_rect.center().x, cur_y),
                    rg,
                    Color32::from_rgb(199, 114, 52),
                );
                cur_y += rh;
            }
            if show_sep {
                cur_y += gap;
                let sep_w = (256.0 * s).min(face_rect.width() - 16.0);
                let sep_r = egui::Rect::from_center_size(
                    egui::pos2(face_rect.center().x, cur_y + sep_h * 0.5),
                    Vec2::new(sep_w, sep_h),
                );
                if let Some(sep_tex) = self.icons.get_or_request(POE_DIV_CARD_SEP_URL) {
                    fp.image(sep_tex.id(), sep_r, uv, Color32::WHITE);
                } else {
                    fp.line_segment(
                        [
                            egui::pos2(sep_r.left(), sep_r.center().y),
                            egui::pos2(sep_r.right(), sep_r.center().y),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(180, 160, 120, 140)),
                    );
                }
                cur_y += sep_h + gap;
            }
            if let Some(fg) = flavour_g {
                fp.galley(
                    egui::pos2(face_rect.center().x, cur_y),
                    fg,
                    Color32::from_rgb(175, 96, 37),
                );
            }

            // 6. Compact obsidian valuation footer tucked directly beneath the card
            let unit_s = format_chaos_or_div(row.unit_chaos, div_rate);
            let total_s = format_chaos_or_div(row.total_chaos, div_rate);
            let trend_s = row
                .change_7d_pct
                .map(|p| {
                    if p >= 0.0 {
                        format!("  |  7d +{p:.0}%")
                    } else {
                        format!("  |  7d {p:.0}%")
                    }
                })
                .unwrap_or_default();

            let lang = state.config.language;
            let qty_s = row.quantity.to_string();
            let cat_disp = t_category(lang, &row.category);
            egui::Frame::new()
                .fill(Color32::from_rgb(8, 10, 14))
                .corner_radius(CornerRadius::same(2))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(120, 112, 92, 165),
                ))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
                })
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width((card_w - 22.0).max(100.0));
                    ui.set_max_width((card_w - 22.0).max(100.0));
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.5;
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "tooltip.unit_total_footer",
                                &[
                                    ("unit", &unit_s),
                                    ("qty", &qty_s),
                                    ("total", &total_s),
                                    ("trend", &trend_s),
                                ],
                            ))
                            .font(Self::font_mono(10.0))
                            .color(ACCENT_GOLD),
                        );
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "tooltip.tab_footer",
                                &[("tab", &row.source_tab), ("cat", &cat_disp)],
                            ))
                            .font(FontId::proportional(9.5))
                            .color(TEXT_MUTED),
                        );
                    });
                });
        });
    }

    /// Renders an authentic in-game Path of Exile hover tooltip plate for a Stash item:
    /// official 3-piece GGG rarity header artwork, tapered ornate separators, `Fontin-SmallCaps`
    /// typography, live GGG item properties/requirements/mods/flavour (with clean fallbacks),
    /// and a restrained valuation footer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_stash_item_tooltip_plate(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        row: &PricedItemRow,
        div_rate: f64,
        plate_w: f32,
        font_scale: f32,
        has_side_card_art: bool,
    ) {
        let lang = state.config.language;
        let style = TooltipPlateStyle::stash(font_scale);
        let item_class = row.effective_item_class();

        // Borrow rich cached poedb details from Goals when live mods haven't been synced yet
        let goal_fallback = (row.tooltip.explicit_mods.is_empty()
            && row.tooltip.implicit_mods.is_empty())
        .then(|| {
            state
                .goals
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(&row.name))
        })
        .flatten();

        let mut prop_lines: Vec<crate::poe_api::StyledTooltipLine> =
            if !row.tooltip.styled_properties.is_empty() {
                row.tooltip.styled_properties.clone()
            } else if !row.tooltip.properties.is_empty() {
                row.tooltip
                    .properties
                    .iter()
                    .map(|p| crate::poe_api::style_plain_property_line(p))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else if let Some(g) = goal_fallback {
                g.properties
                    .iter()
                    .map(|p| crate::poe_api::style_plain_property_line(p))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
        let legacy_ilvl_line = extract_ilvl_from_styled_props(&mut prop_lines);

        if prop_lines.is_empty() {
            if item_class == 15 {
                prop_lines.push(crate::poe_api::style_plain_property_line("Viscera"));
            }
            if matches!(item_class, 5 | 6) || row.quantity > 1 {
                let qs = row.quantity.to_string();
                prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.stack_size",
                    &[("qty", &qs)],
                )));
            }
            if let Some(lv) = row.gem_level {
                let lvs = lv.to_string();
                prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.level",
                    &[("lv", &lvs)],
                )));
                let q = row.gem_quality.unwrap_or(0);
                if q > 0 {
                    let qs = q.to_string();
                    prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                        lang,
                        "tooltip.quality",
                        &[("q", &qs)],
                    )));
                } else {
                    prop_lines.push(crate::poe_api::style_plain_property_line(t(
                        lang,
                        "tooltip.quality_zero",
                    )));
                }
            }
            if let Some(tier) = row.map_tier {
                let ts = tier.to_string();
                prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.map_tier",
                    &[("tier", &ts)],
                )));
            }
            if let Some(ref hint) = row.map_hint {
                prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.influence_type",
                    &[("hint", hint)],
                )));
            }
            if row.links >= 4 {
                let ls = row.links.to_string();
                prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.sockets_link",
                    &[("links", &ls)],
                )));
            }
        } else if item_class == 4 {
            if let Some(q) = row.gem_quality.filter(|&q| q > 0) {
                if !prop_lines.iter().any(|p| {
                    crate::poe_api::styled_line_to_plain(p)
                        .to_ascii_lowercase()
                        .starts_with("quality")
                }) {
                    let qs = q.to_string();
                    prop_lines.push(crate::poe_api::style_plain_property_line(&tf(
                        lang,
                        "tooltip.quality",
                        &[("q", &qs)],
                    )));
                }
            }
        }

        let ilvl_line: Option<crate::poe_api::StyledTooltipLine> =
            if row.ilvl > 0 && !matches!(item_class, 4..=6) {
                let is = row.ilvl.to_string();
                Some(crate::poe_api::style_plain_property_line(&tf(
                    lang,
                    "tooltip.item_level",
                    &[("ilvl", &is)],
                )))
            } else {
                legacy_ilvl_line
            };

        let req_lines: Vec<crate::poe_api::StyledTooltipLine> =
            if !row.tooltip.styled_requirements.is_empty() {
                row.tooltip.styled_requirements.clone()
            } else if !row.tooltip.requirements.is_empty() {
                row.tooltip
                    .requirements
                    .iter()
                    .map(|r| crate::poe_api::style_plain_requirement_line(r))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else if let Some(lv) = goal_fallback.and_then(|g| g.level_required) {
                let lvs = lv.to_string();
                vec![crate::poe_api::style_plain_requirement_line(&tf(
                    lang,
                    "tooltip.requires_level",
                    &[("lv", &lvs)],
                ))]
            } else {
                Vec::new()
            };
        let implicit_mods: Vec<String> = if !row.tooltip.implicit_mods.is_empty() {
            row.tooltip.implicit_mods.clone()
        } else if item_class == 15 && !row.variant_label.is_empty() {
            row.variant_label
                .split(" / ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        } else if let Some(g) = goal_fallback {
            g.implicit_mods.clone()
        } else {
            Vec::new()
        };
        let explicit_mods: &[String] = if !row.tooltip.explicit_mods.is_empty() {
            &row.tooltip.explicit_mods
        } else if let Some(g) = goal_fallback {
            &g.explicit_mods
        } else {
            &[]
        };
        let flavour_lines: Vec<String> = if !row.tooltip.flavour_text.is_empty() {
            row.tooltip.flavour_text.clone()
        } else if let Some(g) = goal_fallback.filter(|g| !g.flavour_text.is_empty()) {
            vec![g.flavour_text.clone()]
        } else {
            Vec::new()
        };
        let descr_text: String = if !row.tooltip.descr_text.is_empty() {
            row.tooltip.descr_text.clone()
        } else if item_class == 15 && row.tooltip.implicit_mods.is_empty() {
            if !row.variant_label.is_empty() {
                t(lang, "tooltip.mod_template_note").to_string()
            } else {
                t(lang, "tooltip.implicit_multi_note").to_string()
            }
        } else if let Some(g) = goal_fallback.filter(|g| !g.description.is_empty()) {
            g.description.clone()
        } else {
            String::new()
        };

        let header_title = if !row.tooltip.display_title_override.is_empty() {
            row.tooltip.display_title_override.as_str()
        } else {
            row.name.as_str()
        };
        let sub_base = if !row.tooltip.display_title_override.is_empty() {
            ""
        } else if !row.base_type.is_empty() && !row.base_type.eq_ignore_ascii_case(header_title) {
            row.base_type.as_str()
        } else {
            ""
        };
        let mut flag_lines: Vec<(String, Color32)> = Vec::new();
        if !row.identified {
            flag_lines.push((t(lang, "tooltip.unidentified").to_string(), POE_CORRUPT_COL));
        }
        if row.tooltip.twice_corrupted {
            flag_lines.push((
                t(lang, "tooltip.twice_corrupted").to_string(),
                POE_CORRUPT_COL,
            ));
        } else if row.corrupted {
            flag_lines.push((t(lang, "tooltip.corrupted").to_string(), POE_CORRUPT_COL));
        }

        let plate_data = ItemTooltipPlateData {
            item_class,
            header_title,
            sub_base,
            top_icon_url: (!has_side_card_art).then_some(row.icon.as_str()),
            prop_lines: &prop_lines,
            ilvl_line: ilvl_line.as_ref(),
            req_lines: &req_lines,
            sec_descr_text: &row.tooltip.sec_descr_text,
            enchant_mods: &row.tooltip.enchant_mods,
            implicit_mods: &implicit_mods,
            utility_mods: &row.tooltip.utility_mods,
            fractured_mods: &row.tooltip.fractured_mods,
            explicit_mods,
            crafted_mods: &row.tooltip.crafted_mods,
            veiled_mods: &row.tooltip.veiled_mods,
            crucible_mods: &row.tooltip.crucible_mods,
            hybrid_title: &row.tooltip.hybrid_title,
            styled_hybrid_properties: &row.tooltip.styled_hybrid_properties,
            hybrid_properties: &row.tooltip.hybrid_properties,
            hybrid_sec_descr: &row.tooltip.hybrid_sec_descr,
            hybrid_explicit_mods: &row.tooltip.hybrid_explicit_mods,
            flag_lines: &flag_lines,
            flavour_lines: &flavour_lines,
            descr_text: &descr_text,
        };

        render_item_tooltip_plate_shared(
            ui,
            &mut self.icons,
            plate_w,
            style,
            &plate_data,
            |ui, icons, has_section, paint_sep| {
                // Restrained market valuation footer
                if has_section {
                    paint_sep(ui, icons);
                }
                let unit_s = format_chaos_or_div(row.unit_chaos, div_rate);
                let total_s = format_chaos_or_div(row.total_chaos, div_rate);
                let trend_s = row
                    .change_7d_pct
                    .map(|p| {
                        if p >= 0.0 {
                            format!("  |  7d +{p:.0}%")
                        } else {
                            format!("  |  7d {p:.0}%")
                        }
                    })
                    .unwrap_or_default();
                let qty_s = row.quantity.to_string();
                let cat_disp = t_category(lang, &row.category);
                ui.label(
                    RichText::new(tf(
                        lang,
                        "tooltip.unit_total_footer",
                        &[
                            ("unit", &unit_s),
                            ("qty", &qty_s),
                            ("total", &total_s),
                            ("trend", &trend_s),
                        ],
                    ))
                    .font(Self::font_mono(style.fs(10.5)))
                    .color(ACCENT_GOLD),
                );
                ui.label(
                    RichText::new(tf(
                        lang,
                        "tooltip.tab_footer",
                        &[("tab", &row.source_tab), ("cat", &cat_disp)],
                    ))
                    .font(FontId::proportional(style.fs(10.0)))
                    .color(TEXT_MUTED),
                );
            },
        );
    }


    /// Renders an authentic in-game Path of Exile item tooltip plate unified 1:1 with the Stash
    /// item tooltip: official 3-piece GGG rarity header artwork, tapered ornate separators,
    /// `Fontin-SmallCaps` typography, enchant lavender, gem teal, PoE mod blue (`#8888ff`),
    /// Foulborn mutated amethyst-violet, crimson `Corrupted`, `#af6025` flavour text, and
    /// italic usage description.
    pub(super) fn render_poe_item_tooltip(
        &mut self,
        ui: &mut egui::Ui,
        lang: AppLanguage,
        goal: &TrackedGoal,
        unit_chaos: f64,
        div_rate: f64,
        change_7d: Option<f64>,
    ) {
        let item_class = goal.effective_item_class();
        let (title_col, border_col, header_bg) = poe_rarity_palette(item_class);
        let poe_mod_blue = POE_MOD_BLUE;
        let poe_enchant_col = POE_ENCHANT_COL;
        let poe_gem_desc_col = POE_GEM_DESC_COL;
        let poe_mutated_col = Color32::from_rgb(206, 152, 246);
        let poe_div_reward_col = Color32::from_rgb(199, 114, 52);
        let poe_flavour_col = POE_FLAVOUR_COL;
        let poe_corrupt_col = POE_CORRUPT_COL;
        let poe_prop_col = Color32::from_rgb(142, 142, 150);

        let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
            paint_poe_tooltip_sep(ui, icons, item_class, border_col, 4.0, 10.0);
        };

        egui::Frame::new()
            .fill(POE_BG)
            .corner_radius(CornerRadius::same(2))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    border_col.r(),
                    border_col.g(),
                    border_col.b(),
                    185,
                ),
            ))
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                let plate_w = ui.available_width().max(140.0);
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);

                // Authentic 1-line vs 2-line PoE header: only Unique/Rare items with a real baseType
                // (never raw exchange category codes like `"Currency"` or gem variants like `"20/20"`)
                // use a double-line header.
                let is_generic_cat_label = matches!(
                    goal.base_type.trim(),
                    "" | "Currency"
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
                        | "Runegraft"
                        | "AllflameEmber"
                        | "EnshroudingCrystal"
                        | "Ducat"
                        | "Astrolabe"
                        | "Thread"
                        | "Fragments"
                        | "Runes"
                        | "SoulCores"
                        | "Essences"
                        | "Delirium"
                        | "Breach"
                        | "Expedition"
                        | "Ritual"
                        | "UncutGems"
                        | "LineageSupportGems"
                        | "Abyss"
                        | "Idols"
                        | "Verisium"
                );
                let sub_base = if ((matches!(item_class, 2 | 3) && !is_generic_cat_label)
                    || (goal.raw_category == "ScryingOrb" && !goal.base_type.is_empty()))
                    && !goal.base_type.eq_ignore_ascii_case(&goal.name)
                {
                    goal.base_type.as_str()
                } else {
                    ""
                };
                paint_poe_tooltip_header(
                    ui,
                    &mut self.icons,
                    plate_w,
                    item_class,
                    title_col,
                    border_col,
                    header_bg,
                    &goal.name,
                    sub_base,
                    16.5,
                    13.5,
                    46.0,
                    32.0,
                    2.0,
                    14.0,
                    54.0,
                    36.0,
                );

                // Inner body: authentic Fontin-SmallCaps & tapered ornate GGG separators
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 24.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.5;

                            // Centered transparent official PoE item artwork
                            if !goal.icon.is_empty() && !goal.icon.contains("Hidden1x1") {
                                let (art_r, _) = ui.allocate_exact_size(
                                    Vec2::new(56.0, 38.0),
                                    egui::Sense::hover(),
                                );
                                self.icons
                                    .paint_icon_in_rect(ui.painter(), art_r, &goal.icon);
                                ui.add_space(4.0);
                            }

                            // Properties separated cleanly from Requirements & Corrupted footer
                            let mut has_meta = false;
                            let mut legacy_corrupted_prop = false;
                            let mut goal_prop_lines: Vec<crate::poe_api::StyledTooltipLine> = goal
                                .properties
                                .iter()
                                .filter(|p| {
                                    if p.trim().eq_ignore_ascii_case("Corrupted") {
                                        legacy_corrupted_prop = true;
                                        false
                                    } else {
                                        true
                                    }
                                })
                                .map(|p| crate::poe_api::style_plain_property_line(p))
                                .filter(|l| !l.is_empty())
                                .collect();
                            let goal_ilvl_line =
                                extract_ilvl_from_styled_props(&mut goal_prop_lines);
                            for prop in &goal_prop_lines {
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        prop,
                                        Self::font_poe_smallcaps(12.5),
                                    ))
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            // Concise, non-redundant Variant line (strips duplicated baseType suffix
                            // and suppresses internal poe.ninja bucket tags already shown elsewhere)
                            let compact_variant = Self::clean_goal_variant_for_tooltip(goal);
                            if !compact_variant.is_empty() {
                                let var_line = crate::poe_api::style_plain_property_line(&tf(
                                    lang,
                                    "tooltip.variant",
                                    &[("val", &compact_variant)],
                                ));
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        &var_line,
                                        Self::font_poe_smallcaps(12.5),
                                    ))
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            if goal_ilvl_line.is_some() || goal.level_required.is_some() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if let Some(ref ilvl) = goal_ilvl_line {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            ilvl,
                                            Self::font_poe_smallcaps(12.5),
                                        ))
                                        .wrap(),
                                    );
                                }
                                if let Some(lv) = goal.level_required {
                                    let lvs = lv.to_string();
                                    let req_line = crate::poe_api::style_plain_requirement_line(
                                        &tf(lang, "tooltip.requires_level", &[("lv", &lvs)]),
                                    );
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            &req_line,
                                            Self::font_poe_smallcaps(13.0),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.enchant_mods.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &goal.enchant_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(13.0))
                                                .color(poe_enchant_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.sec_descr.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(crate::poe_api::strip_poe_markup(
                                            &goal.sec_descr,
                                        ))
                                        .font(Self::font_poe_smallcaps(12.5))
                                        .color(poe_gem_desc_col),
                                    )
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            if !goal.implicit_mods.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &goal.implicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(13.0))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.explicit_mods.is_empty() || !goal.mutated_mods.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                let exp_col = if item_class == 6 {
                                    poe_div_reward_col
                                } else {
                                    poe_mod_blue
                                };
                                for m in &goal.explicit_mods {
                                    let clean_m = crate::poe_api::strip_poe_markup(m);
                                    let col = if item_class == 6
                                        && clean_m.eq_ignore_ascii_case("Corrupted")
                                    {
                                        poe_corrupt_col
                                    } else {
                                        exp_col
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_m)
                                                .font(Self::font_poe_smallcaps(13.0))
                                                .color(col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &goal.mutated_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(13.0))
                                                .color(poe_mutated_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if goal.corrupted || legacy_corrupted_prop {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(t(lang, "tooltip.corrupted"))
                                        .font(Self::font_poe_smallcaps(13.0))
                                        .color(poe_corrupt_col),
                                );
                                has_meta = true;
                            }

                            if !goal.flavour_text.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&goal.flavour_text)
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(poe_flavour_col),
                                    )
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            if !goal.description.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&goal.description)
                                            .font(Self::font_poe_italic(12.0))
                                            .color(poe_prop_col),
                                    )
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            // Clean fallback ONLY when an item has zero hydrated PoE details at all
                            let has_any_poe_body = !goal.enchant_mods.is_empty()
                                || !goal.implicit_mods.is_empty()
                                || !goal.explicit_mods.is_empty()
                                || !goal.mutated_mods.is_empty()
                                || !goal.sec_descr.is_empty()
                                || !goal.description.is_empty()
                                || !goal.flavour_text.is_empty();
                            if !has_any_poe_body {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if goal.tooltip_rev < crate::goals::GOAL_TOOLTIP_REV {
                                    ui.label(
                                        RichText::new(t(lang, "tooltip.loading"))
                                            .font(Self::font_poe_italic(12.0))
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    let is_poe2 = self.game_mode == GameMode::Poe2;
                                    let base_sfx = if is_poe2 { "ex" } else { "c" };
                                    let fmt_val =
                                        format_goal_currency(unit_chaos, div_rate, is_poe2);
                                    let raw_s = format!("{unit_chaos:.1}");
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "tooltip.unit_price",
                                            &[
                                                ("val", &fmt_val),
                                                ("raw", &raw_s),
                                                ("sfx", base_sfx),
                                            ],
                                        ))
                                        .font(Self::font_poe_smallcaps(12.5))
                                        .color(if is_poe2 { POE2_ACCENT } else { ACCENT_GOLD }),
                                    );
                                    if let Some(pct) = change_7d {
                                        let sign = if pct > 0.0 { "+" } else { "" };
                                        let col = if pct > 0.5 {
                                            ACCENT_GREEN
                                        } else if pct < -0.5 {
                                            ACCENT_RED
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let pct_s = format!("{pct:.1}");
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "tooltip.change_7d",
                                                &[("sign", sign), ("pct", &pct_s)],
                                            ))
                                            .font(Self::font_poe_smallcaps(12.0))
                                            .color(col),
                                        );
                                    }
                                }
                            }
                        });
                    });
            });
    }

}
