//! Goal Tracking tab (PoE 1 & PoE 2), live search dropdown, and PoE 2 Mageblood affix picker.

use super::*;

impl PoeWealthApp {
    /// Builds a flat, deduplicated, value-sorted search index once per `poe.ninja` price refresh
    /// so per-keystroke Goal item search executes in <0.5ms with zero per-item String allocations.
    pub(super) fn ensure_goal_search_index(&mut self, prices: &crate::pricing::PriceTable) {
        let stamp = (GameMode::Poe1, prices.fetched_at, prices.total_entries);
        if self.goal_search_index_stamp == Some(stamp)
            && (!self.goal_search_index.is_empty() || prices.total_entries == 0)
        {
            return;
        }
        let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
        let mut items: Vec<GoalSearchItem> = Vec::with_capacity(prices.total_entries.min(60_000));
        for entries in prices.by_name.values() {
            for e in entries {
                if e.category == "BaseType" {
                    continue;
                }
                if !seen.insert((e.name.as_str(), e.variant.as_str(), e.category.as_str())) {
                    continue;
                }
                let name_lower = e.name.to_lowercase();
                let variant_lower = e.variant.to_lowercase();
                let icon = prices
                    .currency_icons
                    .get(&e.name.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default();
                items.push(GoalSearchItem {
                    name: e.name.clone(),
                    variant: e.variant.clone(),
                    category: e.category.clone(),
                    name_lower,
                    variant_lower,
                    icon,
                    chaos: e.chaos,
                });
            }
        }
        items.sort_by(|a, b| {
            b.chaos
                .total_cmp(&a.chaos)
                .then_with(|| a.name.cmp(&b.name))
        });
        self.goal_search_index = items;
        self.goal_search_index_stamp = Some(stamp);
        // Force match list refresh on next keystroke / frame if query is active
        self.goal_search_last_query.clear();
        if !self.goal_search_query.is_empty() {
            self.update_goal_search_matches();
        }
    }

    /// Builds a flat, deduplicated, Exalted-value-sorted search index once per `poe.ninja/poe2` refresh.
    pub(super) fn ensure_poe2_goal_search_index(&mut self, prices: &crate::poe2_pricing::Poe2PriceTable) {
        let stamp = (GameMode::Poe2, prices.fetched_at, prices.total_entries);
        if self.goal_search_index_stamp == Some(stamp)
            && (!self.goal_search_index.is_empty() || prices.total_entries == 0)
        {
            return;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut items: Vec<GoalSearchItem> = Vec::with_capacity(prices.total_entries.min(10_000));
        for e in prices.by_name.values() {
            if !seen.insert(e.name.as_str()) {
                continue;
            }
            let name_lower = e.name.to_lowercase();
            let icon = if !e.icon.is_empty() {
                e.icon.clone()
            } else {
                prices.icon_for(&e.name).unwrap_or("").to_string()
            };
            items.push(GoalSearchItem {
                name: e.name.clone(),
                variant: e.base_type.clone(),
                category: e.category.clone(),
                name_lower,
                variant_lower: e.base_type.to_lowercase(),
                icon,
                chaos: e.exalted_value,
            });
        }
        items.sort_by(|a, b| {
            b.chaos
                .total_cmp(&a.chaos)
                .then_with(|| a.name.cmp(&b.name))
        });
        self.goal_search_index = items;
        self.goal_search_index_stamp = Some(stamp);
        self.goal_search_last_query.clear();
        if !self.goal_search_query.is_empty() {
            self.update_goal_search_matches();
        }
    }

    /// Recomputes top matching item indices strictly when `goal_search_query` changes (per keystroke).
    /// Supports instant 1-character queries and multi-token queries (e.g. `mageblood 4`).
    pub(super) fn update_goal_search_matches(&mut self) {
        if self.goal_search_query == self.goal_search_last_query {
            return;
        }
        self.goal_search_last_query = self.goal_search_query.clone();
        self.goal_search_matches.clear();
        self.goal_search_highlight = 0;

        let q = self.goal_search_query.trim().to_lowercase();
        if q.is_empty() {
            return;
        }
        const MAX_RESULTS: usize = 24;
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let mut tier0: Vec<usize> = Vec::with_capacity(MAX_RESULTS);
        let mut tier1: Vec<usize> = Vec::with_capacity(MAX_RESULTS);
        let mut tier2: Vec<usize> = Vec::with_capacity(MAX_RESULTS);

        for (idx, item) in self.goal_search_index.iter().enumerate() {
            if tokens.len() == 1 {
                let tok = tokens[0];
                if item.name_lower.starts_with(tok) {
                    if tier0.len() < MAX_RESULTS {
                        tier0.push(idx);
                    }
                } else if item.name_lower.contains(tok) {
                    if tier1.len() < MAX_RESULTS {
                        tier1.push(idx);
                    }
                } else if !item.variant_lower.is_empty()
                    && item.variant_lower.contains(tok)
                    && tier2.len() < MAX_RESULTS
                {
                    tier2.push(idx);
                }
            } else {
                let all_match = tokens
                    .iter()
                    .all(|tok| item.name_lower.contains(tok) || item.variant_lower.contains(tok));
                if all_match {
                    if item.name_lower.starts_with(tokens[0]) {
                        if tier0.len() < MAX_RESULTS {
                            tier0.push(idx);
                        }
                    } else if tier1.len() < MAX_RESULTS {
                        tier1.push(idx);
                    }
                }
            }
            if tier0.len() >= MAX_RESULTS {
                break;
            }
        }

        self.goal_search_matches.extend(tier0);
        for idx in tier1 {
            if self.goal_search_matches.len() >= MAX_RESULTS {
                break;
            }
            self.goal_search_matches.push(idx);
        }
        for idx in tier2 {
            if self.goal_search_matches.len() >= MAX_RESULTS {
                break;
            }
            self.goal_search_matches.push(idx);
        }
    }

    pub(super) fn select_goal_search_match(&mut self, index_in_catalog: usize) {
        if let Some(entry) = self.goal_search_index.get(index_in_catalog).cloned() {
            if self.game_mode == GameMode::Poe2 {
                self.pending_select_goal = Some((entry.name.clone(), String::new()));
                self.handle.send(TrackerCommand::AddPoe2TrackedGoal {
                    name: entry.name,
                    raw_category: entry.category,
                });
            } else {
                self.pending_select_goal = Some((entry.name.clone(), entry.variant.clone()));
                self.handle.send(TrackerCommand::AddTrackedGoal {
                    name: entry.name,
                    variant: entry.variant,
                    raw_category: entry.category,
                });
            }
        }
        self.goal_search_query.clear();
        self.goal_search_last_query.clear();
        self.goal_search_matches.clear();
        self.goal_search_highlight = 0;
        self.goal_search_open = false;
        self.goal_search_anim_h = 0.0;
    }

    /// Smoothly animated, borderless floating search dropdown for Goals item tracking, styled
    /// identically to the top-left Character Picker (no borders/arrows, soft drop shadow, thin
    /// semi-transparent scrollbar shown strictly when > 5 matches exist).
    pub(super) fn render_goal_search_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        let lang = state.config.language;
        let is_poe2 = self.game_mode == GameMode::Poe2;
        if is_poe2 {
            self.ensure_poe2_goal_search_index(&state.poe2_prices);
        } else {
            self.ensure_goal_search_index(&state.prices);
        }
        self.update_goal_search_matches();

        if self.goal_search_query.trim().is_empty() {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
            return;
        }

        let (esc, down, up, enter, dt, screen_rect) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::Enter),
                i.stable_dt.clamp(0.001, 0.05),
                i.screen_rect,
            )
        });
        if esc {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
            return;
        }
        if !self.goal_search_matches.is_empty() {
            if down {
                self.goal_search_highlight =
                    (self.goal_search_highlight + 1) % self.goal_search_matches.len();
            } else if up {
                self.goal_search_highlight = if self.goal_search_highlight == 0 {
                    self.goal_search_matches.len() - 1
                } else {
                    self.goal_search_highlight - 1
                };
            } else if enter {
                let hi = self
                    .goal_search_highlight
                    .min(self.goal_search_matches.len() - 1);
                let cat_idx = self.goal_search_matches[hi];
                self.select_goal_search_match(cat_idx);
                return;
            }
        }

        const MAX_VISIBLE: usize = 5;
        const ROW_H: f32 = 34.0;
        let match_count = self.goal_search_matches.len();
        let needs_scroll = match_count > MAX_VISIBLE;
        let target_h = if match_count == 0 {
            ROW_H
        } else {
            match_count.clamp(1, MAX_VISIBLE) as f32 * ROW_H
        };

        // Smooth ease-out height glide (~110ms) as results open, narrow, or expand per keystroke
        if self.goal_search_anim_h <= 1.0 {
            self.goal_search_anim_h = ROW_H.min(target_h);
            ctx.request_repaint();
        }
        let diff = target_h - self.goal_search_anim_h;
        if diff.abs() > 0.5 {
            let alpha = 1.0 - (-dt / 0.045).exp();
            self.goal_search_anim_h += diff * alpha;
            ctx.request_repaint();
        } else {
            self.goal_search_anim_h = target_h;
        }
        let list_h = self.goal_search_anim_h.max(ROW_H * 0.5);

        let popup_w = self.goal_search_width.max(276.0);
        let anchor_x = self
            .goal_search_anchor
            .x
            .min((screen_rect.right() - popup_w - 18.0).max(8.0));
        let anchor_y = self
            .goal_search_anchor
            .y
            .min((screen_rect.bottom() - list_h - 18.0).max(8.0));

        let div_rate = if is_poe2 {
            state.poe2_divine_exalted()
        } else {
            state.divine_chaos()
        };
        let accent = if is_poe2 { POE2_ACCENT } else { ACCENT_GOLD };
        let hi_fill = if is_poe2 {
            Color32::from_rgba_unmultiplied(200, 126, 76, 30)
        } else {
            Color32::from_rgba_unmultiplied(212, 169, 91, 26)
        };
        let match_indices = self.goal_search_matches.clone();
        let highlight_pos = self
            .goal_search_highlight
            .min(match_indices.len().saturating_sub(1));
        let mut picked_catalog_idx: Option<usize> = None;
        let mut hovered_row_pos: Option<usize> = None;

        let area_resp = egui::Area::new(egui::Id::new("goal_search_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(anchor_x, anchor_y))
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 248))
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 22,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w);
                        ui.set_max_width(popup_w);

                        // Identical thin semi-transparent scrollbar in its own dedicated right gutter (zero text overlap)
                        {
                            let sc = &mut ui.style_mut().spacing.scroll;
                            sc.floating = true;
                            sc.bar_width = 5.0;
                            sc.floating_width = 4.0;
                            sc.floating_allocated_width = 12.0;
                            sc.bar_inner_margin = 5.0;
                            sc.bar_outer_margin = 2.0;
                            sc.handle_min_length = 20.0;
                            sc.foreground_color = true;
                            sc.dormant_background_opacity = 0.0;
                            sc.active_background_opacity = 0.0;
                            sc.interact_background_opacity = 0.25;
                            sc.dormant_handle_opacity = 0.45;
                            sc.active_handle_opacity = 0.72;
                            sc.interact_handle_opacity = 0.96;

                            let vis = ui.visuals_mut();
                            vis.extreme_bg_color = Color32::TRANSPARENT;
                            vis.widgets.inactive.bg_fill =
                                Color32::from_rgba_unmultiplied(148, 160, 180, 72);
                            vis.widgets.inactive.bg_stroke = Stroke::NONE;
                            vis.widgets.hovered.bg_fill = if is_poe2 {
                                Color32::from_rgba_unmultiplied(200, 126, 76, 145)
                            } else {
                                Color32::from_rgba_unmultiplied(212, 169, 91, 140)
                            };
                            vis.widgets.hovered.bg_stroke = Stroke::NONE;
                            vis.widgets.active.bg_fill = if is_poe2 {
                                Color32::from_rgba_unmultiplied(200, 126, 76, 200)
                            } else {
                                Color32::from_rgba_unmultiplied(212, 169, 91, 195)
                            };
                            vis.widgets.active.bg_stroke = Stroke::NONE;
                        }

                        if match_indices.is_empty() {
                            let (row_r, _) = ui.allocate_exact_size(
                                Vec2::new(popup_w, list_h),
                                egui::Sense::hover(),
                            );
                            ui.painter_at(row_r).text(
                                egui::pos2(row_r.left() + 8.0, row_r.center().y),
                                egui::Align2::LEFT_CENTER,
                                t(lang, "goals.no_matches"),
                                FontId::proportional(11.5),
                                TEXT_MUTED,
                            );
                        } else {
                            let vis_mode = if needs_scroll {
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                            } else {
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                            };
                            egui::ScrollArea::vertical()
                                .id_salt("goal_search_floating_scroll")
                                .min_scrolled_height(list_h)
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .scroll_bar_visibility(vis_mode)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let row_w = ui.available_width().max(120.0);
                                    for (pos_i, &cat_idx) in match_indices.iter().enumerate() {
                                        let Some(entry) = self.goal_search_index.get(cat_idx)
                                        else {
                                            continue;
                                        };
                                        let is_hi = pos_i == highlight_pos;
                                        let (row_r, resp) = ui.allocate_exact_size(
                                            Vec2::new(row_w, ROW_H),
                                            egui::Sense::click(),
                                        );
                                        if resp.hovered() {
                                            hovered_row_pos = Some(pos_i);
                                        }
                                        if is_hi {
                                            ui.painter().rect_filled(
                                                row_r,
                                                CornerRadius::same(4),
                                                hi_fill,
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(
                                                row_r,
                                                CornerRadius::same(4),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                                            );
                                        }

                                        let mut text_left = row_r.left() + 8.0;
                                        if !entry.icon.is_empty() {
                                            let icon_r = egui::Rect::from_center_size(
                                                egui::pos2(text_left + 9.0, row_r.center().y),
                                                Vec2::splat(18.0),
                                            );
                                            self.icons.paint_icon_in_rect(
                                                ui.painter(),
                                                icon_r,
                                                &entry.icon,
                                            );
                                            text_left += 24.0;
                                        }

                                        let price_str = if entry.chaos <= 0.0 {
                                            "--".to_string()
                                        } else {
                                            format_goal_currency(entry.chaos, div_rate, is_poe2)
                                        };
                                        let price_g = ui.painter().layout_no_wrap(
                                            price_str,
                                            Self::font_mono_bold(11.0),
                                            accent,
                                        );
                                        let price_x = row_r.right() - 8.0 - price_g.size().x;
                                        let name_max_w = (price_x - text_left - 8.0).max(60.0);

                                        let (item_rarity_col, _, _) =
                                            poe_rarity_palette(crate::goals::canonical_item_class(
                                                &entry.category,
                                                None,
                                            ));
                                        let (name_sz, _) = fit_single_font_size(
                                            ui.painter(),
                                            &entry.name,
                                            Self::font_poe_smallcaps,
                                            name_max_w,
                                            13.0,
                                            10.5,
                                        );
                                        let mut name_job = egui::text::LayoutJob::single_section(
                                            entry.name.clone(),
                                            egui::TextFormat {
                                                font_id: Self::font_poe_smallcaps(name_sz),
                                                color: item_rarity_col,
                                                ..Default::default()
                                            },
                                        );
                                        name_job.wrap = egui::text::TextWrapping {
                                            max_width: name_max_w,
                                            max_rows: 1,
                                            break_anywhere: true,
                                            overflow_character: Some('…'),
                                        };
                                        let name_g = ui.painter().layout_job(name_job);

                                        let cat_disp = t_category(lang, &entry.category);
                                        let sub_txt = if entry.variant.is_empty() {
                                            cat_disp
                                        } else {
                                            format!("{}  |  {cat_disp}", entry.variant)
                                        };
                                        let mut sub_job = egui::text::LayoutJob::single_section(
                                            sub_txt,
                                            egui::TextFormat {
                                                font_id: FontId::proportional(9.5),
                                                color: TEXT_MUTED,
                                                ..Default::default()
                                            },
                                        );
                                        sub_job.wrap = egui::text::TextWrapping {
                                            max_width: name_max_w,
                                            max_rows: 1,
                                            break_anywhere: true,
                                            overflow_character: Some('.'),
                                        };
                                        let sub_g = ui.painter().layout_job(sub_job);

                                        let p = ui.painter_at(row_r);
                                        let text_h = name_g.size().y + sub_g.size().y;
                                        let top_y = row_r.center().y - text_h * 0.5;
                                        p.galley(
                                            egui::pos2(text_left, top_y),
                                            name_g,
                                            TEXT_PRIMARY,
                                        );
                                        p.galley(
                                            egui::pos2(text_left, top_y + 14.5),
                                            sub_g,
                                            TEXT_MUTED,
                                        );
                                        p.galley(
                                            egui::pos2(
                                                price_x,
                                                row_r.center().y - price_g.size().y * 0.5,
                                            ),
                                            price_g,
                                            accent,
                                        );

                                        if resp.clicked() {
                                            picked_catalog_idx = Some(cat_idx);
                                        }
                                    }
                                });
                        }
                    });
            });

        if let Some(h_pos) = hovered_row_pos {
            self.goal_search_highlight = h_pos;
        }
        if let Some(cat_idx) = picked_catalog_idx {
            self.select_goal_search_match(cat_idx);
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos)
                            && !self.goal_search_input_rect.contains(pos)
                    })
            });
            if clicked_outside {
                self.goal_search_open = false;
                self.goal_search_anim_h = 0.0;
            }
        }
    }


    pub(super) fn render_goals(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        apply_mode_visuals(ui.ctx(), self.game_mode);
        let lang = state.config.language;
        let is_poe2 = self.game_mode == GameMode::Poe2;
        let theme = ModeTheme::for_mode(self.game_mode);
        let goals = if is_poe2 {
            state.poe2_goals.as_slice()
        } else {
            state.goals.as_slice()
        };
        let div_rate = if is_poe2 {
            state.poe2_divine_exalted()
        } else {
            state.divine_chaos()
        };
        let priced_count = if is_poe2 {
            state.poe2_prices.total_entries
        } else {
            state.prices.total_entries
        };
        let accent = if is_poe2 { POE2_ACCENT } else { ACCENT_GOLD };
        let accent_dim = if is_poe2 {
            POE2_ACCENT_DIM
        } else {
            ACCENT_GOLD_DIM
        };
        let accent_badge_bg = if is_poe2 {
            Color32::from_rgba_unmultiplied(200, 126, 76, 26)
        } else {
            Color32::from_rgba_unmultiplied(212, 169, 91, 24)
        };
        let avail_w = (ui.available_width() - 2.0).max(320.0);
        let avail_h = ui.available_height().max(320.0);

        // Auto-focus a newly added item as soon as SQLite persists it
        if let Some((ref pname, ref pvar)) = self.pending_select_goal {
            if let Some(found) = goals.iter().find(|g| {
                g.name.eq_ignore_ascii_case(pname) && g.variant.eq_ignore_ascii_case(pvar)
            }) {
                self.selected_goal_id = Some(found.id);
                self.goal_dissolve.sync_key(found.id);
                self.pending_select_goal = None;
            }
        }

        let gap = 14.0;
        let split_gap = 12.0;
        let left_w = 296.0_f32.min((avail_w * 0.34).floor()).max(236.0);
        let right_w = (avail_w - left_w - gap).floor().max(320.0);
        let top_left_w = ((right_w - split_gap) * 0.5).floor().max(200.0);
        let top_right_w = (right_w - split_gap - top_left_w).floor().max(200.0);
        let tooltip_w_bucket = ((top_right_w - 30.0).max(120.0) / 16.0).round() as u32;

        let selected_goal_preview: Option<&TrackedGoal> = self
            .selected_goal_id
            .and_then(|id| goals.iter().find(|g| g.id == id))
            .or_else(|| goals.iter().find(|g| g.is_active_goal))
            .or_else(|| goals.first());

        // Dynamic vertical split filling 100% of avail_h (zero bottom dead space):
        // - Top cards (`Goal Tracking` + `Item Tooltip`) automatically grow to fit tall items like Gems
        //   up to `avail_h - split_gap - min_chart_card_h`, while staying compact for short currencies.
        // - `Historic Price` smoothly fills whatever vertical space remains underneath.
        let min_chart_card_h = 196.0_f32.min((avail_h - split_gap) * 0.36).max(168.0);
        let max_top_h = (avail_h - split_gap - min_chart_card_h).max(220.0);
        let min_top_h = ((avail_h - split_gap) * 0.44)
            .clamp(220.0, 388.0)
            .min(max_top_h);
        let est_tooltip_h = selected_goal_preview
            .map(|g| {
                self.goal_tooltip_heights
                    .get(&(g.id, tooltip_w_bucket))
                    .copied()
                    .unwrap_or_else(|| estimate_tooltip_natural_height(g))
            })
            .unwrap_or(280.0);
        let desired_top_h = (est_tooltip_h + 64.0).ceil();
        let target_top_card_h = desired_top_h.clamp(min_top_h, max_top_h).floor();
        // Smoothly glide the horizontal divider between short currencies and tall gems while
        // snapping instantaneously on window resize / maximize so layout stays crisp.
        if (avail_h - self.goal_last_avail_h).abs() > 2.0 || self.goal_top_h_smooth.is_none() {
            self.goal_top_h_smooth = Some(target_top_card_h);
            self.goal_last_avail_h = avail_h;
        } else if let Some(cur_h) = self.goal_top_h_smooth {
            let diff = target_top_card_h - cur_h;
            if diff.abs() <= 0.75 {
                self.goal_top_h_smooth = Some(target_top_card_h);
            } else {
                let dt = ui.ctx().input(|i| i.stable_dt.clamp(0.001, 0.033));
                let alpha = 1.0 - (-dt / 0.058).exp();
                let next_h = (cur_h + diff * alpha).clamp(min_top_h, max_top_h);
                self.goal_top_h_smooth = Some(next_h);
                ui.ctx().request_repaint();
            }
        }
        let top_card_h = self
            .goal_top_h_smooth
            .unwrap_or(target_top_card_h)
            .clamp(min_top_h, max_top_h)
            .floor();
        let bottom_h = (avail_h - split_gap - top_card_h).max(168.0).floor();
        let col_h = avail_h.floor();

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left column: Economy Search + Persistent Tracked Items List (full height, zero bottom gap)
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // 1. Search & Track Card (pre-indexed instant per-keystroke local search + animated borderless dropdown)
                    if is_poe2 {
                        self.ensure_poe2_goal_search_index(&state.poe2_prices);
                    } else {
                        self.ensure_goal_search_index(&state.prices);
                    }
                    column_card(ui, left_w, 0.0, |ui| {
                        let priced_s = priced_count.to_string();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(t(lang, "goals.track_item"))
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "goals.priced_count",
                                            &[("count", &priced_s)],
                                        ))
                                        .font(Self::font_mono(10.0))
                                        .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });
                        ui.add_space(6.0);

                        let search_w = ui.available_width();
                        let search_hint = if is_poe2 {
                            t(lang, "goals.search_poe2")
                        } else {
                            t(lang, "goals.search_poe1")
                        };
                        let search_out = render_search_input_with_actions(
                            ui,
                            "goal_search_input",
                            &mut self.goal_search_query,
                            search_hint,
                            search_w,
                            28.0,
                        );

                        self.goal_search_input_rect = search_out.outer_rect;
                        self.goal_search_anchor = egui::pos2(
                            search_out.outer_rect.left(),
                            search_out.outer_rect.bottom() + 4.0,
                        );
                        self.goal_search_width = search_out.outer_rect.width().max(264.0);

                        if search_out.changed {
                            self.update_goal_search_matches();
                            self.goal_search_open = !self.goal_search_query.trim().is_empty();
                            if !self.goal_search_open {
                                self.goal_search_anim_h = 0.0;
                            } else {
                                ui.ctx().request_repaint();
                            }
                        } else if search_out.has_focus && !self.goal_search_query.trim().is_empty()
                        {
                            self.update_goal_search_matches();
                            self.goal_search_open = true;
                        } else if self.goal_search_query.trim().is_empty() {
                            self.goal_search_open = false;
                            self.goal_search_anim_h = 0.0;
                        }
                    });

                    ui.add_space(12.0);

                    // 2. Persistent Tracked Items List Card
                    let list_card_h = ui.available_height().max(180.0);
                    column_card(ui, left_w, list_card_h, |ui| {
                        let gcnt = goals.len().to_string();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tf(lang, "goals.tracked_list", &[("count", &gcnt)]))
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(8.0);

                        if goals.is_empty() {
                            ui.add_space(28.0);
                                let empty_list_msg = if is_poe2 {
                                    t(lang, "goals.empty_poe2")
                                } else {
                                    t(lang, "goals.empty_poe1")
                                };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(empty_list_msg)
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_MUTED),
                                )
                                .wrap(),
                            );
                        } else {
                            let goals_offset = self
                                .scroll_feels
                                .entry("goals_list")
                                .or_default()
                                .begin(ui.ctx(), ui.layer_id());
                            let inner_h = (list_card_h - 62.0).max(100.0);
                            let mut sa = egui::ScrollArea::vertical()
                                .id_salt("goals_list_scroll")
                                .auto_shrink([false, false])
                                .max_height(inner_h);
                            if let Some(off) = goals_offset {
                                sa = sa.vertical_scroll_offset(off);
                            }
                            let selected_effective = self
                                .selected_goal_id
                                .filter(|id| goals.iter().any(|g| g.id == *id))
                                .or_else(|| {
                                    goals
                                        .iter()
                                        .find(|g| g.is_active_goal)
                                        .or_else(|| goals.first())
                                        .map(|g| g.id)
                                });
                            if let Some(eff_id) = selected_effective {
                                self.goal_dissolve.sync_key(eff_id);
                            }

                            let mut delete_goal_id: Option<i64> = None;
                            let out = sa.show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                let sel_blend = self.goal_dissolve.selection_blend(ui.ctx());
                                for goal in goals.iter() {
                                    let is_sel = selected_effective == Some(goal.id);
                                    let live_unit = if is_poe2 {
                                        state.poe2_goal_unit_exalted(goal)
                                    } else {
                                        state
                                            .lookup_goal_price(goal)
                                            .map(|e| e.chaos)
                                            .filter(|&v| v > 0.0)
                                            .or_else(|| {
                                                (goal.last_unit_chaos > 0.0)
                                                    .then_some(goal.last_unit_chaos)
                                            })
                                            .or_else(|| goal.history.last().map(|p| p.chaos_value))
                                            .unwrap_or(0.0)
                                    };
                                    let live_total = live_unit * goal.target_qty.max(1) as f64;
                                    let (rarity_col, _, _) =
                                        poe_rarity_palette(goal.effective_item_class());

                                    let bg_idx = ui.painter().add(egui::Shape::Noop);
                                    let frame_resp = egui::Frame::new()
                                        .fill(Color32::TRANSPARENT)
                                        .corner_radius(CornerRadius::same(3))
                                        .stroke(Stroke::NONE)
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            let inner_row_w = ui.available_width();
                                            let del_w = 20.0_f32;
                                            let click_w = (inner_row_w - del_w - 4.0).max(80.0);
                                            let row_h = 34.0_f32;
                                            let mut row_hovered = false;
                                            let mut row_clicked = false;

                                            // Non-overlapping sibling rects: left rect selects goal, right rect deletes it!
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(inner_row_w, row_h),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    let (main_r, main_resp) =
                                                        ui.allocate_exact_size(
                                                            Vec2::new(click_w, row_h),
                                                            egui::Sense::click(),
                                                        );
                                                    if main_resp.hovered() {
                                                        row_hovered = true;
                                                    }

                                                    // Left icon centered vertically
                                                    let icon_r = egui::Rect::from_center_size(
                                                        egui::pos2(
                                                            main_r.left() + 13.0,
                                                            main_r.center().y,
                                                        ),
                                                        Vec2::splat(26.0),
                                                    );
                                                    self.icons.paint_icon_in_rect(
                                                        ui.painter(),
                                                        icon_r,
                                                        &goal.icon,
                                                    );

                                                    let text_left = main_r.left() + 32.0;
                                                    let top_cy = main_r.top() + 9.5;
                                                    let bot_cy = main_r.bottom() - 8.5;
                                                    let p = ui.painter_at(main_r);

                                                    // Top line: right-aligned accent total price + left-aligned rarity-colored name
                                                    let price_g = p.layout_no_wrap(
                                                        format_goal_currency(
                                                            live_total, div_rate, is_poe2,
                                                        ),
                                                        Self::font_mono_bold(11.0),
                                                        accent,
                                                    );
                                                    let price_x =
                                                        main_r.right() - price_g.size().x - 2.0;
                                                    let name_max_w =
                                                        (price_x - text_left - 6.0).max(40.0);

                                                    let (name_sz, _) = fit_single_font_size(
                                                        &p,
                                                        &goal.name,
                                                        Self::font_poe_smallcaps,
                                                        name_max_w,
                                                        13.5,
                                                        10.5,
                                                    );
                                                    let mut name_job =
                                                        egui::text::LayoutJob::single_section(
                                                            goal.name.clone(),
                                                            egui::TextFormat {
                                                                font_id: Self::font_poe_smallcaps(
                                                                    name_sz,
                                                                ),
                                                                color: rarity_col,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    name_job.wrap = egui::text::TextWrapping {
                                                        max_width: name_max_w,
                                                        max_rows: 1,
                                                        break_anywhere: true,
                                                        overflow_character: Some('…'),
                                                    };
                                                    let name_g = p.layout_job(name_job);
                                                    let name_y = if name_g.mesh_bounds.is_positive()
                                                    {
                                                        (top_cy
                                                            - (name_g.mesh_bounds.top()
                                                                + name_g.mesh_bounds.bottom())
                                                                * 0.5)
                                                            .round()
                                                    } else {
                                                        (top_cy - name_g.size().y * 0.5).round()
                                                    };
                                                    p.galley(
                                                        egui::pos2(text_left, name_y),
                                                        name_g,
                                                        rarity_col,
                                                    );
                                                    p.galley(
                                                        egui::pos2(
                                                            price_x,
                                                            top_cy - price_g.size().y * 0.5,
                                                        ),
                                                        price_g,
                                                        accent,
                                                    );

                                                    // Bottom line: single shared-baseline LayoutJob combining GOAL / ALERT / subtitle
                                                    // so monospace badges and proportional category text sit on the exact same baseline!
                                                    let mut sub_parts: Vec<String> = Vec::new();
                                                    if goal.target_qty > 1 {
                                                        sub_parts
                                                            .push(format!("{}x", goal.target_qty));
                                                    }
                                                    if !goal.variant.is_empty() {
                                                        sub_parts.push(goal.variant.clone());
                                                    } else if !goal.base_type.is_empty()
                                                        && !goal
                                                            .base_type
                                                            .eq_ignore_ascii_case(&goal.name)
                                                    {
                                                        sub_parts.push(goal.base_type.clone());
                                                    }

                                                    let mut bot_job = egui::text::LayoutJob::default();
                                                    let mut has_prefix = false;
                                                    if goal.is_active_goal {
                                                        bot_job.append(
                                                            t(lang, "goals.badge_goal"),
                                                            0.0,
                                                            egui::TextFormat {
                                                                font_id: Self::font_mono_bold(9.5),
                                                                color: accent,
                                                                ..Default::default()
                                                            },
                                                        );
                                                        has_prefix = true;
                                                    }
                                                    if goal.notify_on_reach {
                                                        bot_job.append(
                                                            t(lang, "goals.badge_alert"),
                                                            if has_prefix { 8.0 } else { 0.0 },
                                                            egui::TextFormat {
                                                                font_id: Self::font_mono_bold(9.5),
                                                                color: ACCENT_GREEN,
                                                                ..Default::default()
                                                            },
                                                        );
                                                        has_prefix = true;
                                                    }
                                                    if !sub_parts.is_empty() {
                                                        bot_job.append(
                                                            &sub_parts.join("  |  "),
                                                            if has_prefix { 8.0 } else { 0.0 },
                                                            egui::TextFormat {
                                                                font_id: FontId::proportional(10.0),
                                                                color: TEXT_MUTED,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    }
                                                    if !bot_job.sections.is_empty() {
                                                        let bot_max_w =
                                                            (main_r.right() - text_left - 2.0)
                                                                .max(24.0);
                                                        bot_job.wrap = egui::text::TextWrapping {
                                                            max_width: bot_max_w,
                                                            max_rows: 1,
                                                            break_anywhere: true,
                                                            overflow_character: Some('…'),
                                                        };
                                                        let bot_g = p.layout_job(bot_job);
                                                        p.galley(
                                                            egui::pos2(
                                                                text_left,
                                                                bot_cy - bot_g.size().y * 0.5,
                                                            ),
                                                            bot_g,
                                                            TEXT_MUTED,
                                                        );
                                                    }

                                                    if main_resp.clicked() {
                                                        row_clicked = true;
                                                    }

                                                    // Independent non-overlapping `x` delete button (zero click interception!)
                                                    let (del_r, del_resp) = ui.allocate_exact_size(
                                                        Vec2::new(del_w, row_h),
                                                        egui::Sense::click(),
                                                    );
                                                    if del_resp.hovered() {
                                                        row_hovered = true;
                                                        ui.painter().rect_filled(
                                                            del_r.shrink2(Vec2::new(1.0, 7.0)),
                                                            CornerRadius::same(3),
                                                            Color32::from_rgba_unmultiplied(
                                                                217, 107, 107, 36,
                                                            ),
                                                        );
                                                    }
                                                    ui.painter().text(
                                                        del_r.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        "x",
                                                        Self::font_mono_bold(11.0),
                                                        if del_resp.hovered() {
                                                            ACCENT_RED
                                                        } else {
                                                            TEXT_MUTED
                                                        },
                                                    );
                                                    if del_resp.clicked() {
                                                        delete_goal_id = Some(goal.id);
                                                    }
                                                    del_resp
                                                        .on_hover_text(t(lang, "goals.remove_tip"));
                                                },
                                            );
                                            (row_hovered, row_clicked)
                                        });

                                    let card_rect = frame_resp.response.rect;
                                    let (row_hovered, row_clicked) = frame_resp.inner;
                                    if row_clicked {
                                        self.selected_goal_id = Some(goal.id);
                                        self.goal_dissolve.sync_key(goal.id);
                                    }
                                    let is_visual_sel = is_sel || row_clicked;
                                    let row_blend = if row_clicked { 0.0 } else { sel_blend };
                                    let frame_shape = if goal.is_active_goal {
                                        build_poe_goal_frame_shapes(
                                            card_rect,
                                            is_visual_sel,
                                            row_hovered,
                                            row_blend,
                                            theme,
                                        )
                                    } else {
                                        build_list_card_frame_shapes(
                                            card_rect,
                                            is_visual_sel,
                                            row_hovered,
                                            row_blend,
                                            theme.accent,
                                        )
                                    };
                                    ui.painter().set(bg_idx, frame_shape);
                                }
                            });
                            if let Some(gid) = delete_goal_id {
                                if self.selected_goal_id == Some(gid) {
                                    self.selected_goal_id = None;
                                }
                                let cmd = if is_poe2 {
                                    TrackerCommand::RemovePoe2TrackedGoal(gid)
                                } else {
                                    TrackerCommand::RemoveTrackedGoal(gid)
                                };
                                self.handle.send(cmd);
                            }
                            self.scroll_feels
                                .entry("goals_list")
                                .or_default()
                                .end(ui.ctx(), &out, ui.painter());
                        }
                    });
                },
            );

            // Right column: 3-card layout — [Goal Tracking | Item Tooltip] equal-size on top,
            // compact Historic Price card stretching underneath both (stationary cards, 165ms cross-dissolve).
            let mut goal_slots: Vec<(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)> =
                Vec::with_capacity(3);
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    let selected_goal: Option<&TrackedGoal> = self
                        .selected_goal_id
                        .and_then(|id| goals.iter().find(|g| g.id == id))
                        .or_else(|| goals.iter().find(|g| g.is_active_goal))
                        .or_else(|| goals.first());

                    let Some(goal) = selected_goal else {
                        column_card(ui, right_w, col_h, |ui| {
                            ui.add_space((col_h * 0.30).max(40.0));
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(t(lang, "goals.inspector_title"))
                                        .font(Self::font_poe_smallcaps(18.0))
                                        .color(accent),
                                );
                                ui.add_space(8.0);
                                let empty_inspector_msg = if is_poe2 {
                                    t(lang, "goals.inspector_body_poe2")
                                } else {
                                    t(lang, "goals.inspector_body_poe1")
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(empty_inspector_msg)
                                            .font(FontId::proportional(12.0))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        return;
                    };

                    let poe1_price = (!is_poe2).then(|| state.lookup_goal_price(goal)).flatten();
                    let poe2_price = is_poe2.then(|| state.lookup_poe2_goal_price(goal)).flatten();
                    let is_poe2_mageblood =
                        is_poe2 && crate::goals::is_poe2_mageblood_goal(&goal.name);
                    let is_custom_poe2_mageblood =
                        is_poe2_mageblood && !goal.variant.trim().is_empty();
                    let unit_chaos = if is_poe2 {
                        state.poe2_goal_unit_exalted(goal)
                    } else {
                        poe1_price
                            .map(|e| e.chaos)
                            .filter(|&v| v > 0.0)
                            .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
                            .or_else(|| goal.history.last().map(|p| p.chaos_value))
                            .unwrap_or(0.0)
                    };
                    let target_chaos = unit_chaos * goal.target_qty.max(1) as f64;
                    let change_7d = poe2_price
                        .and_then(|e| e.change_7d_pct)
                        .or_else(|| poe1_price.and_then(|e| e.change_7d_pct));
                    let current_budget = if is_poe2 {
                        state.poe2_total_exalted
                    } else {
                        state.total_chaos
                    };
                    let eta = if is_poe2 {
                        estimate_goal_eta(
                            target_chaos,
                            state.poe2_total_exalted,
                            &state.poe2_net_worth_history,
                            state.poe2_session_exalted_per_hour(),
                        )
                    } else {
                        estimate_goal_eta(
                            target_chaos,
                            state.total_chaos,
                            &state.net_worth_history,
                            state.session_chaos_per_hour(),
                        )
                    };
                    let (rarity_col, _, _) = poe_rarity_palette(goal.effective_item_class());

                    // TOP ROW: Goal Tracking Card (left) + Authentic Item Tooltip Card (right), exact same dynamic height!
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = split_gap;

                        // Top-Left Card: Vertically stacked Goal Tracking (header strip stays rock-solid; content dissolves)
                        column_card(ui, top_left_w, top_card_h, |ui| {
                            let c0 = ui.clip_rect();
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let inner_w = ui.available_width();
                            let inner_h = (top_card_h - 30.0).max(180.0);

                            // Control Strip: Eyebrow + uniform 24px controls (`-`, `1x`, `+`, `Set Goal`/`ACTIVE`, `Sync`, `Bell`)
                            const CTRL_H: f32 = 24.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, CTRL_H),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().interact_size.y = CTRL_H;
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.spacing_mut().button_padding = Vec2::new(7.0, 0.0);

                                    // Bell Notification Toggle (exact 24x24, left-click toggle, right-click test)
                                    let (bell_rect, bell_resp) = ui.allocate_exact_size(
                                        Vec2::new(CTRL_H, CTRL_H),
                                        egui::Sense::click(),
                                    );
                                    paint_bell_button(
                                        ui.painter(),
                                        bell_rect,
                                        goal.notify_on_reach,
                                        bell_resp.hovered(),
                                        theme,
                                    );
                                    if bell_resp.clicked() {
                                        let cmd = if is_poe2 {
                                            TrackerCommand::TogglePoe2GoalNotify(goal.id)
                                        } else {
                                            TrackerCommand::ToggleGoalNotify(goal.id)
                                        };
                                        self.handle.send(cmd);
                                    } else if bell_resp.secondary_clicked() {
                                        let cmd = if is_poe2 {
                                            TrackerCommand::TestPoe2GoalNotification(goal.id)
                                        } else {
                                            TrackerCommand::TestGoalNotification(goal.id)
                                        };
                                        self.handle.send(cmd);
                                    }
                                    bell_resp.on_hover_text(if goal.notify_on_reach {
                                        t(lang, "goals.alert_armed_tip")
                                    } else {
                                        t(lang, "goals.alert_off_tip")
                                    });

                                    // Refresh details button (exact 24px tall)
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(t(lang, "common.sync"))
                                                    .font(FontId::proportional(10.5))
                                                    .color(TEXT_SECONDARY),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(42.0, CTRL_H)),
                                        )
                                        .on_hover_text(t(lang, "goals.refresh_tip"))
                                        .clicked()
                                    {
                                        let cmd = if is_poe2 {
                                            TrackerCommand::RefreshPoe2GoalDetails(goal.id)
                                        } else {
                                            TrackerCommand::RefreshGoalDetails(goal.id)
                                        };
                                        self.handle.send(cmd);
                                    }

                                    // Active Goal badge / button (exact 24px tall)
                                    if goal.is_active_goal {
                                        let active_lbl = t(lang, "goals.active_btn");
                                        let active_w = (ui
                                            .painter()
                                            .layout_no_wrap(
                                                active_lbl.to_string(),
                                                Self::font_mono_bold(9.5),
                                                accent,
                                            )
                                            .size()
                                            .x
                                            + 14.0)
                                            .max(54.0);
                                        let (badge_r, _) = ui.allocate_exact_size(
                                            Vec2::new(active_w, CTRL_H),
                                            egui::Sense::hover(),
                                        );
                                        let p = ui.painter();
                                        p.rect_filled(
                                            badge_r,
                                            CornerRadius::same(4),
                                            accent_badge_bg,
                                        );
                                        p.rect_stroke(
                                            badge_r,
                                            CornerRadius::same(4),
                                            Stroke::new(1.0_f32, accent_dim),
                                            egui::StrokeKind::Inside,
                                        );
                                        p.text(
                                            badge_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            active_lbl,
                                            Self::font_mono_bold(9.5),
                                            accent,
                                        );
                                    } else if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(t(lang, "goals.set_goal_btn"))
                                                    .font(Self::font_semibold(10.5))
                                                    .color(accent),
                                            )
                                            .fill(BG_CARD_ALT)
                                            .stroke(Stroke::new(1.0_f32, accent_dim))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(62.0, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        let cmd = if is_poe2 {
                                            TrackerCommand::SetPoe2ActiveGoal(goal.id)
                                        } else {
                                            TrackerCommand::SetActiveGoal(goal.id)
                                        };
                                        self.handle.send(cmd);
                                    }

                                    // Uniform square 24x24 Qty stepper (`- 1x +`)
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("+").font(Self::font_mono_bold(11.0)),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(CTRL_H, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        let next_qty = goal.target_qty.saturating_add(1);
                                        let cmd = if is_poe2 {
                                            TrackerCommand::SetPoe2GoalQuantity {
                                                id: goal.id,
                                                qty: next_qty,
                                            }
                                        } else {
                                            TrackerCommand::SetGoalQuantity {
                                                id: goal.id,
                                                qty: next_qty,
                                            }
                                        };
                                        self.handle.send(cmd);
                                    }
                                    ui.label(
                                        RichText::new(format!("{}x", goal.target_qty))
                                            .font(Self::font_mono_bold(10.5))
                                            .color(TEXT_PRIMARY),
                                    );
                                    if ui
                                        .add_enabled(
                                            goal.target_qty > 1,
                                            egui::Button::new(
                                                RichText::new("-").font(Self::font_mono_bold(11.0)),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(CTRL_H, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        let next_qty = goal.target_qty.saturating_sub(1).max(1);
                                        let cmd = if is_poe2 {
                                            TrackerCommand::SetPoe2GoalQuantity {
                                                id: goal.id,
                                                qty: next_qty,
                                            }
                                        } else {
                                            TrackerCommand::SetGoalQuantity {
                                                id: goal.id,
                                                qty: next_qty,
                                            }
                                        };
                                        self.handle.send(cmd);
                                    }

                                    ui.add_space(4.0);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let hdr_lbl = if inner_w < 300.0 {
                                                t(lang, "goals.badge_goal")
                                            } else {
                                                t(lang, "goals.goal_tracking")
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(hdr_lbl)
                                                        .font(Self::font_semibold(10.0))
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );

                            ui.add_space(10.0);
                            let s0 = next_shape_idx(ui.ctx(), ui.layer_id());

                            // Stack 1: Icon + Name + Properties (left) <-> "Can buy now" / Estimated Farming Time (right)
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, 48.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    self.icons.paint_icon(ui, &goal.icon, 36.0);
                                    ui.add_space(8.0);

                                    let eta_col_w = (inner_w * 0.36).clamp(100.0, 160.0);
                                    let name_col_w = (inner_w - 44.0 - eta_col_w - 8.0).max(70.0);

                                    // Item Name (Fontin SmallCaps) & concise properties
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(name_col_w, 48.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_min_width(name_col_w);
                                            ui.set_max_width(name_col_w);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.add_space(2.0);
                                            let (goal_title_sz, _) = fit_single_font_size(
                                                ui.painter(),
                                                &goal.name,
                                                Self::font_poe_smallcaps,
                                                name_col_w,
                                                16.0,
                                                12.0,
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&goal.name)
                                                        .font(Self::font_poe_smallcaps(
                                                            goal_title_sz,
                                                        ))
                                                        .color(rarity_col),
                                                )
                                                .truncate(),
                                            );
                                            let mut props: Vec<String> = Vec::new();
                                            if !goal.variant.is_empty() {
                                                props.push(goal.variant.clone());
                                            } else if !goal.base_type.is_empty()
                                                && !goal.base_type.eq_ignore_ascii_case(&goal.name)
                                            {
                                                props.push(goal.base_type.clone());
                                            } else if let Some(p0) = goal.properties.first() {
                                                props.push(p0.clone());
                                            }
                                            if let Some(pct) = change_7d {
                                                if pct.abs() >= 0.5 {
                                                    let s = if pct > 0.0 { "+" } else { "" };
                                                    props.push(format!("7d {s}{pct:.0}%"));
                                                }
                                            }
                                            let prop_str = if props.is_empty() {
                                                goal.raw_category.clone()
                                            } else {
                                                props.join("  |  ")
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(prop_str)
                                                        .font(FontId::proportional(11.0))
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // Right side: "Can buy now" OR Estimated Farming Time + rate basis
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(eta_col_w, 48.0),
                                        egui::Layout::top_down(egui::Align::RIGHT),
                                        |ui| {
                                            ui.set_min_width(eta_col_w);
                                            ui.set_max_width(eta_col_w);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.add_space(2.0);
                                            let (eta_main, eta_col) = match eta.eta_hours {
                                                Some(h) if h <= 0.01 => (
                                                    t(lang, "goals.can_buy_now").to_string(),
                                                    ACCENT_GREEN,
                                                ),
                                                Some(h) => {
                                                    let eta_s =
                                                        format_eta_hours_localized(lang, h);
                                                    (
                                                        tf(
                                                            lang,
                                                            "goals.est_eta",
                                                            &[("eta", &eta_s)],
                                                        ),
                                                        accent,
                                                    )
                                                }
                                                None if eta.basis == EtaBasis::NoRecentGain => (
                                                    t(lang, "goals.eta_no_gain").to_string(),
                                                    TEXT_MUTED,
                                                ),
                                                None => (
                                                    t(lang, "goals.eta_pending").to_string(),
                                                    TEXT_MUTED,
                                                ),
                                            };
                                            let (eta_sz, _) = fit_single_font_size(
                                                ui.painter(),
                                                &eta_main,
                                                Self::font_mono_bold,
                                                eta_col_w,
                                                13.0,
                                                10.5,
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(eta_main)
                                                        .font(Self::font_mono_bold(eta_sz))
                                                        .color(eta_col),
                                                )
                                                .truncate(),
                                            );
                                            let eta_sub = if eta.remaining_chaos <= 0.5 {
                                                t(lang, "goals.ready_to_trade").to_string()
                                            } else if let Some(c_hr) = eta.chaos_per_hour {
                                                format!("{:.1} div/hr", c_hr / div_rate)
                                            } else if eta.basis == EtaBasis::NoRecentGain {
                                                t(lang, "goals.no_recent_gain_short").to_string()
                                            } else if is_poe2 {
                                                t(lang, "goals.stash_sync_pending").to_string()
                                            } else {
                                                t(lang, "goals.sync_two_snapshots").to_string()
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(eta_sub)
                                                        .font(FontId::proportional(10.5))
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );

                            ui.add_space(12.0);

                            // Stack 2: Budget / Target Cost <-> Surplus or Remaining
                            egui::Frame::new()
                                .fill(BG_CARD_ALT)
                                .corner_radius(CornerRadius::same(3))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    let box_w = (inner_w - 22.0).max(120.0);
                                    ui.set_min_width(box_w);
                                    ui.set_max_width(box_w);
                                    let left_m_w = (box_w * 0.58).floor().max(80.0);
                                    let right_m_w = (box_w - left_m_w - 8.0).max(60.0);

                                    ui.allocate_ui_with_layout(
                                        Vec2::new(box_w, 40.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(left_m_w, 40.0),
                                                egui::Layout::top_down(egui::Align::LEFT),
                                                |ui| {
                                                    ui.set_min_width(left_m_w);
                                                    ui.set_max_width(left_m_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(t(
                                                                lang,
                                                                "goals.budget_target",
                                                            ))
                                                            .font(Self::font_semibold(9.5))
                                                            .color(TEXT_MUTED),
                                                        )
                                                        .truncate(),
                                                    );
                                                    let budget_str = format!(
                                                        "{} / {}",
                                                        format_goal_currency(
                                                            current_budget,
                                                            div_rate,
                                                            is_poe2,
                                                        ),
                                                        format_goal_currency(
                                                            target_chaos,
                                                            div_rate,
                                                            is_poe2,
                                                        )
                                                    );
                                                    let (budget_sz, _) = fit_single_font_size(
                                                        ui.painter(),
                                                        &budget_str,
                                                        Self::font_mono_bold,
                                                        left_m_w,
                                                        12.5,
                                                        9.5,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(budget_str)
                                                                .font(Self::font_mono_bold(
                                                                    budget_sz,
                                                                ))
                                                                .color(TEXT_PRIMARY),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );

                                            ui.add_space(8.0);

                                            ui.allocate_ui_with_layout(
                                                Vec2::new(right_m_w, 40.0),
                                                egui::Layout::top_down(egui::Align::RIGHT),
                                                |ui| {
                                                    ui.set_min_width(right_m_w);
                                                    ui.set_max_width(right_m_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let (lbl, val, col) = if eta.remaining_chaos <= 0.5
                                                    {
                                                        let surplus =
                                                            (current_budget - target_chaos)
                                                                .max(0.0);
                                                        (
                                                            t(lang, "goals.surplus"),
                                                            format!(
                                                                "+{}",
                                                                format_goal_currency(
                                                                    surplus, div_rate, is_poe2,
                                                                )
                                                            ),
                                                            ACCENT_GREEN,
                                                        )
                                                    } else {
                                                        (
                                                            t(lang, "goals.remaining"),
                                                            format_goal_currency(
                                                                eta.remaining_chaos,
                                                                div_rate,
                                                                is_poe2,
                                                            ),
                                                            accent,
                                                        )
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(lbl)
                                                                .font(Self::font_semibold(9.5))
                                                                .color(TEXT_MUTED),
                                                        )
                                                        .truncate(),
                                                    );
                                                    let (rem_sz, _) = fit_single_font_size(
                                                        ui.painter(),
                                                        &val,
                                                        Self::font_mono_bold,
                                                        right_m_w,
                                                        12.5,
                                                        9.5,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(val)
                                                                .font(Self::font_mono_bold(rem_sz))
                                                                .color(col),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });

                            // 7-Day Trend Graph expands smoothly into all remaining middle vertical space
                            let used_before_trend = 24.0 + 10.0 + 48.0 + 12.0 + 58.0;
                            let progress_reserve = 30.0;
                            let avail_mid_h = (inner_h - used_before_trend - progress_reserve).floor();

                            let trend_pts: Vec<f32> = poe2_price
                                .filter(|e| e.sparkline.len() >= 2)
                                .map(|e| e.sparkline.clone())
                                .or_else(|| {
                                    poe1_price
                                        .filter(|e| e.sparkline.len() >= 2)
                                        .map(|e| e.sparkline.clone())
                                })
                                .unwrap_or_else(|| {
                                    let tail: Vec<&GoalHistoryPoint> = goal
                                        .history
                                        .iter()
                                        .rev()
                                        .take(7)
                                        .collect::<Vec<_>>()
                                        .into_iter()
                                        .rev()
                                        .collect();
                                    if tail.len() >= 2 {
                                        let base = tail[0].chaos_value.max(0.01);
                                        tail.iter()
                                            .map(|p| (((p.chaos_value - base) / base) * 100.0) as f32)
                                            .collect()
                                    } else {
                                        Vec::new()
                                    }
                                });

                            if avail_mid_h >= 72.0 && trend_pts.len() >= 2 {
                                ui.add_space(10.0);
                                let trend_box_h = (avail_mid_h - 20.0).clamp(64.0, 260.0).floor();
                                render_goal_7d_mini_chart(
                                    ui,
                                    lang,
                                    inner_w,
                                    trend_box_h,
                                    &trend_pts,
                                    change_7d,
                                );
                                let leftover = (avail_mid_h - 10.0 - trend_box_h).max(8.0);
                                ui.add_space(leftover);
                            } else {
                                ui.add_space(avail_mid_h.max(8.0));
                            }

                            // Stack 3: Progress Bar with Percentage
                            ui.horizontal(|ui| {
                                ui.set_min_height(15.0);
                                let basis_txt = if is_poe2
                                    && eta.chaos_per_hour.is_none()
                                    && eta.basis == EtaBasis::NeedSnapshots
                                {
                                    t(lang, "goals.live_poe2_target").to_string()
                                } else {
                                    format_eta_basis_localized(lang, eta.basis)
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(basis_txt)
                                            .font(FontId::proportional(10.0))
                                            .color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let pct_text = format!("{:.1}%", eta.progress_frac * 100.0);
                                        ui.label(
                                            RichText::new(pct_text)
                                                .font(Self::font_mono_bold(11.0))
                                                .color(if eta.progress_frac >= 0.999 {
                                                    ACCENT_GREEN
                                                } else {
                                                    accent
                                                }),
                                        );
                                    },
                                );
                            });
                            ui.add_space(5.0);
                            let (bar_r, _) = ui.allocate_exact_size(
                                Vec2::new(inner_w, 9.0),
                                egui::Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(bar_r, CornerRadius::same(4), BG_INPUT);
                            p.rect_stroke(
                                bar_r,
                                CornerRadius::same(4),
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                                egui::StrokeKind::Inside,
                            );
                            let fill_w = (bar_r.width() * eta.progress_frac).clamp(
                                if eta.progress_frac > 0.0 { 4.0 } else { 0.0 },
                                bar_r.width(),
                            );
                            if fill_w > 0.0 {
                                let fill_col = if eta.progress_frac >= 0.999 {
                                    ACCENT_GREEN
                                } else {
                                    accent
                                };
                                p.rect_filled(
                                    egui::Rect::from_min_size(
                                        bar_r.min,
                                        Vec2::new(fill_w, bar_r.height()),
                                    ),
                                    CornerRadius::same(4),
                                    fill_col,
                                );
                            }
                            let e0 = next_shape_idx(ui.ctx(), ui.layer_id());
                            goal_slots.push((s0, e0, c0));
                        });

                        // Top-Right Card: Authentic Path of Exile Item Tooltip (eyebrow & Copy Name stay solid; tooltip dissolves)
                        column_card(ui, top_right_w, top_card_h, |ui| {
                            let c1 = ui.clip_rect();
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let tip_inner_w = ui.available_width();
                            ui.allocate_ui_with_layout(
                                Vec2::new(tip_inner_w, 24.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().interact_size.y = 24.0;
                                    ui.spacing_mut().button_padding = Vec2::new(8.0, 0.0);
                                    ui.label(
                                        RichText::new(t(lang, "goals.item_tooltip"))
                                            .font(Self::font_semibold(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let just_copied = self
                                                .copied_goal_toast
                                                .is_some_and(|(cid, t)| {
                                                    cid == goal.id
                                                        && t.elapsed() < Duration::from_millis(1500)
                                                });
                                            if just_copied {
                                                ui.ctx().request_repaint_after(
                                                    Duration::from_millis(250),
                                                );
                                            }
                                            let copy_lbl = if just_copied {
                                                t(lang, "goals.copied_short")
                                            } else {
                                                t(lang, "goals.copy_name")
                                            };
                                            let copy_btn = egui::Button::new(
                                                RichText::new(copy_lbl)
                                                    .font(FontId::proportional(10.5))
                                                    .color(if just_copied {
                                                        ACCENT_GREEN
                                                    } else {
                                                        TEXT_SECONDARY
                                                    }),
                                            )
                                            .fill(BG_CARD_ALT)
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if just_copied {
                                                    ACCENT_GREEN
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(68.0, 22.0));
                                            if ui
                                                .add(copy_btn)
                                                .on_hover_text(t(lang, "goals.copy_name_tip"))
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(goal.name.clone());
                                                self.copied_goal_toast =
                                                    Some((goal.id, Instant::now()));
                                            }

                                            if is_custom_poe2_mageblood {
                                                let lc_s = goal.listing_count.to_string();
                                                let (lbl, col, hover) = if goal.listing_count > 0 {
                                                    (
                                                        tf(
                                                            lang,
                                                            "goals.on_trade2",
                                                            &[("count", &lc_s)],
                                                        ),
                                                        accent,
                                                        t(lang, "goals.on_trade2_tip"),
                                                    )
                                                } else {
                                                    (
                                                        tf(
                                                            lang,
                                                            "goals.on_trade2",
                                                            &[("count", "0")],
                                                        ),
                                                        TEXT_MUTED,
                                                        t(lang, "goals.zero_trade2_tip"),
                                                    )
                                                };
                                                ui.label(
                                                    RichText::new(lbl)
                                                        .font(Self::font_mono(10.5))
                                                        .color(col),
                                                )
                                                .on_hover_text(hover);
                                            } else if goal.listing_count > 0 {
                                                let lc_s = goal.listing_count.to_string();
                                                ui.label(
                                                    RichText::new(tf(
                                                        lang,
                                                        "goals.listed",
                                                        &[("count", &lc_s)],
                                                    ))
                                                    .font(Self::font_mono(10.5))
                                                    .color(TEXT_MUTED),
                                                );
                                            }
                                        },
                                    );
                                },
                            );
                            ui.add_space(6.0);
                            let s1 = next_shape_idx(ui.ctx(), ui.layer_id());

                            let scroll_h = (top_card_h - 30.0 - 24.0 - 6.0).max(110.0);
                            let tip_offset = self
                                .scroll_feels
                                .entry("goal_tooltip")
                                .or_default()
                                .begin(ui.ctx(), ui.layer_id());
                            let mut sa = egui::ScrollArea::vertical()
                                .id_salt("goal_tooltip_scroll")
                                .auto_shrink([false, false])
                                .max_height(scroll_h);
                            if let Some(off) = tip_offset {
                                sa = sa.vertical_scroll_offset(off);
                            }
                            let tip_out = sa.show(ui, |ui| {
                                if is_poe2_mageblood {
                                    self.render_poe2_mageblood_affix_selector(ui, lang, goal);
                                    ui.add_space(6.0);
                                }
                                self.render_poe_item_tooltip(
                                    ui,
                                    lang,
                                    goal,
                                    unit_chaos,
                                    div_rate,
                                    change_7d,
                                );
                            });
                            let measured_h = tip_out.content_size.y;
                            if measured_h > 40.0 {
                                let key = (goal.id, tooltip_w_bucket);
                                if self.goal_tooltip_heights.len() >= 128
                                    && !self.goal_tooltip_heights.contains_key(&key)
                                {
                                    self.goal_tooltip_heights
                                        .retain(|&(_, wb), _| wb == tooltip_w_bucket);
                                    if self.goal_tooltip_heights.len() >= 128 {
                                        self.goal_tooltip_heights.clear();
                                    }
                                }
                                let prev = self.goal_tooltip_heights.insert(key, measured_h);
                                if prev.is_none_or(|p| (p - measured_h).abs() > 2.0) {
                                    ui.ctx().request_repaint();
                                }
                            }
                            self.scroll_feels
                                .entry("goal_tooltip")
                                .or_default()
                                .end(ui.ctx(), &tip_out, ui.painter());
                            let e1 = next_shape_idx(ui.ctx(), ui.layer_id());
                            goal_slots.push((s1, e1, c1));
                        });
                    });

                    ui.add_space(split_gap);

                    // BOTTOM ROW: Compact Historic Price Chart (eyebrow & unit toggle stay solid; stats & curve dissolve)
                    column_card(ui, right_w, bottom_h, |ui| {
                        let c2 = ui.clip_rect();
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.set_min_height(24.0);
                            ui.label(
                                RichText::new(t(lang, "goals.historic_price"))
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            if is_poe2 {
                                let price_lg = if state.poe2_prices.league.trim().is_empty() {
                                    state.config.poe2_league.as_str()
                                } else {
                                    state.poe2_prices.league.as_str()
                                };
                                let scout_lg = state.poe2_prices.scout_league.as_str();
                                let (badge_txt, badge_tip) = if is_custom_poe2_mageblood {
                                    let base_lg = if scout_lg.is_empty() {
                                        price_lg
                                    } else {
                                        scout_lg
                                    };
                                    (
                                        tf(
                                            lang,
                                            "goals.badge_roll",
                                            &[("base", base_lg), ("league", price_lg)],
                                        ),
                                        tf(
                                            lang,
                                            "goals.badge_roll_tip",
                                            &[("base", base_lg), ("league", price_lg)],
                                        ),
                                    )
                                } else if goal.raw_category.starts_with("Unique") {
                                    if !scout_lg.is_empty()
                                        && !scout_lg.eq_ignore_ascii_case(price_lg)
                                    {
                                        (
                                            tf(
                                                lang,
                                                "goals.badge_scaled",
                                                &[("scout", scout_lg), ("league", price_lg)],
                                            ),
                                            tf(
                                                lang,
                                                "goals.badge_scaled_tip",
                                                &[("scout", scout_lg), ("league", price_lg)],
                                            ),
                                        )
                                    } else if !scout_lg.is_empty() {
                                        (
                                            format!("poe2scout: {scout_lg}"),
                                            tf(lang, "goals.badge_scout_tip", &[("scout", scout_lg)]),
                                        )
                                    } else {
                                        (
                                            tf(lang, "goals.badge_economy", &[("league", price_lg)]),
                                            tf(
                                                lang,
                                                "goals.badge_economy_tip",
                                                &[("league", price_lg)],
                                            ),
                                        )
                                    }
                                } else {
                                    (
                                        format!("poe.ninja: {price_lg}"),
                                        tf(lang, "goals.badge_ninja_tip", &[("league", price_lg)]),
                                    )
                                };
                                ui.add_space(4.0);
                                let badge_max_w = (ui.available_width() - 122.0).max(40.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(badge_max_w, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(badge_txt)
                                                    .font(Self::font_mono(9.5))
                                                    .color(TEXT_MUTED),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(badge_tip);
                                    },
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .selectable_label(
                                            self.goal_chart_unit == CurrencyUnit::Chaos,
                                            RichText::new(if is_poe2 {
                                                t(lang, "common.exalted")
                                            } else {
                                                t(lang, "common.chaos")
                                            })
                                            .font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        self.goal_chart_unit = CurrencyUnit::Chaos;
                                    }
                                    if ui
                                        .selectable_label(
                                            self.goal_chart_unit == CurrencyUnit::Divine,
                                            RichText::new(t(lang, "common.divine"))
                                                .font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        self.goal_chart_unit = CurrencyUnit::Divine;
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        let s2 = next_shape_idx(ui.ctx(), ui.layer_id());

                        let (low_c, high_c, span_pct) = if goal.history.is_empty() {
                            (unit_chaos, unit_chaos, change_7d)
                        } else {
                            let lo = goal
                                .history
                                .iter()
                                .map(|p| p.chaos_value)
                                .fold(f64::INFINITY, f64::min);
                            let hi = goal
                                .history
                                .iter()
                                .map(|p| p.chaos_value)
                                .fold(f64::NEG_INFINITY, f64::max);
                            let first = goal.history[0].chaos_value.max(0.01);
                            let last = goal.history.last().map(|p| p.chaos_value).unwrap_or(first);
                            (lo, hi, Some(((last - first) / first) * 100.0))
                        };

                        ui.horizontal(|ui| {
                            ui.set_min_height(16.0);
                            let pct_str = match span_pct {
                                Some(p) if p.abs() >= 0.5 => {
                                    let s = if p > 0.0 { "+" } else { "" };
                                    let ps = format!("{p:.1}");
                                    tf(lang, "goals.trend_val", &[("sign", s), ("pct", &ps)])
                                }
                                _ => t(lang, "goals.trend_zero").to_string(),
                            };
                            let low_s = format_goal_currency(low_c, div_rate, is_poe2);
                            let high_s = format_goal_currency(high_c, div_rate, is_poe2);
                            let cur_s = format_goal_currency(unit_chaos, div_rate, is_poe2);
                            let stats_line = if is_custom_poe2_mageblood {
                                tf(
                                    lang,
                                    "goals.stats_line_roll",
                                    &[
                                        ("low", &low_s),
                                        ("high", &high_s),
                                        ("cur", &cur_s),
                                        ("trend", &pct_str),
                                    ],
                                )
                            } else {
                                tf(
                                    lang,
                                    "goals.stats_line",
                                    &[
                                        ("low", &low_s),
                                        ("high", &high_s),
                                        ("cur", &cur_s),
                                        ("trend", &pct_str),
                                    ],
                                )
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(stats_line)
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_SECONDARY),
                                )
                                .truncate(),
                            );
                        });
                        ui.add_space(8.0);

                        let chart_h = (bottom_h - 30.0 - 24.0 - 6.0 - 16.0 - 8.0).max(80.0);
                        if goal.history.is_empty() {
                            ui.add_space((chart_h * 0.4).max(20.0));
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(if is_poe2 {
                                        t(lang, "goals.loading_history_poe2")
                                    } else {
                                        t(lang, "goals.loading_history_poe1")
                                    })
                                    .font(FontId::proportional(11.5))
                                    .color(TEXT_MUTED),
                                );
                            });
                        } else {
                            render_goal_price_chart(
                                ui,
                                &goal.history,
                                div_rate,
                                self.goal_chart_unit == CurrencyUnit::Divine,
                                chart_h,
                                is_poe2,
                            );
                        }
                        let e2 = next_shape_idx(ui.ctx(), ui.layer_id());
                        goal_slots.push((s2, e2, c2));
                    });
                },
            );
            self.goal_dissolve
                .apply(ui.ctx(), ui.layer_id(), &goal_slots);
        });
    }

    /// Renders the 4-slot PoE 2 `Mage's Legacy` affix selector above the `Mageblood` tooltip,
    /// letting players choose any combination (including duplicate stacks) and fetch live Trade 2
    /// pricing for that exact roll.
    pub(super) fn render_poe2_mageblood_affix_selector(
        &mut self,
        ui: &mut egui::Ui,
        lang: AppLanguage,
        goal: &TrackedGoal,
    ) {
        let mut slots = crate::goals::parse_poe2_mageblood_slots(&goal.variant);
        let any_selected = slots.iter().any(|s| s.is_some());
        let mut changed = false;

        egui::Frame::new()
            .fill(BG_CARD_ALT)
            .corner_radius(CornerRadius::same(4))
            .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                let inner_w = ui.available_width().max(140.0);
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.spacing_mut().item_spacing.y = 5.0;

                // Header row: title + live Trade 2 note + optional Clear button
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "goals.mages_legacy_title"))
                            .font(Self::font_semibold(9.5))
                            .color(POE2_ACCENT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if any_selected
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(t(lang, "common.clear"))
                                            .font(FontId::proportional(10.0))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(3))
                                    .min_size(Vec2::new(40.0, 18.0)),
                                )
                                .on_hover_text(t(lang, "goals.mages_legacy_clear_tip"))
                                .clicked()
                        {
                            slots = [None; 4];
                            changed = true;
                        }
                        ui.label(
                            RichText::new("Trade 2")
                                .font(Self::font_mono(9.0))
                                .color(TEXT_MUTED),
                        )
                        .on_hover_text(t(lang, "goals.mages_legacy_trade_tip"));
                    });
                });

                // 2x2 grid of 4 affix slots
                let col_gap = 6.0_f32;
                let slot_w = ((inner_w - col_gap) * 0.5).floor().max(64.0);
                for row_start in [0usize, 2usize] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = col_gap;
                        for offset in 0..2 {
                            let idx = row_start + offset;
                            let slot_n = (idx + 1).to_string();
                            let cur_label = match slots[idx] {
                                Some(name) => format!("{slot_n}: {name}"),
                                None => tf(lang, "goals.slot_any", &[("slot", &slot_n)]),
                            };
                            let prev = slots[idx];
                            let combo_resp = egui::ComboBox::from_id_salt((
                                "poe2_mageblood_slot",
                                goal.id,
                                idx,
                            ))
                            .width(slot_w)
                            .selected_text(
                                RichText::new(cur_label)
                                    .font(FontId::proportional(11.0))
                                    .color(if prev.is_some() {
                                        TEXT_PRIMARY
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut slots[idx],
                                    None,
                                    t(lang, "goals.any_unfiltered"),
                                );
                                for leg in crate::goals::POE2_MAGES_LEGACIES {
                                    let opt_label = format!("{} ({})", leg.name, leg.short_effect);
                                    ui.selectable_value(&mut slots[idx], Some(leg.name), opt_label)
                                        .on_hover_text(format!(
                                            "Legacy of {}: {}",
                                            leg.name, leg.full_effect
                                        ));
                                }
                            });
                            if let Some(sel_name) = slots[idx] {
                                if let Some(leg) = crate::goals::lookup_poe2_mages_legacy(sel_name) {
                                    combo_resp.response.on_hover_text(format!(
                                        "Legacy of {}: {}",
                                        leg.name, leg.full_effect
                                    ));
                                }
                            }
                            if slots[idx] != prev {
                                changed = true;
                            }
                        }
                    });
                }

                // Duplicate-stacking summary footer
                let dupes = crate::goals::poe2_mageblood_duplicate_count(&slots);
                let note = if !slots.iter().any(|s| s.is_some()) {
                    t(lang, "goals.mages_legacy_hint").to_string()
                } else if dupes > 0 {
                    let dup_s = dupes.to_string();
                    let min_s = (dupes * 25).to_string();
                    let max_s = (dupes * 50).to_string();
                    let word = if dupes == 1 {
                        t(lang, "goals.legacy_one")
                    } else {
                        t(lang, "goals.legacy_many")
                    };
                    tf(
                        lang,
                        "goals.mages_legacy_dupes",
                        &[
                            ("dupes", &dup_s),
                            ("word", word),
                            ("min", &min_s),
                            ("max", &max_s),
                        ],
                    )
                } else {
                    t(lang, "goals.mages_legacy_no_dupes").to_string()
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(note)
                            .font(FontId::proportional(10.0))
                            .color(if dupes > 0 { POE2_ACCENT } else { TEXT_MUTED }),
                    )
                    .wrap(),
                );
            });

        if changed {
            let next_var = crate::goals::format_poe2_mageblood_variant(&slots);
            self.pending_select_goal = Some((goal.name.clone(), next_var.clone()));
            self.handle.send(TrackerCommand::SetPoe2GoalVariant {
                id: goal.id,
                variant: next_var,
            });
        }
    }

    pub(super) fn clean_goal_variant_for_tooltip(goal: &TrackedGoal) -> String {
        let raw = goal.variant.trim();
        if raw.is_empty() {
            return String::new();
        }
        if matches!(
            goal.raw_category.as_str(),
            "ClusterJewel" | "ForbiddenJewel" | "ImbuedGem" | "ValdoMap" | "Viscera"
        ) {
            return String::new();
        }
        if goal.raw_category == "SkillGem"
            && goal.properties.iter().any(|p| p.starts_with("Level:"))
        {
            return String::new();
        }
        let has_links_prop = goal.properties.iter().any(|p| p.ends_with("-Link"));
        let parts: Vec<&str> = raw
            .split(',')
            .map(str::trim)
            .filter(|part| {
                if part.is_empty() {
                    return false;
                }
                if part.eq_ignore_ascii_case(&goal.base_type)
                    || part.eq_ignore_ascii_case(&goal.name)
                {
                    return false;
                }
                if matches!(
                    part.to_ascii_lowercase().as_str(),
                    "t0" | "gen-24" | "atlas" | "temple" | "relic" | "tincture"
                ) {
                    return false;
                }
                if has_links_prop
                    && matches!(part.to_ascii_lowercase().as_str(), "5l" | "6l")
                {
                    return false;
                }
                true
            })
            .collect();
        parts.join(", ")
    }
}

