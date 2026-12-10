//! Overview dashboard tab, Top Holdings virtual table, and Currency Rates KPI card & popup.

use super::*;

impl PoeWealthApp {
    /// Shared `ASSET ALLOCATION` card used by both PoE 1 and PoE 2 Overview tabs.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_asset_allocation_card(
        ui: &mut egui::Ui,
        lang: AppLanguage,
        width: f32,
        height: f32,
        category_totals: &[(String, f64)],
        total_val: f64,
        max_rows: usize,
        empty_top_pad: f32,
        empty_msg: &str,
        accent: Color32,
        format_val: impl Fn(f64) -> String,
    ) {
        column_card(ui, width, height, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.set_min_height(22.0);
                ui.label(
                    RichText::new(t(lang, "overview.asset_allocation"))
                        .font(Self::font_semibold(10.5))
                        .color(TEXT_MUTED),
                );
            });
            ui.add_space(10.0);

            if category_totals.is_empty() {
                ui.add_space(empty_top_pad);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(empty_msg).color(TEXT_MUTED));
                });
            } else {
                let denom = total_val.max(1.0);
                let rows: Vec<_> = category_totals.iter().take(max_rows).collect();
                for (idx, (cat, val)) in rows.iter().enumerate() {
                    let share = (*val / denom).clamp(0.0, 1.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            right_aligned_slot(ui, 30.0, 16.0, |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0}%", share * 100.0))
                                        .font(Self::font_mono(11.0))
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.label(
                                RichText::new(format_val(*val))
                                    .font(Self::font_mono(11.5))
                                    .color(accent),
                            );
                            ui.add_space(8.0);
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(t_category(lang, cat))
                                                .font(FontId::proportional(12.0))
                                                .color(TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        });
                    });
                    ui.add_space(4.0);
                    let (bar_r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 4.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(bar_r, CornerRadius::same(2), BORDER_SUBTLE);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            bar_r.min,
                            Vec2::new((bar_r.width() * share as f32).max(2.0), 4.0),
                        ),
                        CornerRadius::same(2),
                        category_color(cat),
                    );
                    if idx + 1 < rows.len() {
                        ui.add_space(10.0);
                    }
                }
            }
        });
    }

    /// Configurable 1-3 pair icon-based Currency Rates KPI card (exact 104px height matching peer KPI cards).
    pub(super) fn render_currency_rates_card(&mut self, ui: &mut egui::Ui, state: &TrackerState, width: f32) {
        let pairs: Vec<CurrencyRatePair> = if state.config.currency_rate_pairs.is_empty() {
            default_currency_rate_pairs()
        } else {
            state
                .config
                .currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        self.render_currency_rates_card_themed(
            ui,
            state.config.language,
            width,
            ModeTheme::poe1(),
            &pairs,
            |icons, p, rect, currency| {
                let url = state.prices.currency_icon_url(currency);
                icons.paint_icon_in_rect(p, rect, &url);
            },
            |base, quote| state.prices.convert_currency(base, quote).map(format_rate_value),
        );
    }

    /// Shared themed Currency Rates KPI card used by both PoE 1 (`ModeTheme::poe1()`)
    /// and PoE 2 (`ModeTheme::poe2()`), keeping Row 2 icons and Row 3 rates pixel-aligned
    /// with peer KPI cards.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_currency_rates_card_themed(
        &mut self,
        ui: &mut egui::Ui,
        lang: AppLanguage,
        width: f32,
        theme: ModeTheme,
        pairs: &[CurrencyRatePair],
        mut paint_icon: impl FnMut(&mut IconCache, &egui::Painter, egui::Rect, &str),
        resolve_rate: impl Fn(&str, &str) -> Option<String>,
    ) {
        let count = pairs.len().clamp(1, 3);
        let mut toggle_open = false;
        let mut edit_rect = egui::Rect::NOTHING;
        let mut card_right = 0.0_f32;
        let mut card_bottom = 0.0_f32;

        column_card(ui, width, 104.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let inner_w = ui.available_width();
            let card_rect_approx = ui.max_rect();
            card_right = card_rect_approx.right() + 14.0;
            card_bottom = ui.cursor().top() + 74.0 + 16.0;

            // Header row: eyebrow + subtle clickable Edit trigger (exact 16px)
            let lbl = if self.rates_picker_open {
                t(lang, "common.done").to_uppercase()
            } else {
                t(lang, "common.edit").to_uppercase()
            };
            let rates_hdr = t(lang, "overview.currency_rates");
            let (hdr_sz, _, _) = fit_paired_font_size(
                ui.painter(),
                rates_hdr,
                &lbl,
                8.0,
                inner_w,
                Self::font_semibold,
                10.0,
                8.0,
            );
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 16.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(rates_hdr)
                            .font(Self::font_semibold(hdr_sz))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let font = Self::font_semibold(hdr_sz);
                        let galley =
                            ui.painter()
                                .layout_no_wrap(lbl.clone(), font.clone(), TEXT_MUTED);
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(galley.size().x + 4.0, 16.0),
                            egui::Sense::click(),
                        );
                        let active_vis = self.rates_picker_open || resp.hovered();
                        let col = if active_vis { theme.accent } else { TEXT_MUTED };
                        ui.painter()
                            .text(r.center(), egui::Align2::CENTER_CENTER, &lbl, font, col);
                        if active_vis {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().line_segment(
                                [
                                    egui::pos2(r.left() + 2.0, r.bottom() - 1.0),
                                    egui::pos2(r.right() - 2.0, r.bottom() - 1.0),
                                ],
                                Stroke::new(1.0_f32, col),
                            );
                        }
                        edit_rect = r;
                        if resp.clicked() {
                            toggle_open = true;
                        }
                    });
                },
            );

            ui.add_space(4.0);

            // Side-by-side icon-driven conversion columns (54px -> 16 + 4 + 54 = 74px inner = 104px outer):
            // - Icon band (`y = 20..56`, center `38.0`): large anti-aliased orb icons aligned on Row 2 midline
            // - Rate row (`y = 58..74`, center `66.0`): exact Row 3 baseline & 11pt `TEXT_SECONDARY` typography
            //   matching `NET WORTH`, `LAST SNAPSHOT`, and `ACTIVE GOAL` bottom captions.
            let sep_w = if count > 1 {
                if inner_w >= 230.0 { 6.0 } else { 5.0 }
            } else {
                0.0
            };
            let slot_w = ((inner_w - sep_w * (count - 1) as f32) / count as f32)
                .floor()
                .max(38.0);
            let slot_h = 54.0_f32;
            let (raw_ic_sz, arrow_w) = if count == 1 {
                (36.0_f32, 15.0_f32)
            } else if count == 2 {
                (36.0, 13.0)
            } else if slot_w >= 84.0 {
                (34.0, 11.0)
            } else if slot_w >= 64.0 {
                (30.0, 9.0)
            } else {
                (26.0, 7.5)
            };
            let ic_sz = raw_ic_sz
                .min(((slot_w - arrow_w - 3.0) * 0.5).floor())
                .clamp(16.0, 36.0);

            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, slot_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (idx, pair) in pairs.iter().enumerate() {
                        if idx > 0 {
                            let (sr, _) = ui.allocate_exact_size(
                                Vec2::new(sep_w, slot_h),
                                egui::Sense::hover(),
                            );
                            ui.painter().line_segment(
                                [
                                    egui::pos2(sr.center().x, sr.top() + 4.0),
                                    egui::pos2(sr.center().x, sr.bottom() - 2.0),
                                ],
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                            );
                        }

                        let (slot, slot_resp) =
                            ui.allocate_exact_size(Vec2::new(slot_w, slot_h), egui::Sense::hover());
                        let p = ui.painter_at(slot);

                        let icon_y = slot.top() + 18.0;
                        let total_ic_w = ic_sz * 2.0 + arrow_w;
                        let start_x = slot.center().x - total_ic_w * 0.5;
                        let base_r = egui::Rect::from_center_size(
                            egui::pos2(start_x + ic_sz * 0.5, icon_y),
                            Vec2::splat(ic_sz),
                        );
                        let quote_r = egui::Rect::from_center_size(
                            egui::pos2(start_x + ic_sz + arrow_w + ic_sz * 0.5, icon_y),
                            Vec2::splat(ic_sz),
                        );

                        paint_icon(&mut self.icons, &p, base_r, &pair.base);
                        paint_icon(&mut self.icons, &p, quote_r, &pair.quote);

                        // Crisp vector right-arrow between currency icons
                        let ax = start_x + ic_sz + arrow_w * 0.5;
                        let half_len = (arrow_w * 0.28).clamp(2.2, 4.2);
                        let arr_col = TEXT_MUTED;
                        p.line_segment(
                            [
                                egui::pos2(ax - half_len, icon_y),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.25_f32, arr_col),
                        );
                        p.line_segment(
                            [
                                egui::pos2(ax + half_len - 2.5, icon_y - 2.4),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.25_f32, arr_col),
                        );
                        p.line_segment(
                            [
                                egui::pos2(ax + half_len - 2.5, icon_y + 2.4),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.25_f32, arr_col),
                        );

                        // Row 3 (`slot.top() + 38..slot.top() + 54`, center = `inner_top + 66`)
                        let formatted_rate = resolve_rate(&pair.base, &pair.quote);
                        let val_txt = formatted_rate
                            .as_deref()
                            .unwrap_or("--")
                            .to_string();
                        let val_col = if formatted_rate.is_some() {
                            TEXT_SECONDARY
                        } else {
                            TEXT_MUTED
                        };
                        let val_max_w = (slot_w - 4.0).max(20.0);
                        let (fitted_val_sz, _) = fit_single_font_size(
                            &p,
                            &val_txt,
                            FontId::proportional,
                            val_max_w,
                            11.0,
                            9.0,
                        );
                        let mut job = egui::text::LayoutJob::single_section(
                            val_txt,
                            egui::TextFormat {
                                font_id: FontId::proportional(fitted_val_sz),
                                color: val_col,
                                ..Default::default()
                            },
                        );
                        job.wrap = egui::text::TextWrapping {
                            max_width: val_max_w,
                            max_rows: 1,
                            break_anywhere: true,
                            overflow_character: Some('…'),
                        };
                        let val_galley = p.layout_job(job);
                        let r3_cy = slot.top() + 38.0 + 8.0;
                        let val_pos = egui::pos2(
                            (slot.center().x - val_galley.size().x * 0.5).round(),
                            (r3_cy - val_galley.size().y * 0.5).round(),
                        );
                        p.galley(val_pos, val_galley, val_col);
                        if let Some(ref fmt) = formatted_rate {
                            slot_resp.on_hover_text(format!(
                                "{fmt} {} -> 1 {}",
                                pair.base, pair.quote
                            ));
                        }
                    }
                },
            );
        });

        self.rates_trigger_rect = edit_rect;
        let popup_w = 436.0_f32;
        self.rates_picker_anchor = egui::pos2((card_right - popup_w).max(16.0), card_bottom + 4.0);
        if toggle_open {
            self.rates_picker_open = !self.rates_picker_open;
        }
    }

    /// Shared grid-aligned currency rate pair rows (`Base <-> Quote [x]`) for both the Overview popup and Settings card.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_currency_rate_pair_rows(
        ui: &mut egui::Ui,
        lang: AppLanguage,
        pairs: &mut Vec<CurrencyRatePair>,
        currency_names: &[String],
        id_prefix: &str,
        row_w: f32,
        gap_x: f32,
        swap_w: f32,
        del_w: f32,
        row_space_y: f32,
    ) -> bool {
        const ROW_H: f32 = 26.0;
        let cb_w = ((row_w - swap_w - del_w - gap_x * 3.0) * 0.5)
            .floor()
            .max(70.0);
        let mut changed = false;
        let mut remove_idx: Option<usize> = None;
        let total_pairs = pairs.len();

        for (idx, pair) in pairs.iter_mut().enumerate() {
            ui.allocate_ui_with_layout(
                Vec2::new(row_w, ROW_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap_x;
                    ui.spacing_mut().interact_size.y = ROW_H;
                    ui.spacing_mut().button_padding = Vec2::new(6.0, 0.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(cb_w, ROW_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(cb_w);
                            ui.set_max_width(cb_w);
                            egui::ComboBox::from_id_salt(format!("{id_prefix}_base_{idx}"))
                                .selected_text(&pair.base)
                                .width(cb_w)
                                .truncate()
                                .show_ui(ui, |ui| {
                                    for cname in currency_names {
                                        if ui
                                            .selectable_value(&mut pair.base, cname.clone(), cname)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        },
                    );

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("<->")
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_SECONDARY),
                            )
                            .corner_radius(CornerRadius::same(4))
                            .min_size(Vec2::new(swap_w, ROW_H)),
                        )
                        .on_hover_text(t(lang, "overview.swap_pair_tip"))
                        .clicked()
                    {
                        std::mem::swap(&mut pair.base, &mut pair.quote);
                        changed = true;
                    }

                    ui.allocate_ui_with_layout(
                        Vec2::new(cb_w, ROW_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(cb_w);
                            ui.set_max_width(cb_w);
                            egui::ComboBox::from_id_salt(format!("{id_prefix}_quote_{idx}"))
                                .selected_text(&pair.quote)
                                .width(cb_w)
                                .truncate()
                                .show_ui(ui, |ui| {
                                    for cname in currency_names {
                                        if ui
                                            .selectable_value(&mut pair.quote, cname.clone(), cname)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        },
                    );

                    if ui
                        .add_enabled(
                            total_pairs > 1,
                            egui::Button::new(
                                RichText::new("x").font(Self::font_mono_bold(11.0)).color(
                                    if total_pairs > 1 {
                                        TEXT_MUTED
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ),
                            )
                            .frame(false)
                            .min_size(Vec2::new(del_w, ROW_H)),
                        )
                        .on_hover_text(t(lang, "overview.remove_pair_tip"))
                        .clicked()
                    {
                        remove_idx = Some(idx);
                    }
                },
            );
            ui.add_space(row_space_y);
        }

        if let Some(ri) = remove_idx {
            if pairs.len() > 1 {
                pairs.remove(ri);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn next_default_currency_pair(cur_len: usize) -> CurrencyRatePair {
        match cur_len {
            1 => CurrencyRatePair {
                base: "Divine Orb".to_string(),
                quote: "Mirror of Kalandra".to_string(),
            },
            _ => CurrencyRatePair {
                base: "Divine Orb".to_string(),
                quote: "Hinekora's Lock".to_string(),
            },
        }
    }

    pub(super) fn collect_rate_pairs_and_names(state: &TrackerState) -> (Vec<CurrencyRatePair>, Vec<String>) {
        let pairs: Vec<CurrencyRatePair> = if state.config.currency_rate_pairs.is_empty() {
            default_currency_rate_pairs()
        } else {
            state
                .config
                .currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        let mut currency_names = state.prices.available_currency_names();
        for p in &pairs {
            if !currency_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&p.base))
            {
                currency_names.push(p.base.clone());
            }
            if !currency_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&p.quote))
            {
                currency_names.push(p.quote.clone());
            }
        }
        (pairs, currency_names)
    }

    /// Floating Currency Rates configurator showing full currency names in grid-aligned dropdowns (up to 3 pairs).
    pub(super) fn render_currency_rates_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.rates_picker_open = false;
            return;
        }

        let lang = state.config.language;
        let is_poe2 = self.game_mode == GameMode::Poe2;
        let (mut pairs, currency_names) = if is_poe2 {
            Self::collect_poe2_rate_pairs_and_names(state)
        } else {
            Self::collect_rate_pairs_and_names(state)
        };

        let popup_w = 436.0_f32;
        let inner_w = popup_w - 24.0;
        let mut changed = false;
        let mut close_now = false;

        let area_resp = egui::Area::new(egui::Id::new("currency_rates_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.rates_picker_anchor)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 252))
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 180),
                    })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(t(lang, "overview.configure_rates"))
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button(t(lang, "common.close")).clicked() {
                                        close_now = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(8.0);

                        if Self::render_currency_rate_pair_rows(
                            ui,
                            lang,
                            &mut pairs,
                            &currency_names,
                            if is_poe2 { "poe2_rate_pop" } else { "rate_pop" },
                            inner_w,
                            6.0,
                            32.0,
                            20.0,
                            5.0,
                        ) {
                            changed = true;
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if pairs.len() < 3
                                && ui.small_button(t(lang, "overview.add_pair")).clicked()
                            {
                                let next = if is_poe2 {
                                    match pairs.len() {
                                        1 => CurrencyRatePair {
                                            base: "Exalted Orb".to_string(),
                                            quote: "Chaos Orb".to_string(),
                                        },
                                        _ => CurrencyRatePair {
                                            base: "Divine Orb".to_string(),
                                            quote: "Mirror of Kalandra".to_string(),
                                        },
                                    }
                                } else {
                                    Self::next_default_currency_pair(pairs.len())
                                };
                                pairs.push(next);
                                changed = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button(t(lang, "overview.reset_defaults"))
                                        .clicked()
                                    {
                                        pairs = if is_poe2 {
                                            crate::config::default_poe2_currency_rate_pairs()
                                        } else {
                                            default_currency_rate_pairs()
                                        };
                                        changed = true;
                                    }
                                },
                            );
                        });
                    });
            });

        if changed {
            if is_poe2 {
                self.draft_cfg.poe2_currency_rate_pairs = pairs.clone();
                self.handle
                    .send(TrackerCommand::UpdatePoe2CurrencyRatePairs(pairs));
            } else {
                self.draft_cfg.currency_rate_pairs = pairs.clone();
                self.handle
                    .send(TrackerCommand::UpdateCurrencyRatePairs(pairs));
            }
        }
        if close_now {
            self.rates_picker_open = false;
            return;
        }

        // Dismiss on outside click only when no child ComboBox popup is currently open
        if !ctx.memory(|m| m.any_popup_open()) {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos)
                            && !self.rates_trigger_rect.contains(pos)
                    })
            });
            if clicked_outside {
                self.rates_picker_open = false;
            }
        }
    }


    pub(super) fn render_overview(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let lang = state.config.language;
        let div_rate = state.divine_chaos();
        let total_div = state.total_chaos / div_rate;
        let last_snap = state.snapshots.last();
        let last_delta_chaos = last_snap.map(|s| s.delta_chaos).unwrap_or(0.0);
        let last_div_rate = last_snap.map(|s| s.divine_chaos).unwrap_or(div_rate);
        let last_snap_val = if last_snap.is_some() {
            format_signed_chaos_or_div(last_delta_chaos, last_div_rate)
        } else {
            "+0.00 div".to_string()
        };
        let last_snap_col = if last_delta_chaos > 0.05 {
            ACCENT_GREEN
        } else if last_delta_chaos < -0.05 {
            ACCENT_RED
        } else {
            TEXT_PRIMARY
        };
        let last_watchdog = if state.snapshots.len() >= 2 {
            let n_snaps = state.snapshots.len();
            crate::tracker::analyze_snapshot_divergence(
                &state.snapshots[n_snaps - 2],
                &state.snapshots[n_snaps - 1],
                None,
            )
        } else {
            None
        };
        let (last_snap_age_hdr, last_snap_sub, last_snap_sub_tip): (
            Option<String>,
            String,
            Option<String>,
        ) = match last_snap {
            Some(s) => {
                // Keep the relative age readout fresh (~0% CPU: at most once every 30s)
                ui.ctx().request_repaint_after(Duration::from_secs(30));
                let ago_up = format_relative_age_i18n(lang, s.timestamp, Utc::now()).to_uppercase();
                let age_hdr = tf(lang, "overview.taken_ago", &[("ago", &ago_up)]);
                let sign = if s.delta_chaos >= 0.0 { "+" } else { "" };
                let alt_val = if s.delta_chaos.abs() >= last_div_rate.max(20.0) * 0.95 {
                    format!("{sign}{:.0} c", s.delta_chaos)
                } else {
                    format!("{sign}{:.2} div", s.delta_chaos / last_div_rate.max(20.0))
                };
                let flow_n = s.effective_flow_count();
                if s.duration_secs == 0 {
                    (
                        Some(age_hdr),
                        t(lang, "overview.baseline_snapshot").to_string(),
                        None,
                    )
                } else if let Some(wd) = last_watchdog.as_ref().filter(|w| w.is_sign_inversion)
                {
                    (
                        Some(age_hdr),
                        wd.short_card_note.clone(),
                        Some(format!("{}\n{}", wd.summary_lines[0], wd.summary_lines[1])),
                    )
                } else if flow_n == 0 && s.delta_chaos < -0.05 {
                    (
                        Some(age_hdr),
                        tf(lang, "overview.loss_pure_price", &[("alt", &alt_val)]),
                        Some(t(lang, "overview.pure_price_drop").to_string()),
                    )
                } else if flow_n == 0 && s.delta_chaos > 0.05 {
                    (
                        Some(age_hdr),
                        tf(lang, "overview.gain_pure_price", &[("alt", &alt_val)]),
                        Some(t(lang, "overview.pure_price_gain").to_string()),
                    )
                } else if flow_n > 0 {
                    let cnt_s = flow_n.to_string();
                    let flow_txt = if flow_n == 1 {
                        tf(lang, "overview.item_change_one", &[("count", &cnt_s)])
                    } else {
                        tf(lang, "overview.item_change_many", &[("count", &cnt_s)])
                    };
                    (Some(age_hdr), format!("{alt_val} · {flow_txt}"), None)
                } else {
                    (
                        Some(age_hdr),
                        tf(lang, "overview.no_changes", &[("alt", &alt_val)]),
                        None,
                    )
                }
            }
            None => (None, t(lang, "overview.no_snapshots_yet").to_string(), None),
        };
        let div_hr = state.session_div_per_hour();
        let chaos_hr = state.session_chaos_per_hour();
        let rate_label = format!("{div_hr:.2} div/hr");
        let div_hr_s = format!("{div_hr:.2}");
        let chaos_hr_s = format!("{chaos_hr:.0}");
        let rate_hover = tf(
            lang,
            "overview.session_rate_tip",
            &[("div_hr", &div_hr_s), ("chaos_hr", &chaos_hr_s)],
        );

        let active_goal = state
            .goals
            .iter()
            .find(|g| g.is_active_goal)
            .or_else(|| state.goals.first());
        let active_goal_info: Option<ActiveGoalCardInfo> = active_goal.map(|goal| {
            let price_entry = state.lookup_goal_price(goal);
            let unit_chaos = price_entry
                .map(|e| e.chaos)
                .filter(|&v| v > 0.0)
                .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
                .or_else(|| goal.history.last().map(|p| p.chaos_value))
                .unwrap_or(0.0);
            build_active_goal_card_info(
                lang,
                goal,
                unit_chaos,
                state.total_chaos,
                div_rate,
                "c",
                &state.net_worth_history,
                chaos_hr,
                None,
            )
        });

        let outer_avail_w = ui.available_width().max(320.0);
        let outer_avail_h = ui.available_height();
        ui.vertical(|ui| {
            let content_top_y = ui.cursor().top();
            let avail_w = outer_avail_w.min(ui.available_width()).floor();
            let gap = 12.0;

                // 4 KPI Cards: 4-across on normal/wide screens, 2x2 grid when narrow
                let items_cnt_s = state.items.len().to_string();
                let net_worth_sub = format!(
                    "{:.0} c  |  {}",
                    state.total_chaos,
                    tf(lang, "overview.valued_stacks", &[("count", &items_cnt_s)])
                );
                let build_approx = (state.build_approx_chaos > 0.0).then_some(BuildApproxCardInfo {
                    total_chaos: state.build_approx_chaos,
                    div_rate,
                    priced: state.build_approx_priced,
                    total: state.build_approx_total,
                    gear_chaos: state.build_gear_chaos,
                    gear_priced: state.build_gear_priced,
                    gear_total: state.build_gear_total,
                    gems_chaos: state.build_gems_chaos,
                    gems_priced: state.build_gems_priced,
                    gems_total: state.build_gems_total,
                    viscera_chaos: state.build_viscera_chaos,
                    viscera_priced: state.build_viscera_priced,
                    viscera_total: state.build_viscera_total,
                });
                let net_worth_val = format!("{total_div:.2} div");
                render_kpi_grid_4(ui, avail_w, gap, |ui, idx, card_w| match idx {
                    0 => render_net_worth_kpi_card(
                        ui,
                        lang,
                        card_w,
                        &net_worth_val,
                        &net_worth_sub,
                        build_approx,
                    ),
                    1 => render_last_snapshot_kpi_card(
                        ui,
                        &mut self.icons,
                        state,
                        card_w,
                        last_snap_age_hdr.as_deref(),
                        &last_snap_val,
                        last_snap_col,
                        &rate_label,
                        TEXT_PRIMARY,
                        Some(&rate_hover),
                        &last_snap_sub,
                        last_snap_sub_tip.as_deref(),
                        last_watchdog.as_ref(),
                    ),
                    2 => render_active_goal_kpi_card(
                        ui,
                        lang,
                        Some(&mut self.icons),
                        card_w,
                        active_goal_info.as_ref(),
                        ACCENT_GOLD,
                    ),
                    _ => self.render_currency_rates_card(ui, state, card_w),
                });

                if !state.pending_price_spikes.is_empty() {
                    ui.add_space(10.0);
                    self.render_pending_price_spike_strip(ui, state, avail_w, div_rate);
                    ui.add_space(10.0);
                } else {
                    ui.add_space(16.0);
                }

                // Middle Split: Equal 50/50 cards with identical deterministic height
                let compact_mid = !state.pending_price_spikes.is_empty() && outer_avail_h < 760.0;
                let mid_card_h: f32 = if compact_mid { 248.0 } else { 318.0 };
                let alloc_take: usize = if compact_mid { 5 } else { 7 };
                let split_gap = 14.0;
                let render_chart_card = |ui: &mut egui::Ui,
                                         w: f32,
                                         chart_unit: &mut CurrencyUnit,
                                         clicked_dot_slot: &mut Option<usize>| {
                    column_card(ui, w, mid_card_h, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.set_min_height(22.0);
                            ui.label(
                                RichText::new(t(lang, "overview.net_worth_history"))
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .selectable_label(
                                            *chart_unit == CurrencyUnit::Chaos,
                                            RichText::new(t(lang, "common.chaos"))
                                                .font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        *chart_unit = CurrencyUnit::Chaos;
                                    }
                                    if ui
                                        .selectable_label(
                                            *chart_unit == CurrencyUnit::Divine,
                                            RichText::new(t(lang, "common.divine"))
                                                .font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        *chart_unit = CurrencyUnit::Divine;
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);

                        if state.net_worth_history.is_empty() {
                            ui.add_space(if compact_mid { 64.0 } else { 96.0 });
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(t(lang, "overview.empty_history_poe1"))
                                        .color(TEXT_MUTED),
                                );
                            });
                        } else {
                            let chart_h = ui.available_height().max(160.0);
                            if let Some(dot_idx) = render_net_worth_chart(
                                ui,
                                lang,
                                &state.net_worth_history,
                                *chart_unit == CurrencyUnit::Divine,
                                chart_h,
                            ) {
                                *clicked_dot_slot = Some(dot_idx);
                            }
                        }
                    });
                };

                let render_alloc_card = |ui: &mut egui::Ui, w: f32| {
                    Self::render_asset_allocation_card(
                        ui,
                        lang,
                        w,
                        mid_card_h,
                        &state.category_totals,
                        state.total_chaos,
                        alloc_take,
                        if compact_mid { 64.0 } else { 96.0 },
                        t(lang, "overview.empty_alloc_poe1"),
                        ACCENT_GOLD,
                        |chaos| format_chaos_or_div(chaos, div_rate),
                    );
                };

                let mut clicked_chart_dot: Option<usize> = None;
                // Equal 50/50 split between Net Worth History and Asset Allocation
                if avail_w >= 720.0 {
                    let half_w = ((avail_w - split_gap) * 0.5).floor();
                    let right_half_w = (avail_w - split_gap - half_w).floor();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = split_gap;
                        render_chart_card(ui, half_w, &mut self.chart_unit, &mut clicked_chart_dot);
                        render_alloc_card(ui, right_half_w);
                    });
                } else {
                    render_chart_card(ui, avail_w, &mut self.chart_unit, &mut clicked_chart_dot);
                    ui.add_space(14.0);
                    render_alloc_card(ui, avail_w);
                }
                if let Some(dot_idx) = clicked_chart_dot {
                    self.jump_to_snapshot_from_chart(state, dot_idx);
                }

                ui.add_space(16.0);

                // Top Holdings Card: dynamically stretches downward to fill remaining window height.
                // Completely independent of Stash & Bag tab checkboxes AND excludes live Backpack
                // stacks so withdrawing currency from stash never duplicates rows here!
                let stash_holdings: Vec<&PricedItemRow> = state
                    .items
                    .iter()
                    .filter(|r| r.source_tab != "Backpack")
                    .collect();
                let used_above_h = (ui.cursor().top() - content_top_y).max(0.0);
                let remaining_h = (outer_avail_h - used_above_h).floor().max(180.0);
                column_card(ui, avail_w, remaining_h, |ui| {
                    let holdings_cnt = stash_holdings.len().to_string();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "overview.top_holdings",
                                &[("count", &holdings_cnt)],
                            ))
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(
                                    RichText::new(t(lang, "overview.view_all_items"))
                                        .font(FontId::proportional(11.5))
                                        .color(ACCENT_GOLD),
                                )
                                .clicked()
                            {
                                self.switch_tab(NavTab::Inventory);
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if stash_holdings.is_empty() {
                        ui.label(
                            RichText::new(t(lang, "overview.no_priced_items")).color(TEXT_MUTED),
                        );
                    } else {
                        // Compute exact remaining vertical space inside `column_card` and subtract
                        // the table header (24px) + spacing (10px) so rows never clip or push the
                        // card past `remaining_h`.
                        let card_inner_rem =
                            (ui.max_rect().bottom() - ui.cursor().top()).max(110.0);
                        let table_h = (card_inner_rem - 24.0).floor().max(76.0);
                        self.render_compact_top_table(
                            ui,
                            lang,
                            &stash_holdings,
                            div_rate,
                            table_h,
                        );
                    }
                });
        });
    }

    pub(super) fn render_compact_top_table(
        &mut self,
        ui: &mut egui::Ui,
        lang: AppLanguage,
        rows: &[&PricedItemRow],
        div_rate: f64,
        table_h: f32,
    ) {
        let override_offset = self
            .scroll_feels
            .entry("top_holdings")
            .or_default()
            .begin(ui.ctx(), ui.layer_id());
        let row_h = 30.0;

        let mut body_out: Option<egui::scroll_area::ScrollAreaOutput<()>> = None;
        let col_defs = [
            ColWidth::Remainder { min: 170.0 },
            ColWidth::Exact(92.0),
            ColWidth::Exact(96.0),
            ColWidth::Exact(52.0),
            ColWidth::Exact(84.0),
            ColWidth::Exact(92.0),
            ColWidth::Exact(122.0),
        ];
        let titles = [
            t(lang, "overview.col_item"),
            t(lang, "overview.col_category"),
            t(lang, "overview.col_source"),
            t(lang, "overview.col_qty"),
            t(lang, "overview.col_unit"),
            t(lang, "overview.col_total"),
            t(lang, "overview.col_last_7d"),
        ];
        egui::ScrollArea::horizontal()
            .id_salt("top_holdings_hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (out, _) = VirtualTable::new("top_holdings_vtable", &col_defs)
                    .header_height(24.0)
                    .row_height(row_h)
                    .max_scroll_height(table_h)
                    .vertical_scroll_offset(override_offset)
                    .show(
                        ui,
                        rows.len(),
                        |col_idx, ui| {
                            ui.label(
                                RichText::new(titles[col_idx])
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                        },
                        |r| {
                            let row = rows[r.index()];
                            r.col(|ui| {
                                self.icons.paint_icon(ui, &row.icon, 22.0);
                                ui.add_space(6.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.name)
                                            .font(FontId::proportional(12.5))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t_category(lang, &row.category))
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.source_tab)
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format!("{}", row.quantity))
                                        .font(Self::font_mono(12.0))
                                        .color(TEXT_PRIMARY),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format_chaos_or_div(row.unit_chaos, div_rate))
                                        .font(Self::font_mono(11.5))
                                        .color(TEXT_SECONDARY),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format_chaos_or_div(row.total_chaos, div_rate))
                                        .font(Self::font_mono_bold(12.0))
                                        .color(ACCENT_GOLD),
                                );
                            });
                            r.col(|ui| {
                                render_trend_7d(ui, &row.sparkline, row.change_7d_pct);
                            });
                        },
                    );
                body_out = Some(out);
            });
        if let Some(out) = body_out {
            self.scroll_feels
                .entry("top_holdings")
                .or_default()
                .end(ui.ctx(), &out, ui.painter());
        }
    }

}