fn format_eta_hours_localized(lang: AppLanguage, hours: f64) -> String {
    if hours <= 0.01 {
        return t(lang, "goals.can_buy_now").to_string();
    }
    let total_mins = (hours * 60.0).round() as u64;
    if total_mins < 60 {
        let m = total_mins.max(1).to_string();
        return tf(lang, "goals.eta_m", &[("m", &m)]);
    }
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h < 48 {
        let hs = h.to_string();
        if m == 0 {
            tf(lang, "goals.eta_h", &[("h", &hs)])
        } else {
            let ms = m.to_string();
            tf(lang, "goals.eta_hm", &[("h", &hs), ("m", &ms)])
        }
    } else {
        let ds = (h / 24).to_string();
        let hs = (h % 24).to_string();
        tf(lang, "goals.eta_dh", &[("d", &ds), ("h", &hs)])
    }
}

fn format_eta_basis_localized(lang: AppLanguage, basis: EtaBasis) -> String {
    match basis {
        EtaBasis::Affordable => t(lang, "goals.basis_affordable").to_string(),
        EtaBasis::SessionRate => t(lang, "goals.basis_session").to_string(),
        EtaBasis::SnapshotRate { count } => {
            let cnt = count.to_string();
            tf(lang, "goals.basis_snapshots", &[("count", &cnt)])
        }
        EtaBasis::NoRecentGain => t(lang, "goals.basis_no_recent_gain").to_string(),
        EtaBasis::NeedSnapshots => t(lang, "goals.basis_need_snapshots").to_string(),
    }
}
