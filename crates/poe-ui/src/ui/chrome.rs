//! Top bar, folder tabs, frameless window chrome, character picker, footer, and info modals.

use super::*;

impl PoeWealthApp {
    pub(super) fn render_top_panels(&mut self, ctx: &egui::Context, state: &TrackerState) {
        apply_mode_visuals(ctx, self.game_mode);
        self.ensure_visible_active_tab();

        // 1. Custom Frameless App Header (pixel-aligned 2-row grid: 10px top + 48px content + 10px bottom)
        egui::TopBottomPanel::top("top_command_bar")
            .exact_height(68.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG_RAIL).inner_margin(Margin {
                left: 16,
                right: 12,
                top: 10,
                bottom: 3,
            }))
            .show(ctx, |ui| {
                self.render_top_bar(ui, state);
            });

        // 2. Lineage 2 Community-Board Style Upper Folder Tabs (no separator line across active tab!)
        egui::TopBottomPanel::top("top_folder_tabs")
            .exact_height(38.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(BG_RAIL).inner_margin(Margin {
                left: 20,
                right: 20,
                top: 4,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                self.render_folder_tabs(ui, state);
            });

        if self.char_picker_open && !self.active_visibility().header_character_picker.is_hidden {
            self.render_char_picker_popup(ctx, state);
        } else {
            self.char_picker_open = false;
        }
        if self.rates_picker_open && self.active_tab == NavTab::Overview {
            self.render_currency_rates_popup(ctx, state);
        } else if self.active_tab != NavTab::Overview {
            self.rates_picker_open = false;
        }
    }

    /// Shared compact character selector list used by both the header Character picker and Settings Character picker.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_character_picker_list(
        ui: &mut egui::Ui,
        characters: &[crate::poe_api::CharacterSummary],
        target_league: &str,
        current_char_name: &str,
        scroll_id: &str,
        max_visible: usize,
        row_h: f32,
        row_rounding: u8,
        empty_width: f32,
        empty_league_label: &str,
        empty_action_label: &str,
        allow_fetch: bool,
        accent: Color32,
    ) -> (Option<String>, bool) {
        Self::apply_compact_popup_scroll_style(ui);
        let mut league_chars: Vec<&crate::poe_api::CharacterSummary> = characters
            .iter()
            .filter(|c| c.league.eq_ignore_ascii_case(target_league))
            .collect();
        league_chars.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.name.cmp(&b.name)));

        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;

        if league_chars.is_empty() {
            let can_click = characters.is_empty() && allow_fetch;
            let (row_r, resp) = ui.allocate_exact_size(
                Vec2::new(empty_width, row_h),
                if can_click {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                },
            );
            if resp.hovered() && (can_click || row_rounding >= 4) {
                ui.painter().rect_filled(
                    row_r,
                    CornerRadius::same(row_rounding),
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 22),
                );
            }
            let label = if characters.is_empty() {
                empty_action_label
            } else {
                empty_league_label
            };
            ui.painter().text(
                egui::pos2(row_r.left() + 8.0, row_r.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                FontId::proportional(11.5),
                if can_click { accent } else { TEXT_MUTED },
            );
            if resp.clicked() && can_click {
                request_fetch = true;
            }
            return (None, request_fetch);
        }

        let needs_scroll = league_chars.len() > max_visible;
        let visible_rows = league_chars.len().clamp(1, max_visible);
        let list_h = visible_rows as f32 * row_h;
        let vis_mode = if needs_scroll {
            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        };
        egui::ScrollArea::vertical()
            .id_salt(scroll_id)
            .min_scrolled_height(list_h)
            .max_height(list_h)
            .auto_shrink([false, false])
            .scroll_bar_visibility(vis_mode)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_w = ui.available_width().max(100.0);
                for ch in &league_chars {
                    let is_cur = ch.name == current_char_name;
                    let (row_r, resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, row_h), egui::Sense::click());
                    if is_cur {
                        ui.painter().rect_filled(
                            row_r,
                            CornerRadius::same(row_rounding),
                            Color32::from_rgba_unmultiplied(
                                accent.r(),
                                accent.g(),
                                accent.b(),
                                28,
                            ),
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            row_r,
                            CornerRadius::same(row_rounding),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                        );
                    }

                    let meta = if ch.class.is_empty() {
                        format!("Lv {}", ch.level)
                    } else {
                        format!("Lv {} {}", ch.level, ch.class)
                    };
                    let meta_col = if is_cur { TEXT_SECONDARY } else { TEXT_MUTED };
                    let meta_galley =
                        ui.painter()
                            .layout_no_wrap(meta, FontId::proportional(10.5), meta_col);
                    let meta_x = row_r.right() - 8.0 - meta_galley.size().x;
                    let name_max_w = (meta_x - row_r.left() - 16.0).max(50.0);

                    let name_col = if is_cur { accent } else { TEXT_PRIMARY };
                    let mut name_job = egui::text::LayoutJob::single_section(
                        ch.name.clone(),
                        egui::TextFormat {
                            font_id: if is_cur {
                                Self::font_semibold(12.0)
                            } else {
                                FontId::proportional(12.0)
                            },
                            color: name_col,
                            ..Default::default()
                        },
                    );
                    name_job.wrap = egui::text::TextWrapping {
                        max_width: name_max_w,
                        max_rows: 1,
                        break_anywhere: true,
                        overflow_character: Some('…'),
                    };
                    let name_galley = ui.painter().layout_job(name_job);

                    let p = ui.painter_at(row_r);
                    p.galley(
                        egui::pos2(
                            row_r.left() + 8.0,
                            row_r.center().y - name_galley.size().y * 0.5,
                        ),
                        name_galley,
                        name_col,
                    );
                    p.galley(
                        egui::pos2(meta_x, row_r.center().y - meta_galley.size().y * 0.5),
                        meta_galley,
                        meta_col,
                    );

                    if resp.clicked() {
                        picked_char = Some(ch.name.clone());
                    }
                }
            });

        (picked_char, request_fetch)
    }

    /// Neat borderless floating character picker anchored cleanly beneath the underscored
    /// character name under POE WEALTH — no borders, no arrows/pointers, and a thin
    /// semi-transparent scrollbar shown strictly when more than 5 characters exist.
    pub(super) fn render_char_picker_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.char_picker_open = false;
            return;
        }

        let lang = state.config.language;
        let is_poe2 = self.game_mode == GameMode::Poe2;
        let popup_w = 232.0_f32;
        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;

        let area_resp = egui::Area::new(egui::Id::new("char_picker_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.char_picker_anchor)
            .fade_in(false)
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
                        let (picked, fetch) = if is_poe2 {
                            Self::render_character_picker_list(
                                ui,
                                &state.poe2_characters,
                                &state.config.poe2_league,
                                &state.config.poe2_character_name,
                                "poe2_char_picker_list_scroll",
                                5,
                                28.0,
                                4,
                                popup_w,
                                t(lang, "header.no_poe2_chars_in_league"),
                                if state.oauth_connected {
                                    t(lang, "header.load_poe2_chars_ggg")
                                } else {
                                    t(lang, "header.connect_oauth_settings")
                                },
                                state.oauth_connected,
                                POE2_ACCENT,
                            )
                        } else {
                            Self::render_character_picker_list(
                                ui,
                                &state.characters,
                                &state.config.league,
                                &state.config.character_name,
                                "char_picker_list_scroll",
                                5,
                                28.0,
                                4,
                                popup_w,
                                t(lang, "header.no_chars_in_league"),
                                t(lang, "header.load_chars_ggg"),
                                true,
                                ACCENT_GOLD,
                            )
                        };
                        picked_char = picked;
                        request_fetch = fetch;
                    });
            });

        if let Some(chosen) = picked_char {
            self.char_picker_open = false;
            if is_poe2 {
                if chosen != state.config.poe2_character_name {
                    self.draft_cfg.poe2_character_name = chosen.clone();
                    self.handle
                        .send(TrackerCommand::SelectPoe2Character(chosen));
                }
            } else if chosen != state.config.character_name {
                self.draft_cfg.character_name = chosen.clone();
                self.handle.send(TrackerCommand::SelectCharacter(chosen));
            }
        } else if request_fetch {
            self.char_picker_open = false;
            if is_poe2 {
                self.handle.send(TrackerCommand::FetchPoe2Characters);
            } else {
                self.handle.send(TrackerCommand::FetchCharacters);
            }
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos)
                            && !self.char_trigger_rect.contains(pos)
                    })
            });
            if clicked_outside {
                self.char_picker_open = false;
            }
        }
    }


    pub(super) fn render_folder_tabs(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let lang = state.config.language;
        let full_rect = ui.max_rect();
        let shelf_y = full_rect.bottom();

        if self.tab_order.len() != crate::config::CANONICAL_TAB_KEYS.len() {
            self.tab_order = NavTab::order_from_keys(&self.window_geom.tab_order);
        }
        self.ensure_visible_active_tab();

        let visible_tabs: Vec<NavTab> = self
            .tab_order
            .iter()
            .copied()
            .filter(|&t| !self.is_tab_hidden(t))
            .collect();
        let tab_h = 34.0;
        let gap = 4.0;

        let mut clicked_tab: Option<NavTab> = None;
        let mut slots: Vec<(NavTab, egui::Rect, egui::Response)> =
            Vec::with_capacity(visible_tabs.len());

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            for &tab in &visible_tabs {
                let active = self.active_tab == tab;
                let font = if active {
                    Self::font_semibold(12.5)
                } else {
                    FontId::proportional(12.5)
                };
                let galley =
                    ui.painter()
                        .layout_no_wrap(tab.label(lang).to_string(), font, TEXT_PRIMARY);
                let tab_w = (galley.size().x + 30.0).max(96.0);
                let (slot, resp) =
                    ui.allocate_exact_size(Vec2::new(tab_w, tab_h), egui::Sense::click_and_drag());
                slots.push((tab, slot, resp));
            }
        });

        let (ptr_pos, primary_down, dt) = ui.ctx().input(|i| {
            (
                i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()),
                i.pointer.primary_down(),
                i.stable_dt.clamp(0.001, 0.05),
            )
        });

        // Handle clicks and drag-to-reorder initiation on individual folder tabs (never drags window!)
        let press_origin_x = ui.ctx().input(|i| i.pointer.press_origin().map(|p| p.x));
        for (tab, slot, resp) in &slots {
            if self.tab_drag_tab.is_none()
                && (resp.is_pointer_button_down_on()
                    || resp.drag_started_by(egui::PointerButton::Primary))
            {
                let start_x = press_origin_x
                    .or_else(|| ptr_pos.map(|p| p.x))
                    .unwrap_or(slot.center().x);
                self.tab_drag_tab = Some(*tab);
                self.tab_drag_start_x = start_x;
                self.tab_drag_grab_x = (start_x - slot.min.x).clamp(0.0, slot.width());
                self.tab_drag_active = false;
            }
            if resp.clicked() && !self.tab_drag_active {
                clicked_tab = Some(*tab);
            }
        }

        let strip_left = slots
            .first()
            .map(|(_, r, _)| r.min.x)
            .unwrap_or(full_rect.left());
        let strip_right = slots
            .last()
            .map(|(_, r, _)| r.max.x)
            .unwrap_or(full_rect.right());
        let slot_top = slots
            .first()
            .map(|(_, r, _)| r.min.y)
            .unwrap_or(full_rect.top());

        // Live drag-and-drop tab reordering with smooth neighbor glide and config.ini persistence
        let mut active_drag_left: Option<(NavTab, f32, f32)> = None;
        if let Some(dragged) = self.tab_drag_tab {
            if !primary_down {
                if self.tab_drag_active {
                    self.window_geom.tab_order =
                        self.tab_order.iter().map(|t| t.key().to_string()).collect();
                    let _ = save_window_ini(&self.window_geom);
                }
                self.tab_drag_tab = None;
                self.tab_drag_active = false;
            } else if let Some(pos) = ptr_pos {
                if !self.tab_drag_active && (pos.x - self.tab_drag_start_x).abs() >= 5.0 {
                    self.tab_drag_active = true;
                    if self.active_tab != dragged {
                        self.switch_tab(dragged);
                    }
                }
                if self.tab_drag_active {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let Some(cur_vis_idx) = visible_tabs.iter().position(|&t| t == dragged) {
                        let dragged_w = slots
                            .iter()
                            .find(|(t, _, _)| *t == dragged)
                            .map(|(_, r, _)| r.width())
                            .unwrap_or(96.0);
                        let raw_drag_left = pos.x - self.tab_drag_grab_x;
                        let drag_left = raw_drag_left
                            .clamp(strip_left, (strip_right - dragged_w).max(strip_left));
                        let raw_drag_right = raw_drag_left + dragged_w;

                        let mut x_acc = strip_left;
                        let mut target_rects: Vec<(NavTab, f32, f32)> =
                            Vec::with_capacity(visible_tabs.len());
                        for &t in &visible_tabs {
                            let w = slots
                                .iter()
                                .find(|(st, _, _)| *st == t)
                                .map(|(_, r, _)| r.width())
                                .unwrap_or(96.0);
                            target_rects.push((t, x_acc, w));
                            x_acc += w + gap;
                        }

                        let mut swap_partner: Option<NavTab> = None;
                        if cur_vis_idx > 0 {
                            let (nt, nl, nw) = target_rects[cur_vis_idx - 1];
                            if raw_drag_left < nl + nw * 0.5 {
                                swap_partner = Some(nt);
                            }
                        }
                        if swap_partner.is_none() && cur_vis_idx + 1 < visible_tabs.len() {
                            let (nt, nl, nw) = target_rects[cur_vis_idx + 1];
                            if raw_drag_right > nl + nw * 0.5 {
                                swap_partner = Some(nt);
                            }
                        }
                        if let Some(partner) = swap_partner {
                            if let (Some(ia), Some(ib)) = (
                                self.tab_order.iter().position(|&t| t == dragged),
                                self.tab_order.iter().position(|&t| t == partner),
                            ) {
                                self.tab_order.swap(ia, ib);
                                self.window_geom.tab_order =
                                    self.tab_order.iter().map(|t| t.key().to_string()).collect();
                                self.window_geom_dirty = true;
                                self.last_window_change = Instant::now();
                            }
                        }
                        active_drag_left = Some((dragged, drag_left, dragged_w));
                    }
                }
            }
        }

        // Compute target visual x for each visible tab in `self.tab_order` and smoothly ease non-dragged tabs
        let visible_after_drag: Vec<NavTab> = self
            .tab_order
            .iter()
            .copied()
            .filter(|&t| !self.is_tab_hidden(t))
            .collect();
        let mut target_layout: Vec<(NavTab, f32, f32, bool)> =
            Vec::with_capacity(visible_after_drag.len());
        let mut x_acc = strip_left;
        let mut any_gliding = false;
        let glide_alpha = 1.0 - (-dt / 0.045_f32).exp();
        for &tab in &visible_after_drag {
            let (w, hovered) = slots
                .iter()
                .find(|(t, _, _)| *t == tab)
                .map(|(_, r, resp)| (r.width(), resp.hovered()))
                .unwrap_or((96.0, false));
            let visual_x = if let Some((dt_tab, dl, _)) = active_drag_left {
                if dt_tab == tab {
                    self.tab_x_smooth.insert(tab, dl);
                    dl
                } else {
                    let cur = self.tab_x_smooth.entry(tab).or_insert(x_acc);
                    if (*cur - x_acc).abs() > 0.35 {
                        *cur += (x_acc - *cur) * glide_alpha;
                        any_gliding = true;
                    } else {
                        *cur = x_acc;
                    }
                    *cur
                }
            } else {
                let cur = self.tab_x_smooth.entry(tab).or_insert(x_acc);
                if (*cur - x_acc).abs() > 0.35 {
                    *cur += (x_acc - *cur) * glide_alpha;
                    any_gliding = true;
                } else {
                    *cur = x_acc;
                }
                *cur
            };
            target_layout.push((tab, visual_x, w, hovered));
            x_acc += w + gap;
        }
        if any_gliding || active_drag_left.is_some() {
            ui.ctx().request_repaint();
        }

        let mode_accent = self.active_mode_accent();
        let paint_tab = |ui: &egui::Ui,
                         tab: NavTab,
                         x: f32,
                         w: f32,
                         hovered: bool,
                         is_dragged: bool|
         -> (f32, f32, f32) {
            paint_folder_tab_cap_accent(
                ui,
                tab.label(lang),
                x,
                w,
                slot_top,
                shelf_y,
                self.active_tab == tab,
                hovered,
                is_dragged,
                mode_accent,
            )
        };

        let mut active_bounds: Option<(f32, f32, f32)> = None;
        // 1. Paint all non-dragged tabs first
        for &(tab, vx, w, hovered) in &target_layout {
            if active_drag_left.is_some_and(|(dt_tab, _, _)| dt_tab == tab) {
                continue;
            }
            let bounds = paint_tab(ui, tab, vx, w, hovered, false);
            if self.active_tab == tab {
                active_bounds = Some(bounds);
            }
        }

        // 2. Paint the dragged tab on top so it glides cleanly over neighbors
        if let Some((dragged, dl, dw)) = active_drag_left {
            let bounds = paint_tab(ui, dragged, dl, dw, true, true);
            if self.active_tab == dragged {
                active_bounds = Some(bounds);
            }
        }

        // 3. Draw shelf hairline STRICTLY to the left and right of the active cutout — ZERO line under active tab!
        if active_drag_left.is_some() {
            self.tab_lip_from = None;
        }
        if let Some((al, ar, at)) = active_bounds {
            let animating = paint_folder_shelf_hairline_and_lip_accent(
                ui.painter(),
                full_rect.left() - 24.0,
                full_rect.right() + 24.0,
                shelf_y,
                (al, ar, at),
                self.tab_lip_from,
                self.tab_anim_start,
                active_drag_left.is_some(),
                mode_accent,
            );
            if animating {
                ui.ctx().request_repaint();
            }
            self.tab_last_bounds = Some((al, ar));
        }

        // 4. Right-aligned 1-click `[ PoE 1 | PoE 2 ]` game mode segmented toggle on the folder-tab strip
        //    plus optional update status pill (`Update vX.Y.Z` / `Restart vX.Y.Z`) immediately to its left.
        let switch_w = 122.0_f32;
        let switch_h = 24.0_f32;
        if full_rect.right() - strip_right >= switch_w + 16.0 {
            let switch_y = ((slot_top + 4.0 + shelf_y - 3.0) * 0.5 - switch_h * 0.5).round();
            let switch_rect = egui::Rect::from_min_size(
                egui::pos2((full_rect.right() - switch_w).round(), switch_y),
                Vec2::new(switch_w, switch_h),
            );

            // Optional sleek update notification pill to the left of the PoE 1 / PoE 2 switcher
            let pill_spec: Option<(String, Color32, Color32, Color32, &'static str)> =
                match &state.update_status {
                    crate::updater::UpdateInstallStatus::Available(info) => Some((
                        tf(lang, "header.update_pill_avail", &[("ver", &info.version)]),
                        mode_accent,
                        Color32::from_rgba_unmultiplied(
                            mode_accent.r(),
                            mode_accent.g(),
                            mode_accent.b(),
                            26,
                        ),
                        mode_accent,
                        t(lang, "header.update_pill_tip_avail"),
                    )),
                    crate::updater::UpdateInstallStatus::Installing { version, .. } => Some((
                        tf(lang, "header.update_pill_installing", &[("ver", version)]),
                        mode_accent,
                        Color32::from_rgba_unmultiplied(
                            mode_accent.r(),
                            mode_accent.g(),
                            mode_accent.b(),
                            22,
                        ),
                        BORDER_STRONG,
                        t(lang, "header.update_pill_tip_installing"),
                    )),
                    crate::updater::UpdateInstallStatus::ReadyToRestart { version, .. } => Some((
                        tf(lang, "header.update_pill_restart", &[("ver", version)]),
                        ACCENT_GREEN,
                        Color32::from_rgba_unmultiplied(
                            ACCENT_GREEN.r(),
                            ACCENT_GREEN.g(),
                            ACCENT_GREEN.b(),
                            28,
                        ),
                        ACCENT_GREEN,
                        t(lang, "header.update_pill_tip_restart"),
                    )),
                    _ => None,
                };
            if let Some((pill_txt, fg_col, bg_col, stroke_col, tip)) = pill_spec {
                let pill_font = Self::font_semibold(10.5);
                let pill_galley = ui
                    .painter()
                    .layout_no_wrap(pill_txt, pill_font, fg_col);
                let pill_w = (pill_galley.size().x + 18.0).ceil();
                let avail_gap = switch_rect.left() - 8.0 - strip_right;
                if avail_gap >= pill_w + 8.0 {
                    let pill_rect = egui::Rect::from_min_size(
                        egui::pos2((switch_rect.left() - 8.0 - pill_w).round(), switch_y),
                        Vec2::new(pill_w, switch_h),
                    );
                    let resp = ui.interact(
                        pill_rect,
                        egui::Id::new("header_update_status_pill"),
                        egui::Sense::click(),
                    );
                    let fill = if resp.hovered() {
                        Color32::from_rgba_unmultiplied(
                            fg_col.r(),
                            fg_col.g(),
                            fg_col.b(),
                            42,
                        )
                    } else {
                        bg_col
                    };
                    ui.painter().rect(
                        pill_rect,
                        CornerRadius::same(4),
                        fill,
                        Stroke::new(1.0_f32, stroke_col),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().galley(
                        egui::pos2(
                            (pill_rect.center().x - pill_galley.size().x * 0.5).round(),
                            (pill_rect.center().y - pill_galley.size().y * 0.5).round(),
                        ),
                        pill_galley,
                        fg_col,
                    );
                    if resp.on_hover_text(tip).clicked() {
                        self.update_modal_open = true;
                        self.update_action_notice = None;
                        self.changelog_open = false;
                        self.credits_open = false;
                        self.privacy_open = false;
                    }
                }
            }
            let inner_pad = 2.0_f32;
            let seg_w = (switch_rect.width() - inner_pad * 2.0) * 0.5;
            let seg_h = switch_rect.height() - inner_pad * 2.0;
            let poe1_rect = egui::Rect::from_min_size(
                egui::pos2(switch_rect.left() + inner_pad, switch_rect.top() + inner_pad),
                Vec2::new(seg_w, seg_h),
            );
            let poe2_rect = egui::Rect::from_min_size(
                egui::pos2(poe1_rect.right(), switch_rect.top() + inner_pad),
                Vec2::new(seg_w, seg_h),
            );

            let r1 = ui.interact(
                poe1_rect,
                egui::Id::new("game_mode_switch_poe1"),
                egui::Sense::click(),
            );
            let r2 = ui.interact(
                poe2_rect,
                egui::Id::new("game_mode_switch_poe2"),
                egui::Sense::click(),
            );

            let slide_t = ui.ctx().animate_bool_with_time(
                egui::Id::new("game_mode_switch_slide"),
                self.game_mode == GameMode::Poe2,
                0.14,
            );
            let p = ui.painter();
            p.rect_filled(switch_rect, CornerRadius::same(4), BG_INPUT);
            p.rect_stroke(
                switch_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, BORDER_STRONG),
                egui::StrokeKind::Inside,
            );

            let thumb_x = egui::lerp(poe1_rect.left()..=poe2_rect.left(), slide_t);
            let thumb_rect = egui::Rect::from_min_size(
                egui::pos2(thumb_x, poe1_rect.top()),
                Vec2::new(seg_w, seg_h),
            );
            let thumb_fill = lerp_color(
                Color32::from_rgb(35, 29, 19),
                POE2_ACCENT_FILL,
                slide_t,
            );
            let thumb_stroke = lerp_color(ACCENT_GOLD_DIM, POE2_ACCENT_DIM, slide_t);
            p.rect_filled(thumb_rect, CornerRadius::same(3), thumb_fill);
            p.rect_stroke(
                thumb_rect,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, thumb_stroke),
                egui::StrokeKind::Inside,
            );

            let p1_col = if self.game_mode == GameMode::Poe1 {
                ACCENT_GOLD
            } else if r1.hovered() {
                TEXT_PRIMARY
            } else {
                TEXT_MUTED
            };
            let p2_col = if self.game_mode == GameMode::Poe2 {
                POE2_ACCENT
            } else if r2.hovered() {
                TEXT_PRIMARY
            } else {
                TEXT_MUTED
            };
            p.text(
                poe1_rect.center(),
                egui::Align2::CENTER_CENTER,
                GameMode::Poe1.short_label(),
                Self::font_semibold(10.5),
                p1_col,
            );
            p.text(
                poe2_rect.center(),
                egui::Align2::CENTER_CENTER,
                GameMode::Poe2.short_label(),
                Self::font_semibold(10.5),
                p2_col,
            );

            if r1
                .on_hover_text(t(lang, "header.tip_switch_poe1"))
                .clicked()
            {
                self.set_game_mode(GameMode::Poe1);
                ui.ctx().request_repaint();
            }
            if r2
                .on_hover_text(t(lang, "header.tip_switch_poe2"))
                .clicked()
            {
                self.set_game_mode(GameMode::Poe2);
                ui.ctx().request_repaint();
            }
        }

        if let Some(next) = clicked_tab {
            self.switch_tab(next);
        }
    }

    /// Paints a crisp 1px outer border when unmaximized and handles 8-direction Wayland/X11
    /// perimeter resize drag gestures so the frameless window resizes natively from every edge.
    pub(super) fn handle_frameless_window_chrome(&self, ctx: &egui::Context) {
        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if is_maximized {
            return;
        }
        let screen = ctx.screen_rect();
        if screen.width() < 100.0 || screen.height() < 100.0 {
            return;
        }

        // Crisp 1px obsidian perimeter hairline defining the frameless window edge
        let border_layer = egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("frameless_window_outer_border"),
        );
        ctx.layer_painter(border_layer).rect_stroke(
            screen,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, Color32::from_rgb(46, 54, 70)),
            egui::StrokeKind::Inside,
        );

        let (hover_pos, primary_pressed, any_down) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.primary_pressed(),
                i.pointer.any_down(),
            )
        });
        let Some(pos) = hover_pos else {
            return;
        };
        // Never hijack clicks over the top-right window control buttons
        if self.window_controls_rect.contains(pos) {
            return;
        }

        let edge = 6.0_f32;
        let on_left = pos.x <= screen.left() + edge;
        let on_right = pos.x >= screen.right() - edge;
        let on_top = pos.y <= screen.top() + edge;
        let on_bottom = pos.y >= screen.bottom() - edge;

        let resize = match (on_left, on_right, on_top, on_bottom) {
            (true, false, true, false) => Some((
                egui::ResizeDirection::NorthWest,
                egui::CursorIcon::ResizeNorthWest,
            )),
            (false, true, true, false) => Some((
                egui::ResizeDirection::NorthEast,
                egui::CursorIcon::ResizeNorthEast,
            )),
            (true, false, false, true) => Some((
                egui::ResizeDirection::SouthWest,
                egui::CursorIcon::ResizeSouthWest,
            )),
            (false, true, false, true) => Some((
                egui::ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeSouthEast,
            )),
            (true, false, false, false) => {
                Some((egui::ResizeDirection::West, egui::CursorIcon::ResizeWest))
            }
            (false, true, false, false) => {
                Some((egui::ResizeDirection::East, egui::CursorIcon::ResizeEast))
            }
            (false, false, true, false) => {
                Some((egui::ResizeDirection::North, egui::CursorIcon::ResizeNorth))
            }
            (false, false, false, true) => {
                Some((egui::ResizeDirection::South, egui::CursorIcon::ResizeSouth))
            }
            _ => None,
        };

        if let Some((dir, cursor)) = resize {
            if !any_down || primary_pressed {
                ctx.set_cursor_icon(cursor);
            }
            if primary_pressed {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    }

    pub(super) fn render_top_bar(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        // Shared pixel-locked vertical rhythm for BOTH Left & Right sides (`10px` top + `48px` core + `10px` bottom = `68px`):
        //   Row 1 (`26px`, y=10..36): App Icon top | POE WEALTH + League link | [Update Prices] [Sync Char] [Sync Stash] | — □ ✕
        //   Gap   (` 5px`, y=36..41)
        //   Row 2 (`17px`, y=41..58): App Icon bot | CharacterName + Lv. XX, Ascendancy | Status information... [Quota X/Y]
        //   Active progress bar (hidden when idle!): `4px` at y=61..65 directly below the right block
        const TOP_ROW_H: f32 = 26.0;
        const ROW_GAP: f32 = 5.0;
        const BOT_ROW_H: f32 = 17.0;
        const CONTENT_H: f32 = TOP_ROW_H + ROW_GAP + BOT_ROW_H; // 48.0px
        const BTN_GAP: f32 = 8.0;
        let lang = state.config.language;

        // Window dragging & double-click maximize strictly restricted to the top command bar
        // (inset by 6px when unmaximized so perimeter North/West/East resize handles never contend)
        let is_max_now = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let raw_bar_rect = ui
            .max_rect()
            .expand2(Vec2::new(16.0, 10.0))
            .intersect(ui.clip_rect());
        let bar_rect = if is_max_now {
            raw_bar_rect
        } else {
            let screen = ui.ctx().screen_rect();
            egui::Rect::from_min_max(
                egui::pos2(
                    raw_bar_rect.min.x.max(screen.left() + 6.0),
                    raw_bar_rect.min.y.max(screen.top() + 6.0),
                ),
                egui::pos2(
                    raw_bar_rect.max.x.min(screen.right() - 6.0),
                    raw_bar_rect.max.y,
                ),
            )
        };
        let title_drag = ui.interact(
            bar_rect,
            egui::Id::new("custom_window_titlebar_drag"),
            egui::Sense::click_and_drag(),
        );
        if title_drag.double_clicked() {
            let is_max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
        } else if title_drag.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        let full_w = ui.available_width().max(320.0);
        let row1_top = ui.cursor().top();
        let row1_cy = row1_top + TOP_ROW_H * 0.5;
        let row2_top = row1_top + TOP_ROW_H + ROW_GAP;
        let row2_cy = row2_top + BOT_ROW_H * 0.5;

        // Cap-height optical centering offset per font: aligns mixed fonts (`Fontin Bold`, `Inter`,
        // `JetBrains Mono`) and mixed-case strings with/without descenders onto the EXACT same visual line!
        let cap_center_offset = |painter: &egui::Painter, font: FontId| -> f32 {
            let ref_g = painter.layout_no_wrap("H".to_string(), font, Color32::WHITE);
            if ref_g.mesh_bounds.is_positive() {
                (ref_g.mesh_bounds.top() + ref_g.mesh_bounds.bottom()) * 0.5
            } else {
                ref_g.size().y * 0.5
            }
        };
        let title_font = Self::font_poe_bold(17.5);
        let link_font = FontId::proportional(12.0);
        let btn_font = Self::font_semibold(12.0);
        let status_font = FontId::proportional(11.5);
        let mono_status_font = Self::font_mono(10.5);

        let title_cap_off = cap_center_offset(ui.painter(), title_font.clone());
        let link_cap_off = cap_center_offset(ui.painter(), link_font.clone());
        let btn_cap_off = cap_center_offset(ui.painter(), btn_font.clone());
        let status_cap_off = cap_center_offset(ui.painter(), status_font.clone());
        let mono_cap_off = cap_center_offset(ui.painter(), mono_status_font.clone());

        let measure_btn_w = |lbl: &str, min_w: f32| -> f32 {
            (ui.painter()
                .layout_no_wrap(lbl.to_string(), btn_font.clone(), TEXT_PRIMARY)
                .size()
                .x
                + 18.0)
                .ceil()
                .max(min_w)
        };
        let stash_btn_w = measure_btn_w(t(lang, "header.btn_sync_stash"), 96.0)
            .max(measure_btn_w(t(lang, "header.btn_stop_sync"), 96.0));
        let char_btn_w = measure_btn_w(t(lang, "header.btn_sync_char"), 92.0)
            .max(measure_btn_w(t(lang, "header.btn_syncing"), 92.0));
        let price_btn_w = measure_btn_w(t(lang, "header.btn_update_prices"), 108.0)
            .max(measure_btn_w(t(lang, "header.btn_updating"), 108.0));
        // Exact sum in English: 108 + 8 + 92 + 8 + 96 + 8 + 1 + 8 + (32+2+32+2+32) = 429.0px
        let right_block_w =
            price_btn_w + BTN_GAP + char_btn_w + BTN_GAP + stash_btn_w + BTN_GAP + 1.0 + BTN_GAP + 100.0;

        ui.allocate_ui_with_layout(
            Vec2::new(full_w, CONTENT_H),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                let is_poe2 = self.game_mode == GameMode::Poe2;
                let mode_accent = self.active_mode_accent();

                // --- FAR LEFT: App Icon sized so its visible dark obsidian tile spans EXACTLY `CONTENT_H` (48x48, y=10..58) ---
                let (logo_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(CONTENT_H), egui::Sense::hover());
                // `paint_poe_wealth_logo_tinted` draws its rounded tile inside `[6..122]` of `128`,
                // so expanding by `CONTENT_H * (6 / 116)` aligns the visible tile edges 1:1 with Row 1 top & Row 2 bottom!
                paint_poe_wealth_logo_tinted(
                    ui.painter(),
                    logo_rect.expand(CONTENT_H * (6.0 / 116.0)),
                    mode_accent,
                );
                ui.add_space(12.0);

                // --- LEFT 2x2 TYPOGRAPHY BLOCK (pixel-aligned to Row 1 & Row 2) ---
                let active_league = if is_poe2 {
                    if self.settings_dirty && !self.draft_cfg.poe2_league.trim().is_empty() {
                        self.draft_cfg.poe2_league.trim().to_string()
                    } else if !state.config.poe2_league.trim().is_empty() {
                        state.config.poe2_league.trim().to_string()
                    } else {
                        "Standard".to_string()
                    }
                } else if self.settings_dirty && !self.draft_cfg.league.trim().is_empty() {
                    self.draft_cfg.league.trim().to_string()
                } else if !state.config.league.trim().is_empty() {
                    state.config.league.trim().to_string()
                } else {
                    t(lang, "header.select_league").to_string()
                };
                let vis = self.active_visibility();
                let show_char_picker = !vis.header_character_picker.is_hidden;
                let char_label = if !show_char_picker {
                    "Path of Exile 2"
                } else if is_poe2 {
                    if !state.config.poe2_character_name.trim().is_empty() {
                        state.config.poe2_character_name.as_str()
                    } else if !state.poe2_characters.is_empty() || state.oauth_connected {
                        t(lang, "header.select_character")
                    } else {
                        t(lang, "header.no_poe2_char")
                    }
                } else if !state.config.character_name.is_empty() {
                    state.config.character_name.as_str()
                } else {
                    t(lang, "header.select_character")
                };

                let mut poe2_has_char_meta = false;
                let meta_txt = if !show_char_picker {
                    String::new()
                } else if is_poe2 {
                    if !state.config.poe2_character_name.trim().is_empty() {
                        let char_meta = state.poe2_characters.iter().find(|c| {
                            c.name
                                .eq_ignore_ascii_case(&state.config.poe2_character_name)
                        });
                        if let Some(ch) = char_meta {
                            poe2_has_char_meta = true;
                            let lv_s = ch.level.to_string();
                            match (ch.level > 0, !ch.class.is_empty()) {
                                (true, true) => tf(
                                    lang,
                                    "header.lv_dot_class",
                                    &[("lv", &lv_s), ("class", &ch.class)],
                                ),
                                (true, false) => tf(lang, "header.lv_dot", &[("lv", &lv_s)]),
                                (false, true) => ch.class.clone(),
                                (false, false) => "PoE 2".to_string(),
                            }
                        } else {
                            "PoE 2".to_string()
                        }
                    } else if !state.oauth_account_name.trim().is_empty() {
                        format!("PoE 2 · {}", state.oauth_account_name.trim())
                    } else if state.is_account_bound() {
                        format!("PoE 2 · {}", state.config.account_name.trim())
                    } else {
                        "PoE 2 · Account Setup".to_string()
                    }
                } else if !state.config.character_name.is_empty() {
                    let gear_match = state.character_gear.as_ref().filter(|g| {
                        g.character_name
                            .eq_ignore_ascii_case(&state.config.character_name)
                    });
                    let char_meta = state.characters.iter().find(|c| {
                        c.name
                            .eq_ignore_ascii_case(&state.config.character_name)
                    });
                    let lv = gear_match
                        .map(|g| g.level)
                        .filter(|&l| l > 0)
                        .or_else(|| char_meta.map(|c| c.level))
                        .unwrap_or(0);
                    let asc = gear_match
                        .map(|g| g.class.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| char_meta.map(|c| c.class.as_str()))
                        .unwrap_or("");
                    let lv_s = lv.to_string();
                    match (lv > 0, !asc.is_empty()) {
                        (true, true) => {
                            tf(lang, "header.lv_dot_class", &[("lv", &lv_s), ("class", asc)])
                        }
                        (true, false) => tf(lang, "header.lv_dot", &[("lv", &lv_s)]),
                        (false, true) => asc.to_string(),
                        (false, false) => String::new(),
                    }
                } else {
                    String::new()
                };

                let title_galley = ui.painter().layout_no_wrap(
                    "PoE Wealth".to_string(),
                    title_font,
                    TEXT_PRIMARY,
                );
                let char_raw_w = ui
                    .painter()
                    .layout_no_wrap(char_label.to_string(), link_font.clone(), TEXT_SECONDARY)
                    .size()
                    .x
                    .min(180.0);
                let league_raw_w = ui
                    .painter()
                    .layout_no_wrap(active_league.clone(), link_font.clone(), TEXT_SECONDARY)
                    .size()
                    .x
                    .min(200.0);
                let meta_raw_w = if meta_txt.is_empty() {
                    0.0
                } else {
                    ui.painter()
                        .layout_no_wrap(meta_txt.clone(), link_font.clone(), TEXT_MUTED)
                        .size()
                        .x
                        .min(210.0)
                };

                let col1_w = title_galley.size().x.max(char_raw_w).ceil();
                let col_gap = 14.0_f32;
                let col2_w = league_raw_w.max(meta_raw_w).ceil();
                let left_block_w = (col1_w + col_gap + col2_w)
                    .min((full_w - CONTENT_H - 12.0 - right_block_w - 24.0).max(200.0));

                let (left_rect, _) = ui.allocate_exact_size(
                    Vec2::new(left_block_w, CONTENT_H),
                    egui::Sense::hover(),
                );
                let col1_x = left_rect.left();
                let col2_x = left_rect.left() + col1_w + col_gap;

                // Row 1 Col 1: `POE WEALTH` cap-centered on `row1_cy`
                let title_y = (row1_cy - title_cap_off).round();
                ui.painter().galley(
                    egui::pos2(col1_x, title_y),
                    title_galley,
                    TEXT_PRIMARY,
                );

                // Row 1 Col 2: Clickable underscored League link (exact same typography as character name, cap-centered on `row1_cy`)
                let league_max_w = (left_rect.right() - col2_x).max(40.0);
                let league_hit_rect = egui::Rect::from_min_size(
                    egui::pos2(col2_x, row1_top),
                    Vec2::new(league_raw_w.min(league_max_w) + 2.0, TOP_ROW_H),
                );
                let league_resp = ui.interact(
                    league_hit_rect,
                    ui.id().with("header_league_link"),
                    egui::Sense::click(),
                );
                let league_hovered = league_resp.hovered();
                let league_txt_col = if league_hovered {
                    mode_accent
                } else if !is_poe2 && state.config.league.trim().is_empty() && !self.settings_dirty {
                    TEXT_MUTED
                } else {
                    TEXT_SECONDARY
                };
                let league_line_col = if league_hovered {
                    mode_accent
                } else {
                    Color32::from_rgba_unmultiplied(148, 160, 180, 105)
                };
                let mut league_job = egui::text::LayoutJob::single_section(
                    active_league.clone(),
                    egui::TextFormat {
                        font_id: link_font.clone(),
                        color: league_txt_col,
                        ..Default::default()
                    },
                );
                league_job.wrap = egui::text::TextWrapping {
                    max_width: league_max_w,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let league_galley = ui.painter().layout_job(league_job);
                let league_text_w = league_galley.size().x;
                let league_text_y = (row1_cy - link_cap_off).round();
                let league_ul_y = (league_text_y + league_galley.size().y + 1.0).round();
                ui.painter().galley(
                    egui::pos2(col2_x, league_text_y),
                    league_galley,
                    league_txt_col,
                );
                ui.painter().line_segment(
                    [
                        egui::pos2(col2_x, league_ul_y),
                        egui::pos2(col2_x + league_text_w, league_ul_y),
                    ],
                    Stroke::new(1.0_f32, league_line_col),
                );
                if league_resp.clicked() {
                    self.char_picker_open = false;
                    self.switch_tab(NavTab::Settings);
                    self.open_settings_league_next_frame = true;
                    ui.ctx().request_repaint();
                }
                let league_tip = if is_poe2 {
                    tf(lang, "header.tip_active_poe2_league", &[("league", &active_league)])
                } else {
                    let mut tip = tf(lang, "header.tip_active_league", &[("league", &active_league)]);
                    if !state.prices.league.is_empty()
                        && !state.prices.league.eq_ignore_ascii_case(&active_league)
                    {
                        tip.push_str(&tf(
                            lang,
                            "header.tip_pricing_ref",
                            &[("ref", &state.prices.league)],
                        ));
                    }
                    tip.push_str(t(lang, "header.tip_open_league_settings"));
                    tip
                };
                league_resp.on_hover_text(league_tip);

                // Row 2 Col 1: Clickable underscored CharacterName (or static subtitle when hidden)
                if show_char_picker {
                    let char_hit_rect = egui::Rect::from_min_size(
                        egui::pos2(col1_x, row2_top),
                        Vec2::new(char_raw_w + 2.0, BOT_ROW_H),
                    );
                    let char_resp = ui.interact(
                        char_hit_rect,
                        ui.id().with("header_char_link"),
                        egui::Sense::click(),
                    );
                    let char_active = self.char_picker_open || char_resp.hovered();
                    let active_char_empty = if is_poe2 {
                        state.config.poe2_character_name.trim().is_empty()
                    } else {
                        state.config.character_name.trim().is_empty()
                    };
                    let char_txt_col = if char_active {
                        mode_accent
                    } else if active_char_empty {
                        TEXT_MUTED
                    } else {
                        TEXT_SECONDARY
                    };
                    let char_line_col = if char_active {
                        mode_accent
                    } else {
                        Color32::from_rgba_unmultiplied(148, 160, 180, 105)
                    };
                    let mut char_job = egui::text::LayoutJob::single_section(
                        char_label.to_string(),
                        egui::TextFormat {
                            font_id: link_font.clone(),
                            color: char_txt_col,
                            ..Default::default()
                        },
                    );
                    char_job.wrap = egui::text::TextWrapping {
                        max_width: col1_w.max(60.0),
                        max_rows: 1,
                        break_anywhere: true,
                        overflow_character: Some('.'),
                    };
                    let char_galley = ui.painter().layout_job(char_job);
                    let char_text_w = char_galley.size().x;
                    let char_text_y = (row2_cy - link_cap_off).round();
                    let char_ul_y = (char_text_y + char_galley.size().y + 1.0).round();
                    ui.painter().galley(
                        egui::pos2(col1_x, char_text_y),
                        char_galley,
                        char_txt_col,
                    );
                    ui.painter().line_segment(
                        [
                            egui::pos2(col1_x, char_ul_y),
                            egui::pos2(col1_x + char_text_w, char_ul_y),
                        ],
                        Stroke::new(1.0_f32, char_line_col),
                    );
                    self.char_trigger_rect = char_hit_rect;
                    self.char_picker_anchor = egui::pos2(
                        (char_hit_rect.left() - 8.0).max(12.0),
                        char_hit_rect.bottom() + 4.0,
                    );
                    if char_resp.clicked() {
                        self.char_picker_open = !self.char_picker_open;
                    }
                    char_resp.on_hover_text(if is_poe2 {
                        t(lang, "header.tip_switch_poe2_char")
                    } else {
                        t(lang, "header.tip_switch_char")
                    });
                } else {
                    let sub_galley = ui.painter().layout_no_wrap(
                        char_label.to_string(),
                        link_font.clone(),
                        mode_accent,
                    );
                    let sub_y = (row2_cy - link_cap_off).round();
                    ui.painter().galley(egui::pos2(col1_x, sub_y), sub_galley, mode_accent);
                    self.char_trigger_rect = egui::Rect::NOTHING;
                }

                // Row 2 Col 2: `Lv. XX, Ascendancy` (PoE 1 & loaded PoE 2 char) or account tag
                if !meta_txt.is_empty() {
                    let meta_col = if is_poe2 && !poe2_has_char_meta {
                        POE2_ACCENT
                    } else {
                        TEXT_MUTED
                    };
                    let meta_galley = ui.painter().layout_no_wrap(
                        meta_txt,
                        link_font,
                        meta_col,
                    );
                    let meta_y = (row2_cy - link_cap_off).round();
                    ui.painter().galley(
                        egui::pos2(col2_x, meta_y),
                        meta_galley,
                        meta_col,
                    );
                }

                // --- RIGHT 2-ROW COMMAND & STATUS BLOCK (pixel-aligned to Row 1 & Row 2) ---
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let block_w = right_block_w.min(ui.available_width().max(320.0));

                    ui.allocate_ui_with_layout(
                        Vec2::new(block_w, CONTENT_H),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_min_width(block_w);
                            ui.set_max_width(block_w);
                            ui.spacing_mut().item_spacing.y = 0.0;

                            // --- Row 1 (`26px`): [Update Prices] 8px [Sync Char] 8px [Sync Stash] 8px | 8px [—][□][✕] ---
                            ui.allocate_ui_with_layout(
                                Vec2::new(block_w, TOP_ROW_H),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;

                                    let win_btn_sz = Vec2::new(32.0, TOP_ROW_H);
                                    let is_max =
                                        ui.input(|i| i.viewport().maximized.unwrap_or(false));

                                    let render_win_btn = |ui: &mut egui::Ui,
                                                          anim_id: &'static str,
                                                          tip: &str,
                                                          draw_icon: &dyn Fn(&egui::Painter, egui::Rect, Color32)|
                                     -> (egui::Rect, bool) {
                                        let (rect, resp) = ui.allocate_exact_size(
                                            win_btn_sz,
                                            egui::Sense::click(),
                                        );
                                        let active_or_hover =
                                            resp.hovered() || resp.is_pointer_button_down_on();
                                        let raw_t = ui.ctx().animate_bool_with_time(
                                            egui::Id::new(anim_id),
                                            active_or_hover,
                                            0.16,
                                        );
                                        let ease = raw_t * raw_t * (3.0 - 2.0 * raw_t);
                                        if ease > 0.002 {
                                            let fill_alpha = if resp.is_pointer_button_down_on() {
                                                52.0
                                            } else {
                                                28.0 * ease
                                            } as u8;
                                            let stroke_alpha = (140.0 * ease) as u8;
                                            ui.painter().rect(
                                                rect,
                                                CornerRadius::same(3),
                                                Color32::from_rgba_unmultiplied(
                                                    mode_accent.r(),
                                                    mode_accent.g(),
                                                    mode_accent.b(),
                                                    fill_alpha,
                                                ),
                                                Stroke::new(
                                                    1.0_f32,
                                                    Color32::from_rgba_unmultiplied(
                                                        mode_accent.r(),
                                                        mode_accent.g(),
                                                        mode_accent.b(),
                                                        stroke_alpha,
                                                    ),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let fg = lerp_color(TEXT_SECONDARY, mode_accent, ease);
                                        draw_icon(ui.painter(), rect, fg);
                                        let clicked = resp.on_hover_text(tip).clicked();
                                        (rect, clicked)
                                    };

                                    // 1. Close button (far right)
                                    let (close_r, close_clicked) = render_win_btn(
                                        ui,
                                        "win_ctrl_close_anim",
                                        t(lang, "header.win_close"),
                                        &|p, r, fg| {
                                            let c = r.center();
                                            let cr = 4.5_f32;
                                            p.line_segment(
                                                [
                                                    egui::pos2(c.x - cr, c.y - cr),
                                                    egui::pos2(c.x + cr, c.y + cr),
                                                ],
                                                Stroke::new(1.35_f32, fg),
                                            );
                                            p.line_segment(
                                                [
                                                    egui::pos2(c.x + cr, c.y - cr),
                                                    egui::pos2(c.x - cr, c.y + cr),
                                                ],
                                                Stroke::new(1.35_f32, fg),
                                            );
                                        },
                                    );
                                    if close_clicked {
                                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                    }

                                    ui.add_space(2.0);

                                    // 2. Maximize / Restore button
                                    let max_tip = if is_max {
                                        t(lang, "header.win_restore")
                                    } else {
                                        t(lang, "header.win_maximize")
                                    };
                                    let (max_r, max_clicked) = render_win_btn(
                                        ui,
                                        "win_ctrl_max_anim",
                                        max_tip,
                                        &|p, r, fg| {
                                            let c = r.center();
                                            if is_max {
                                                let front = egui::Rect::from_center_size(
                                                    egui::pos2(c.x - 1.5, c.y + 1.5),
                                                    Vec2::splat(7.5),
                                                );
                                                p.rect_stroke(
                                                    front,
                                                    CornerRadius::same(1),
                                                    Stroke::new(1.25_f32, fg),
                                                    egui::StrokeKind::Inside,
                                                );
                                                p.line_segment(
                                                    [
                                                        egui::pos2(
                                                            front.left() + 2.0,
                                                            front.top() - 2.5,
                                                        ),
                                                        egui::pos2(
                                                            front.right() + 2.5,
                                                            front.top() - 2.5,
                                                        ),
                                                    ],
                                                    Stroke::new(1.2_f32, fg),
                                                );
                                                p.line_segment(
                                                    [
                                                        egui::pos2(
                                                            front.right() + 2.5,
                                                            front.top() - 2.5,
                                                        ),
                                                        egui::pos2(
                                                            front.right() + 2.5,
                                                            front.bottom() - 2.0,
                                                        ),
                                                    ],
                                                    Stroke::new(1.2_f32, fg),
                                                );
                                            } else {
                                                let sq = egui::Rect::from_center_size(
                                                    c,
                                                    Vec2::splat(9.0),
                                                );
                                                p.rect_stroke(
                                                    sq,
                                                    CornerRadius::same(1),
                                                    Stroke::new(1.25_f32, fg),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                        },
                                    );
                                    if max_clicked {
                                        ui.ctx().send_viewport_cmd(
                                            egui::ViewportCommand::Maximized(!is_max),
                                        );
                                    }

                                    ui.add_space(2.0);

                                    // 3. Minimize button
                                    let (min_r, min_clicked) = render_win_btn(
                                        ui,
                                        "win_ctrl_min_anim",
                                        t(lang, "header.win_minimize"),
                                        &|p, r, fg| {
                                            let c = r.center();
                                            p.line_segment(
                                                [
                                                    egui::pos2(c.x - 5.0, c.y + 3.0),
                                                    egui::pos2(c.x + 5.0, c.y + 3.0),
                                                ],
                                                Stroke::new(1.35_f32, fg),
                                            );
                                        },
                                    );
                                    if min_clicked {
                                        ui.ctx().send_viewport_cmd(
                                            egui::ViewportCommand::Minimized(true),
                                        );
                                    }

                                    self.window_controls_rect =
                                        close_r.union(max_r).union(min_r).expand(4.0);

                                    // Even 8px separator spacing on both sides
                                    ui.add_space(BTN_GAP);
                                    let (sep_r, _) = ui.allocate_exact_size(
                                        Vec2::new(1.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().line_segment(
                                        [
                                            egui::pos2(sep_r.center().x, sep_r.top()),
                                            egui::pos2(sep_r.center().x, sep_r.bottom()),
                                        ],
                                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                                    );
                                    ui.add_space(BTN_GAP);

                                    let sync_running = self.handle.is_stash_sync_running();
                                    let busy = state.busy_message.is_some();
                                    let needs_first_sync = state.needs_first_sync_glow();

                                    // Helper painting pixel-exact `w x TOP_ROW_H` header action buttons with cap-centered text
                                    let render_action_btn = |ui: &mut egui::Ui,
                                                             label: &str,
                                                             w: f32,
                                                             enabled: bool,
                                                             fg_enabled: Color32,
                                                             border_enabled: Color32,
                                                             tip: Option<&str>|
                                     -> bool {
                                        let sense = if enabled {
                                            egui::Sense::click()
                                        } else {
                                            egui::Sense::hover()
                                        };
                                        let (rect, resp) =
                                            ui.allocate_exact_size(Vec2::new(w, TOP_ROW_H), sense);
                                        let hov = enabled && resp.hovered();
                                        let down = enabled && resp.is_pointer_button_down_on();
                                        let fill = if down {
                                            Color32::from_rgb(28, 32, 42)
                                        } else if hov {
                                            BG_HOVER
                                        } else {
                                            BG_CARD
                                        };
                                        let stroke_col = if !enabled {
                                            BORDER_SUBTLE
                                        } else if hov || down {
                                            fg_enabled
                                        } else {
                                            border_enabled
                                        };
                                        let fg = if enabled { fg_enabled } else { TEXT_MUTED };
                                        let p = ui.painter();
                                        p.rect(
                                            rect,
                                            CornerRadius::same(3),
                                            fill,
                                            Stroke::new(1.0_f32, stroke_col),
                                            egui::StrokeKind::Inside,
                                        );
                                        let galley = p.layout_no_wrap(
                                            label.to_string(),
                                            btn_font.clone(),
                                            fg,
                                        );
                                        let gx = (rect.center().x - galley.size().x * 0.5).round();
                                        let gy = (row1_cy - btn_cap_off).round();
                                        p.galley(egui::pos2(gx, gy), galley, fg);
                                        let clicked = resp.clicked();
                                        if let Some(t) = tip {
                                            resp.on_hover_text(t);
                                        }
                                        enabled && clicked
                                    };

                                    // 4-6. Header Sync & Price action buttons (build-configurable via `vis.*.is_hidden`)
                                    if is_poe2 {
                                        let mut need_gap = false;
                                        if !vis.header_sync_stash_btn.is_hidden {
                                            let _ = render_action_btn(
                                                ui,
                                                t(lang, "header.btn_sync_stash"),
                                                stash_btn_w,
                                                false,
                                                POE2_ACCENT,
                                                POE2_ACCENT_DIM,
                                                Some(t(lang, "header.tip_poe2_stash_pending")),
                                            );
                                            need_gap = true;
                                        }
                                        if !vis.header_sync_char_btn.is_hidden {
                                            if need_gap {
                                                ui.add_space(BTN_GAP);
                                            }
                                            let _ = render_action_btn(
                                                ui,
                                                t(lang, "header.btn_sync_char"),
                                                char_btn_w,
                                                false,
                                                POE2_ACCENT,
                                                POE2_ACCENT_DIM,
                                                Some(t(lang, "header.tip_poe2_char_pending")),
                                            );
                                            need_gap = true;
                                        }
                                        if !vis.header_update_prices_btn.is_hidden {
                                            if need_gap {
                                                ui.add_space(BTN_GAP);
                                            }
                                            let p2_price_lbl = if state.poe2_prices_loading {
                                                t(lang, "header.btn_updating")
                                            } else {
                                                t(lang, "header.btn_update_prices")
                                            };
                                            if render_action_btn(
                                                ui,
                                                p2_price_lbl,
                                                price_btn_w,
                                                !state.poe2_prices_loading,
                                                POE2_ACCENT,
                                                POE2_ACCENT_DIM,
                                                Some(t(lang, "header.tip_update_poe2_prices")),
                                            ) {
                                                self.handle.send(TrackerCommand::RefreshPoe2Prices {
                                                    force: true,
                                                });
                                            }
                                        }
                                    } else {
                                    // 4. Sync Stash button
                                    if sync_running {
                                        if render_action_btn(
                                            ui,
                                            t(lang, "header.btn_stop_sync"),
                                            stash_btn_w,
                                            true,
                                            ACCENT_RED,
                                            ACCENT_RED,
                                            Some(t(lang, "header.tip_stop_sync")),
                                        ) {
                                            self.handle.cancel_stash_sync();
                                        }
                                    } else if needs_first_sync && !busy {
                                        let (t_now, focused) =
                                            ui.ctx().input(|i| (i.time, i.focused));
                                        let pulse = if focused {
                                            ui.ctx()
                                                .request_repaint_after(Duration::from_millis(50));
                                            (0.5 + 0.5 * (t_now * 3.0).sin()) as f32
                                        } else {
                                            0.5_f32
                                        };

                                        let (btn_rect, btn_resp) = ui.allocate_exact_size(
                                            Vec2::new(stash_btn_w, TOP_ROW_H),
                                            egui::Sense::click(),
                                        );
                                        let pointer_in_btn = ui.ctx().input(|i| {
                                            i.pointer
                                                .hover_pos()
                                                .is_some_and(|p| btn_rect.contains(p))
                                        });
                                        let hovered = !self.changelog_open
                                            && !self.credits_open
                                            && !self.privacy_open
                                            && !self.update_modal_open
                                            && !self.char_picker_open
                                            && !self.rates_picker_open
                                            && !self.settings_league_open
                                            && !self.settings_char_open
                                            && (btn_resp.hovered() || pointer_in_btn);
                                        let halo_a1 = ((34.0 + 36.0 * pulse)
                                            + if hovered { 22.0 } else { 0.0 })
                                            as u8;
                                        let halo_a2 = ((72.0 + 48.0 * pulse)
                                            + if hovered { 28.0 } else { 0.0 })
                                            as u8;
                                        let p = ui.painter();
                                        p.rect_filled(
                                            btn_rect.expand(4.5),
                                            CornerRadius::same(6),
                                            Color32::from_rgba_unmultiplied(238, 192, 92, halo_a1),
                                        );
                                        p.rect_filled(
                                            btn_rect.expand(2.0),
                                            CornerRadius::same(4),
                                            Color32::from_rgba_unmultiplied(245, 204, 108, halo_a2),
                                        );
                                        let base_fill = lerp_color(
                                            Color32::from_rgb(206, 158, 66),
                                            Color32::from_rgb(238, 194, 98),
                                            if hovered { 1.0 } else { pulse },
                                        );
                                        p.rect(
                                            btn_rect,
                                            CornerRadius::same(3),
                                            base_fill,
                                            Stroke::new(
                                                1.25_f32,
                                                Color32::from_rgb(255, 232, 166),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        let galley = p.layout_no_wrap(
                                            t(lang, "header.btn_sync_stash").to_string(),
                                            btn_font.clone(),
                                            Color32::from_rgb(16, 18, 24),
                                        );
                                        p.galley(
                                            egui::pos2(
                                                (btn_rect.center().x - galley.size().x * 0.5)
                                                    .round(),
                                                (row1_cy - btn_cap_off).round(),
                                            ),
                                            galley,
                                            Color32::from_rgb(16, 18, 24),
                                        );

                                        if hovered {
                                            let tip_w = 278.0_f32;
                                            let tip_x = (btn_rect.right() - tip_w).max(8.0);
                                            let tip_y = btn_rect.bottom() + 8.0;
                                            let tp = ui.ctx().layer_painter(egui::LayerId::new(
                                                egui::Order::Tooltip,
                                                egui::Id::new("first_sync_instant_tooltip"),
                                            ));
                                            let inner_w = tip_w - 24.0;
                                            let title_g = tp.layout(
                                                t(lang, "header.no_snapshots_title").to_string(),
                                                Self::font_semibold(10.5),
                                                ACCENT_GOLD,
                                                inner_w,
                                            );
                                            let body_g = tp.layout(
                                                t(lang, "header.no_snapshots_body").to_string(),
                                                FontId::proportional(11.5),
                                                TEXT_PRIMARY,
                                                inner_w,
                                            );
                                            let tip_h =
                                                18.0 + title_g.size().y + 5.0 + body_g.size().y;
                                            let tip_rect = egui::Rect::from_min_size(
                                                egui::pos2(tip_x, tip_y),
                                                Vec2::new(tip_w, tip_h),
                                            );
                                            tp.rect(
                                                tip_rect,
                                                CornerRadius::same(4),
                                                Color32::from_rgb(18, 21, 30),
                                                Stroke::new(1.0_f32, ACCENT_GOLD),
                                                egui::StrokeKind::Inside,
                                            );
                                            tp.galley(
                                                egui::pos2(
                                                    tip_rect.left() + 12.0,
                                                    tip_rect.top() + 9.0,
                                                ),
                                                title_g.clone(),
                                                ACCENT_GOLD,
                                            );
                                            tp.galley(
                                                egui::pos2(
                                                    tip_rect.left() + 12.0,
                                                    tip_rect.top()
                                                        + 9.0
                                                        + title_g.size().y
                                                        + 5.0,
                                                ),
                                                body_g,
                                                TEXT_PRIMARY,
                                            );
                                        }
                                        if btn_resp.clicked() {
                                            self.handle.send(TrackerCommand::RefreshTrackedStash);
                                            self.switch_tab(NavTab::Overview);
                                        }
                                    } else if render_action_btn(
                                        ui,
                                        t(lang, "header.btn_sync_stash"),
                                        stash_btn_w,
                                        !busy,
                                        ACCENT_GOLD,
                                        ACCENT_GOLD_DIM,
                                        None,
                                    ) {
                                        self.handle.send(TrackerCommand::RefreshTrackedStash);
                                    }

                                    ui.add_space(BTN_GAP);

                                    // 5. Sync Char button
                                    let can_sync_char = state.is_account_bound()
                                        && !state.config.character_name.trim().is_empty()
                                        && !state.character_gear_loading;
                                    let char_btn_label = if state.character_gear_loading {
                                        t(lang, "header.btn_syncing")
                                    } else {
                                        t(lang, "header.btn_sync_char")
                                    };
                                    let char_tip = if !state.is_account_bound()
                                        || state.config.character_name.trim().is_empty()
                                    {
                                        t(lang, "header.tip_sync_char_sign_in").to_string()
                                    } else if let Some(ref snap) = state.character_gear {
                                        let ago = (Utc::now() - snap.fetched_at)
                                            .num_seconds()
                                            .max(0);
                                        let age_s = if ago < 60 {
                                            t(lang, "common.just_now").to_string()
                                        } else if ago < 3600 {
                                            let m = (ago / 60).to_string();
                                            tf(lang, "common.mins_ago", &[("m", &m)])
                                        } else {
                                            let h = (ago / 3600).to_string();
                                            tf(lang, "common.hours_ago", &[("h", &h)])
                                        };
                                        format!("{} ({age_s})", t(lang, "header.tip_sync_char"))
                                    } else {
                                        t(lang, "header.tip_sync_char").to_string()
                                    };
                                    if render_action_btn(
                                        ui,
                                        char_btn_label,
                                        char_btn_w,
                                        can_sync_char,
                                        ACCENT_GOLD,
                                        ACCENT_GOLD_DIM,
                                        Some(&char_tip),
                                    ) {
                                        self.char_ui.auto_requested_char =
                                            Some(state.config.character_name.clone());
                                        self.handle.send(TrackerCommand::FetchCharacterGear);
                                    }

                                    ui.add_space(BTN_GAP);

                                    // 6. Update Prices button
                                    let price_tip = if state.config.auto_price_refresh_mins == 0 {
                                        t(lang, "header.tip_update_prices_manual").to_string()
                                    } else if let Some(next_p) = state.next_price_refresh_at {
                                        let rem = next_p
                                            .signed_duration_since(Utc::now())
                                            .num_minutes()
                                            .max(1);
                                        let iv = state.config.auto_price_refresh_mins.to_string();
                                        let rem_s = rem.to_string();
                                        tf(
                                            lang,
                                            "header.tip_update_prices_auto_next",
                                            &[("interval", &iv), ("next", &rem_s)],
                                        )
                                    } else {
                                        let iv = state.config.auto_price_refresh_mins.to_string();
                                        tf(
                                            lang,
                                            "header.tip_update_prices_auto",
                                            &[("interval", &iv)],
                                        )
                                    };
                                    if render_action_btn(
                                        ui,
                                        t(lang, "header.btn_update_prices"),
                                        price_btn_w,
                                        !busy,
                                        ACCENT_GOLD,
                                        ACCENT_GOLD_DIM,
                                        Some(&price_tip),
                                    ) {
                                        self.handle
                                            .send(TrackerCommand::RefreshPrices { force: true });
                                    }
                                    }
                                },
                            );

                            ui.add_space(ROW_GAP);

                            // --- Row 2 (`17px`): Status text + progress counter + [Quota]/[Trade] on EXACT same baseline (`row2_cy`) ---
                            if is_poe2 {
                                let (status_row_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(block_w, BOT_ROW_H),
                                    egui::Sense::hover(),
                                );
                                let show_oauth_badge = !vis.header_oauth_badge.is_hidden;
                                let (tag_str, tag_col) = if show_oauth_badge && state.oauth_connected {
                                    ("[OAuth 2.1]".to_string(), ACCENT_GREEN)
                                } else {
                                    (t(lang, "header.poe2_ready_tag").to_string(), POE2_ACCENT)
                                };
                                let tag_galley = ui.painter().layout_no_wrap(
                                    tag_str,
                                    mono_status_font.clone(),
                                    tag_col,
                                );
                                let tag_x = (status_row_rect.right() - tag_galley.size().x).round();
                                let tag_y = (row2_cy - mono_cap_off).round();
                                ui.painter().galley(
                                    egui::pos2(tag_x, tag_y),
                                    tag_galley,
                                    tag_col,
                                );
                                let mut p2_is_update_notice = false;
                                let (p2_msg, p2_col) = if show_oauth_badge && state.oauth_in_flight {
                                    (
                                        t(lang, "header.poe2_oauth_waiting").to_string(),
                                        POE2_ACCENT,
                                    )
                                } else if show_oauth_badge && state.poe2_characters_loading {
                                    (
                                        t(lang, "header.poe2_fetching_profile").to_string(),
                                        POE2_ACCENT,
                                    )
                                } else if state.poe2_prices_loading {
                                    (
                                        t(lang, "header.poe2_fetching_prices").to_string(),
                                        POE2_ACCENT,
                                    )
                                } else if show_oauth_badge && state.oauth_error.is_some() {
                                    (state.oauth_error.clone().unwrap_or_default(), ACCENT_RED)
                                } else if let Some((u_msg, u_col)) =
                                    self.top_right_update_notice(lang, state, POE2_ACCENT)
                                {
                                    p2_is_update_notice = true;
                                    (u_msg, u_col)
                                } else if vis.settings_account_auth.is_hidden
                                    && (state.poe2_status_banner.contains("link your Path of Exile")
                                        || state.poe2_status_banner.contains("OAuth"))
                                {
                                    (
                                        t(lang, "header.poe2_ready_banner").to_string(),
                                        TEXT_SECONDARY,
                                    )
                                } else {
                                    (
                                        localize_status_banner(lang, &state.poe2_status_banner),
                                        TEXT_SECONDARY,
                                    )
                                };
                                let msg_max_w = (tag_x - BTN_GAP - status_row_rect.left()).max(40.0);
                                let mut msg_job = egui::text::LayoutJob::single_section(
                                    p2_msg.clone(),
                                    egui::TextFormat {
                                        font_id: status_font,
                                        color: p2_col,
                                        ..Default::default()
                                    },
                                );
                                msg_job.wrap = egui::text::TextWrapping {
                                    max_width: msg_max_w,
                                    max_rows: 1,
                                    break_anywhere: true,
                                    overflow_character: Some('…'),
                                };
                                let msg_galley = ui.painter().layout_job(msg_job);
                                let msg_y = (row2_cy - status_cap_off).round();
                                ui.painter().galley(
                                    egui::pos2(status_row_rect.left(), msg_y),
                                    msg_galley,
                                    p2_col,
                                );
                                if !p2_msg.is_empty() {
                                    let msg_hit = egui::Rect::from_min_max(
                                        status_row_rect.min,
                                        egui::pos2((tag_x - BTN_GAP).max(status_row_rect.left()), status_row_rect.bottom()),
                                    );
                                    let resp = ui
                                        .interact(
                                            msg_hit,
                                            ui.id().with("header_poe2_status_hover"),
                                            if p2_is_update_notice {
                                                egui::Sense::click()
                                            } else {
                                                egui::Sense::hover()
                                            },
                                        )
                                        .on_hover_text(&p2_msg);
                                    if p2_is_update_notice {
                                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if resp.clicked() {
                                            self.update_modal_open = true;
                                            self.update_action_notice = None;
                                            self.changelog_open = false;
                                            self.credits_open = false;
                                            self.privacy_open = false;
                                        }
                                    }
                                }
                            } else {
                            let stash_pacing = state.quota.waiting_secs >= 0.8;
                            let trade_pacing = state.trade_quota.waiting_secs >= 0.8;
                            let trade_active = state.is_trade_query_active();
                            let is_pacing = stash_pacing || trade_pacing;
                            let show_bar = state.busy_message.is_some()
                                || state.sync_progress.is_some()
                                || state.character_gear_loading
                                || trade_active
                                || trade_pacing;

                            let mut is_update_notice = false;
                            let (msg, col) = if let Some(busy_s) = &state.busy_message {
                                let busy_loc = localize_status_banner(lang, busy_s);
                                if stash_pacing {
                                    let reason = state
                                        .quota
                                        .pacing_reason
                                        .as_deref()
                                        .map(|r| localize_status_banner(lang, r))
                                        .unwrap_or_else(|| {
                                            t(lang, "header.ggg_rate_window").to_string()
                                        });
                                    let secs = format!("{:.0}", state.quota.waiting_secs.ceil());
                                    (
                                        tf(
                                            lang,
                                            "header.waiting_for_window",
                                            &[
                                                ("prefix", &busy_loc),
                                                ("secs", &secs),
                                                ("reason", &reason),
                                            ],
                                        ),
                                        ACCENT_AMBER,
                                    )
                                } else {
                                    (busy_loc, ACCENT_GOLD)
                                }
                            } else if trade_pacing {
                                let reason = state
                                    .trade_quota
                                    .pacing_reason
                                    .as_deref()
                                    .map(|r| localize_status_banner(lang, r))
                                    .unwrap_or_else(|| {
                                        t(lang, "header.ggg_trade_window").to_string()
                                    });
                                let prefix = state
                                    .trade_busy_message
                                    .as_deref()
                                    .map(|p| localize_status_banner(lang, p))
                                    .unwrap_or_else(|| {
                                        t(lang, "header.ggg_trade_throttled").to_string()
                                    });
                                let secs = format!("{:.0}", state.trade_quota.waiting_secs.ceil());
                                (
                                    tf(
                                        lang,
                                        "header.waiting_for_window",
                                        &[
                                            ("prefix", &prefix),
                                            ("secs", &secs),
                                            ("reason", &reason),
                                        ],
                                    ),
                                    ACCENT_AMBER,
                                )
                            } else if trade_active {
                                let label = state
                                    .trade_busy_message
                                    .as_deref()
                                    .map(|p| localize_status_banner(lang, p))
                                    .unwrap_or_else(|| t(lang, "header.querying_trade").to_string());
                                (label, ACCENT_GOLD)
                            } else if state.character_gear_loading {
                                (
                                    tf(
                                        lang,
                                        "header.syncing_char",
                                        &[("name", &state.config.character_name)],
                                    ),
                                    ACCENT_GOLD,
                                )
                            } else if let Some(err_s) = &state.last_error {
                                (localize_status_banner(lang, err_s), ACCENT_RED)
                            } else if let Some((u_msg, u_col)) =
                                self.top_right_update_notice(lang, state, ACCENT_GOLD)
                            {
                                is_update_notice = true;
                                (u_msg, u_col)
                            } else {
                                (localize_status_banner(lang, &state.status_banner), TEXT_SECONDARY)
                            };

                            let show_trade_quota = trade_pacing
                                || trade_active
                                || (self.active_tab == NavTab::Character
                                    && state.trade_quota.total_requests_sent > 0);
                            let (quota_bracket, quota_col) = if stash_pacing {
                                let secs = format!("{:.0}", state.quota.waiting_secs.ceil());
                                (tf(lang, "header.quota_wait", &[("secs", &secs)]), ACCENT_AMBER)
                            } else if trade_pacing {
                                let secs = format!("{:.0}", state.trade_quota.waiting_secs.ceil());
                                (tf(lang, "header.trade_wait", &[("secs", &secs)]), ACCENT_AMBER)
                            } else if show_trade_quota {
                                // Show the highest-utilization GGG Trade rolling window (10s / 60s / 300s)
                                let busiest = state
                                    .trade_quota
                                    .rules
                                    .iter()
                                    .max_by(|a, b| {
                                        let ra = a.0 as f32 / a.1.max(1) as f32;
                                        let rb = b.0 as f32 / b.1.max(1) as f32;
                                        ra.total_cmp(&rb)
                                    })
                                    .copied();
                                if let Some((used, max, _)) = busiest {
                                    let near_cap = used + 1 >= max;
                                    let u = used.to_string();
                                    let m = max.to_string();
                                    (
                                        tf(lang, "header.trade_quota", &[("used", &u), ("max", &m)]),
                                        if near_cap {
                                            ACCENT_AMBER
                                        } else if trade_active {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_MUTED
                                        },
                                    )
                                } else {
                                    (t(lang, "header.trade_safe").to_string(), TEXT_MUTED)
                                }
                            } else if let Some(&(used, max, _)) = state.quota.rules.first() {
                                let u = used.to_string();
                                let m = max.to_string();
                                (
                                    tf(lang, "header.quota_used", &[("used", &u), ("max", &m)]),
                                    if show_bar { ACCENT_GREEN } else { TEXT_MUTED },
                                )
                            } else {
                                (t(lang, "header.quota_safe").to_string(), TEXT_MUTED)
                            };

                            let (status_row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(block_w, BOT_ROW_H),
                                egui::Sense::hover(),
                            );
                            let quota_galley = ui.painter().layout_no_wrap(
                                quota_bracket.clone(),
                                mono_status_font.clone(),
                                quota_col,
                            );
                            let quota_w = quota_galley.size().x;
                            let quota_x = (status_row_rect.right() - quota_w).round();
                            let quota_y = (row2_cy - mono_cap_off).round();
                            ui.painter().galley(
                                egui::pos2(quota_x, quota_y),
                                quota_galley,
                                quota_col,
                            );
                            let q_hit = egui::Rect::from_min_max(
                                egui::pos2(quota_x, status_row_rect.top()),
                                status_row_rect.max,
                            );
                            ui.interact(
                                q_hit,
                                ui.id().with("header_quota_hover"),
                                egui::Sense::hover(),
                            )
                            .on_hover_ui(|ui| {
                                ui.label(
                                    RichText::new(t(lang, "header.quota_stash_title"))
                                        .font(Self::font_semibold(11.0))
                                        .color(TEXT_PRIMARY),
                                );
                                for &(used, max, period) in &state.quota.rules {
                                    ui.label(
                                        RichText::new(format!(
                                            "{period}s: {used}/{max}"
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_SECONDARY),
                                    );
                                }
                                let s_sent = state.quota.total_requests_sent.to_string();
                                let s_429 = state.quota.total_429s.to_string();
                                ui.label(
                                    RichText::new(tf(
                                        lang,
                                        "header.quota_sent",
                                        &[("sent", &s_sent), ("hits", &s_429)],
                                    ))
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(t(lang, "header.quota_trade_title"))
                                        .font(Self::font_semibold(11.0))
                                        .color(ACCENT_GOLD),
                                );
                                for &(used, max, period) in &state.trade_quota.rules {
                                    ui.label(
                                        RichText::new(format!(
                                            "{period}s: {used}/{max}"
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_SECONDARY),
                                    );
                                }
                                if state.trade_quota.waiting_secs >= 0.8 {
                                    let why = state
                                        .trade_quota
                                        .pacing_reason
                                        .as_deref()
                                        .unwrap_or("GGG Trade cooldown");
                                    let secs = format!("{:.0}", state.trade_quota.waiting_secs.ceil());
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "header.quota_cooldown",
                                            &[("secs", &secs), ("why", why)],
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(ACCENT_AMBER),
                                    );
                                }
                                let t_sent = state.trade_quota.total_requests_sent.to_string();
                                let t_429 = state.trade_quota.total_429s.to_string();
                                ui.label(
                                    RichText::new(tf(
                                        lang,
                                        "header.quota_sent",
                                        &[("sent", &t_sent), ("hits", &t_429)],
                                    ))
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                                );
                            });

                            let active_prog: Option<(usize, usize, f32)> =
                                if let Some(prog) = &state.sync_progress {
                                    Some((prog.completed, prog.total, prog.fraction()))
                                } else if let Some((done, total)) = state.character_unique_progress
                                {
                                    if total > 0 {
                                        Some((
                                            done,
                                            total,
                                            (done as f32 / total as f32).clamp(0.0, 1.0),
                                        ))
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };

                            let mut right_limit_x = quota_x - BTN_GAP;
                            if let Some((completed, total, frac)) = active_prog {
                                let pct = (frac * 100.0).round() as u32;
                                let prog_col = if is_pacing {
                                    ACCENT_AMBER
                                } else {
                                    TEXT_SECONDARY
                                };
                                let prog_galley = ui.painter().layout_no_wrap(
                                    format!("{completed}/{total}  {pct}%"),
                                    mono_status_font.clone(),
                                    prog_col,
                                );
                                let prog_x = (right_limit_x - prog_galley.size().x).round();
                                let prog_y = (row2_cy - mono_cap_off).round();
                                ui.painter().galley(
                                    egui::pos2(prog_x, prog_y),
                                    prog_galley,
                                    prog_col,
                                );
                                right_limit_x = prog_x - BTN_GAP;
                            }

                            let msg_max_w = (right_limit_x - status_row_rect.left()).max(40.0);
                            let mut msg_job = egui::text::LayoutJob::single_section(
                                msg.clone(),
                                egui::TextFormat {
                                    font_id: status_font,
                                    color: col,
                                    ..Default::default()
                                },
                            );
                            msg_job.wrap = egui::text::TextWrapping {
                                max_width: msg_max_w,
                                max_rows: 1,
                                break_anywhere: true,
                                overflow_character: Some('…'),
                            };
                            let msg_galley = ui.painter().layout_job(msg_job);
                            let msg_y = (row2_cy - status_cap_off).round();
                            ui.painter().galley(
                                egui::pos2(status_row_rect.left(), msg_y),
                                msg_galley,
                                col,
                            );
                            if !msg.is_empty() {
                                let msg_hit = egui::Rect::from_min_max(
                                    status_row_rect.min,
                                    egui::pos2(right_limit_x, status_row_rect.bottom()),
                                );
                                let resp = ui
                                    .interact(
                                        msg_hit,
                                        ui.id().with("header_status_hover"),
                                        if is_update_notice {
                                            egui::Sense::click()
                                        } else {
                                            egui::Sense::hover()
                                        },
                                    )
                                    .on_hover_text(&msg);
                                if is_update_notice {
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        self.update_modal_open = true;
                                        self.update_action_notice = None;
                                        self.changelog_open = false;
                                        self.credits_open = false;
                                        self.privacy_open = false;
                                    }
                                }
                            }

                            // --- Active Progress Bar: strictly HIDDEN while idle; exact original graphics & animation when syncing! ---
                            if show_bar {
                                let bar_rect = egui::Rect::from_min_size(
                                    egui::pos2(
                                        status_row_rect.left(),
                                        status_row_rect.bottom() + 3.0,
                                    ),
                                    Vec2::new(block_w, 4.0),
                                );
                                let painter = ui.painter();
                                painter.rect_filled(
                                    bar_rect,
                                    CornerRadius::same(2),
                                    BORDER_SUBTLE,
                                );

                                let t = ui.input(|i| i.time) as f32;
                                let base_col =
                                    if is_pacing { ACCENT_AMBER } else { ACCENT_GOLD };
                                let shimmer_col = if is_pacing {
                                    Color32::from_rgb(248, 206, 138)
                                } else {
                                    Color32::from_rgb(245, 224, 174)
                                };

                                if let Some((_, _, prog_frac)) = active_prog {
                                    let target = prog_frac.clamp(0.02, 1.0);
                                    if !self.sync_bar_active || target < self.sync_bar_frac - 0.15
                                    {
                                        self.sync_bar_frac = target.min(0.04);
                                        self.sync_bar_active = true;
                                    } else {
                                        let dt = ui
                                            .ctx()
                                            .input(|i| i.stable_dt.clamp(0.001, 0.033));
                                        let diff = target - self.sync_bar_frac;
                                        if diff.abs() > 0.0005 {
                                            // Crisp, taut exponential step glide (~170ms to 90%)
                                            self.sync_bar_frac +=
                                                diff * (1.0 - (-dt / 0.075).exp());
                                        } else {
                                            self.sync_bar_frac = target;
                                        }
                                    }
                                    let frac = self.sync_bar_frac.clamp(0.02, 1.0);
                                    let fill_w = (bar_rect.width() * frac).max(6.0);
                                    let fill_rect = egui::Rect::from_min_size(
                                        bar_rect.min,
                                        Vec2::new(fill_w, bar_rect.height()),
                                    );
                                    painter.rect_filled(
                                        fill_rect,
                                        CornerRadius::same(2),
                                        base_col,
                                    );

                                    // Subtle bright leading-edge cap
                                    let cap_w = 3.0_f32.min(fill_w);
                                    let cap_rect = egui::Rect::from_min_max(
                                        egui::pos2(fill_rect.max.x - cap_w, fill_rect.min.y),
                                        fill_rect.max,
                                    );
                                    painter.rect_filled(
                                        cap_rect,
                                        CornerRadius::same(1),
                                        shimmer_col,
                                    );

                                    // Smooth animated specular sweep inside the filled region
                                    if !is_pacing {
                                        let sweep_w =
                                            (fill_w * 0.24).clamp(16.0, 84.0).min(fill_w);
                                        let speed = 0.85;
                                        let phase = (t * speed) % 1.35;
                                        let x0 =
                                            fill_rect.min.x + (fill_w + sweep_w) * phase - sweep_w;
                                        let clamped_x0 = x0.max(fill_rect.min.x);
                                        let clamped_x1 = (x0 + sweep_w).min(fill_rect.max.x);
                                        if clamped_x1 > clamped_x0 + 1.0 {
                                            let glow_rect = egui::Rect::from_min_max(
                                                egui::pos2(clamped_x0, fill_rect.min.y),
                                                egui::pos2(clamped_x1, fill_rect.max.y),
                                            );
                                            painter.rect_filled(
                                                glow_rect,
                                                CornerRadius::same(2),
                                                shimmer_col,
                                            );
                                        }
                                    }
                                    if is_pacing && (target - self.sync_bar_frac).abs() <= 0.001 {
                                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                                    } else {
                                        ui.ctx().request_repaint();
                                    }
                                } else {
                                    self.sync_bar_active = false;
                                    self.sync_bar_frac = 0.0;
                                    // Indeterminate gliding gold highlight for single-shot fetches
                                    let pill_w =
                                        (bar_rect.width() * 0.24).clamp(40.0, 140.0);
                                    let travel = (bar_rect.width() - pill_w).max(0.0);
                                    let phase = if is_pacing {
                                        0.5_f32
                                    } else {
                                        0.5 - 0.5 * (t * 2.4).cos()
                                    };
                                    let pill_rect = egui::Rect::from_min_size(
                                        egui::pos2(
                                            bar_rect.min.x + travel * phase,
                                            bar_rect.min.y,
                                        ),
                                        Vec2::new(pill_w, bar_rect.height()),
                                    );
                                    painter.rect_filled(
                                        pill_rect,
                                        CornerRadius::same(2),
                                        base_col,
                                    );
                                    if is_pacing {
                                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                                    } else {
                                        ui.ctx().request_repaint();
                                    }
                                }
                            } else {
                                self.sync_bar_active = false;
                                self.sync_bar_frac = 0.0;
                            }
                            }
                        },
                    );
                });
            },
        );
    }


    /// Inline hyperlink aligned pixel-identically with `ui.label(...)`: delegates directly to
    /// `egui::Label::layout_in_ui` (0.0px vertical offset in every layout) and paints a crisp
    /// 1px underline + pointer cursor on hover.
    pub(super) fn render_styled_hyperlink(
        ui: &mut egui::Ui,
        label: &str,
        font: FontId,
        rest_col: Color32,
        hover_col: Color32,
        tip: &str,
    ) -> bool {
        let (pos, galley, resp) = egui::Label::new(RichText::new(label).font(font).color(rest_col))
            .selectable(false)
            .sense(egui::Sense::click())
            .layout_in_ui(ui);
        let bounds = if galley.mesh_bounds.is_positive() {
            galley.mesh_bounds
        } else {
            galley.rect
        };
        let text_rect = bounds.translate(pos.to_vec2());
        let pointer_on_text = ui.rect_contains_pointer(text_rect.expand2(Vec2::new(1.0, 2.0)));
        let hovered = resp.hovered() && pointer_on_text;
        if hovered {
            ui.painter()
                .galley_with_override_text_color(pos, galley, hover_col);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().line_segment(
                [
                    egui::pos2(text_rect.left(), text_rect.bottom() + 1.5),
                    egui::pos2(text_rect.right(), text_rect.bottom() + 1.5),
                ],
                Stroke::new(1.0_f32, hover_col),
            );
        } else {
            ui.painter().galley(pos, galley, rest_col);
        }
        let clicked = resp.clicked() && pointer_on_text;
        if pointer_on_text {
            resp.on_hover_text(tip);
        }
        clicked
    }

    /// Subtle brighter inline hyperlink that highlights with the active mode accent and a 1px underline on hover.
    pub(super) fn render_hyperlink_text(ui: &mut egui::Ui, label: &str, tip: &str) -> bool {
        let hover_col = ui.visuals().selection.stroke.color;
        Self::render_styled_hyperlink(
            ui,
            label,
            Self::font_mono(10.5),
            Color32::from_rgb(196, 206, 222),
            hover_col,
            tip,
        )
    }

    pub(super) fn render_about_footer_bar(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let lang = state.config.language;
        let mode_accent = self.active_mode_accent();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            ui.label(
                RichText::new(crate::app_info::APP_NAME)
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            let ver_label = format!("v{}", crate::app_info::APP_VERSION);
            if Self::render_hyperlink_text(ui, &ver_label, t(lang, "footer.changelog_tip")) {
                self.changelog_open = true;
                self.credits_open = false;
                self.privacy_open = false;
                self.update_modal_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            if Self::render_hyperlink_text(
                ui,
                t(lang, "footer.credits"),
                t(lang, "footer.credits_tip"),
            ) {
                self.credits_open = true;
                self.changelog_open = false;
                self.privacy_open = false;
                self.update_modal_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            if Self::render_hyperlink_text(
                ui,
                t(lang, "footer.privacy"),
                t(lang, "footer.privacy_tip"),
            ) {
                self.privacy_open = true;
                self.policy_tab = PolicyTab::Privacy;
                self.policy_tab_lip_from = None;
                self.policy_tab_last_bounds = None;
                self.changelog_open = false;
                self.credits_open = false;
                self.update_modal_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            let repo_tip = tf(lang, "footer.open_url", &[("url", crate::app_info::APP_REPO_URL)]);
            if Self::render_hyperlink_text(ui, t(lang, "footer.github"), &repo_tip) {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(crate::app_info::APP_REPO_URL));
            }

            ui.label(
                RichText::new(tf(
                    lang,
                    "footer.credit_license",
                    &[("sha", self.build_meta.git_sha)],
                ))
                .font(Self::font_mono(10.5))
                .color(TEXT_MUTED),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                let (upd_label, upd_col, upd_tip, trigger_check) = match &state.update_status {
                    crate::updater::UpdateInstallStatus::Idle => (
                        t(lang, "footer.check_updates").to_string(),
                        Color32::from_rgb(196, 206, 222),
                        t(lang, "footer.check_updates_tip"),
                        true,
                    ),
                    crate::updater::UpdateInstallStatus::Checking => (
                        t(lang, "footer.checking_updates").to_string(),
                        TEXT_MUTED,
                        t(lang, "updater.checking_body"),
                        false,
                    ),
                    crate::updater::UpdateInstallStatus::UpToDate { checked_at } => (
                        tf(lang, "footer.up_to_date", &[("time", checked_at)]),
                        ACCENT_GREEN,
                        t(lang, "footer.up_to_date_tip"),
                        true,
                    ),
                    crate::updater::UpdateInstallStatus::Available(info) => (
                        tf(lang, "footer.update_avail", &[("ver", &info.version)]),
                        mode_accent,
                        t(lang, "footer.update_avail_tip"),
                        false,
                    ),
                    crate::updater::UpdateInstallStatus::Installing { version, .. } => (
                        tf(lang, "footer.updating", &[("ver", version)]),
                        mode_accent,
                        t(lang, "header.update_pill_tip_installing"),
                        false,
                    ),
                    crate::updater::UpdateInstallStatus::ReadyToRestart { version, .. } => (
                        tf(lang, "footer.restart_to", &[("ver", version)]),
                        ACCENT_GREEN,
                        t(lang, "footer.restart_tip"),
                        false,
                    ),
                    crate::updater::UpdateInstallStatus::Error(_) => (
                        t(lang, "footer.update_failed").to_string(),
                        ACCENT_RED,
                        t(lang, "footer.update_failed_tip"),
                        false,
                    ),
                };

                if Self::render_styled_hyperlink(
                    ui,
                    &upd_label,
                    Self::font_mono(10.5),
                    upd_col,
                    mode_accent,
                    upd_tip,
                ) {
                    self.update_modal_open = true;
                    self.update_action_notice = None;
                    self.changelog_open = false;
                    self.credits_open = false;
                    self.privacy_open = false;
                    if trigger_check {
                        self.handle.send(TrackerCommand::CheckForUpdates);
                    }
                }

                ui.label(
                    RichText::new("·")
                        .font(Self::font_mono(10.5))
                        .color(TEXT_MUTED),
                );

                let auto_on = state.config.auto_check_updates;
                let auto_label = if auto_on {
                    t(lang, "footer.auto_check_on")
                } else {
                    t(lang, "footer.auto_check_off")
                };
                if Self::render_styled_hyperlink(
                    ui,
                    auto_label,
                    Self::font_mono(10.5),
                    if auto_on { mode_accent } else { TEXT_MUTED },
                    mode_accent,
                    t(lang, "footer.auto_check_tip"),
                ) {
                    let next = !auto_on;
                    self.draft_cfg.auto_check_updates = next;
                    if next {
                        self.update_banner_dismissed_ver = None;
                    }
                    self.handle.send(TrackerCommand::SetAutoCheckUpdates(next));
                }
            });
        });
    }

    /// Renders a scrollable modal viewport with egui's built-in scrollbar hidden and paints a
    /// sleek 4px indicator dead-center in the 18px right gutter between the cards and the outer
    /// modal border (`7px` gap on both sides). Invisible when idle, fades in while scrolling,
    /// and smoothly fades out once scrolling stops.
    pub(super) fn render_modal_scroll_area(
        &mut self,
        ui: &mut egui::Ui,
        scroll_id: &'static str,
        max_height: f32,
        add_contents: impl FnOnce(&mut egui::Ui),
    ) {
        let forced_offset = self
            .modal_scroll_anims
            .entry(scroll_id)
            .or_default()
            .drag_target
            .take();

        let mut sa = egui::ScrollArea::vertical()
            .id_salt(scroll_id)
            .min_scrolled_height(max_height)
            .max_height(max_height)
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if let Some(off) = forced_offset {
            sa = sa.vertical_scroll_offset(off);
        }

        let out = sa.show(ui, |ui| {
            add_contents(ui);
            ui.add_space(4.0);
        });
        let viewport_h = out.inner_rect.height();
        let content_h = out.content_size.y;
        let max_scroll = (content_h - viewport_h).max(0.0);

        let anim = self.modal_scroll_anims.entry(scroll_id).or_default();
        if max_scroll <= 4.0 {
            anim.alpha = 0.0;
            anim.dragging = false;
            anim.last_offset = out.state.offset.y;
            anim.initialized = true;
            return;
        }

        let (now, dt, primary_down, interact_pos) = ui.ctx().input(|i| {
            (
                i.time,
                i.stable_dt.clamp(0.001, 0.05),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
            )
        });
        let offset_y = out.state.offset.y.clamp(0.0, max_scroll);
        let scrolled_now = anim.initialized && (offset_y - anim.last_offset).abs() > 0.25;
        anim.initialized = true;
        anim.last_offset = offset_y;

        // Dead-center inside the 18px right margin: inner_rect.right() + 9.0
        // (7px clearance from cards on the left, 7px clearance from outer golden border on the right)
        let track_cx = out.inner_rect.right() + 9.0;
        let track_top = out.inner_rect.top() + 2.0;
        let track_bot = (out.inner_rect.bottom() - 2.0).max(track_top + 28.0);
        let track_h = track_bot - track_top;
        let thumb_h = ((viewport_h / content_h.max(1.0)) * track_h).clamp(28.0, track_h);
        let travel = (track_h - thumb_h).max(1.0);
        let frac = (offset_y / max_scroll).clamp(0.0, 1.0);
        let thumb_top = track_top + frac * travel;
        let thumb_rect = egui::Rect::from_min_max(
            egui::pos2(track_cx - 2.0, thumb_top),
            egui::pos2(track_cx + 2.0, thumb_top + thumb_h),
        );

        let hit_rect = egui::Rect::from_min_max(
            egui::pos2(track_cx - 6.0, track_top),
            egui::pos2(track_cx + 6.0, track_bot),
        );
        let resp = ui.interact(
            hit_rect,
            ui.make_persistent_id((scroll_id, "modal_gutter_sb")),
            egui::Sense::click_and_drag(),
        );
        if resp.drag_started_by(egui::PointerButton::Primary) {
            anim.dragging = true;
            anim.drag_grab_offset_y = interact_pos
                .filter(|p| thumb_rect.expand(4.0).contains(*p))
                .map(|p| p.y - thumb_top)
                .unwrap_or(thumb_h * 0.5);
        }
        if anim.dragging {
            if !primary_down {
                anim.dragging = false;
            } else if let Some(pos) = interact_pos {
                let new_top =
                    (pos.y - anim.drag_grab_offset_y).clamp(track_top, track_bot - thumb_h);
                let new_off = ((new_top - track_top) / travel * max_scroll).clamp(0.0, max_scroll);
                anim.drag_target = Some(new_off);
                anim.last_offset = new_off;
                ui.ctx().request_repaint();
            }
        }

        let active_hover = anim.alpha > 0.05 && resp.hovered();
        if scrolled_now || anim.dragging || active_hover {
            anim.last_active_time = now;
            anim.alpha = (anim.alpha + dt / 0.08).min(1.0);
            if anim.alpha < 1.0 || scrolled_now || anim.dragging {
                ui.ctx().request_repaint();
            }
        } else if anim.alpha > 0.0 {
            let idle = (now - anim.last_active_time).max(0.0) as f32;
            const HOLD_SECS: f32 = 0.18;
            const FADE_SECS: f32 = 0.38;
            if idle <= HOLD_SECS {
                ui.ctx().request_repaint();
            } else {
                let fade_t = ((idle - HOLD_SECS) / FADE_SECS).clamp(0.0, 1.0);
                anim.alpha = (1.0 - fade_t).powi(2);
                if anim.alpha > 0.005 {
                    ui.ctx().request_repaint();
                } else {
                    anim.alpha = 0.0;
                }
            }
        }

        if anim.alpha > 0.005 {
            if active_hover || anim.dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let paint_clip = ui.clip_rect().expand2(Vec2::new(20.0, 0.0));
            let p = ui.painter().with_clip_rect(paint_clip);
            let (r, g, b, max_a) = if anim.dragging {
                (228, 184, 102, 235.0)
            } else if active_hover {
                (212, 169, 91, 210.0)
            } else {
                (164, 176, 196, 185.0)
            };
            let col = Color32::from_rgba_unmultiplied(r, g, b, (max_a * anim.alpha).round() as u8);
            p.rect_filled(thumb_rect, CornerRadius::same(2), col);
        }
    }

    /// Shared modal backdrop + centered obsidian-gold frame shell (Escape or outside click dismisses).
    fn render_modal_shell(
        ctx: &egui::Context,
        id_prefix: &str,
        modal_w: f32,
        default_h: Option<f32>,
        inner_margin: Margin,
        open: &mut bool,
        content: impl FnOnce(&mut egui::Ui, &mut bool),
    ) {
        let screen = ctx.screen_rect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            *open = false;
            return;
        }
        egui::Area::new(egui::Id::new(format!("{id_prefix}_backdrop")))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (bg_rect, bg_resp) =
                    ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(
                    bg_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 8, 13, 182),
                );
                if bg_resp.clicked() {
                    *open = false;
                }
            });

        let mut area = egui::Area::new(egui::Id::new(format!("{id_prefix}_window")))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO);
        if let Some(h) = default_h {
            area = area.default_size(Vec2::new(modal_w, h));
        }
        let mut close_clicked = false;
        area.show(ctx, |ui| {
            egui::Frame::new()
                .fill(BG_CANVAS)
                .corner_radius(CornerRadius::same(5))
                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                .inner_margin(inner_margin)
                .show(ui, |ui| {
                    ui.set_min_width(modal_w);
                    ui.set_max_width(modal_w);
                    content(ui, &mut close_clicked);
                });
        });
        if close_clicked {
            *open = false;
        }
    }

    fn render_modal_close_button(ui: &mut egui::Ui, lang: AppLanguage) -> bool {
        ui.add(
            egui::Button::new(
                RichText::new(t(lang, "common.close"))
                    .font(Self::font_semibold(11.0))
                    .color(TEXT_PRIMARY),
            )
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .min_size(Vec2::new(58.0, 24.0)),
        )
        .clicked()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tabbed_modal_header<T: Copy + PartialEq>(
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        lang: AppLanguage,
        modal_w: f32,
        tabs: &[(T, &str)],
        active_tab: &mut T,
        lip_from: &mut Option<(f32, f32)>,
        last_bounds: &mut Option<(f32, f32)>,
        anim_start: &mut Instant,
        close_clicked: &mut bool,
        right_extra: impl FnOnce(&mut egui::Ui),
    ) {
        let mut clicked_tab: Option<T> = None;
        let strip_inner_w = modal_w - 32.0;
        egui::Frame::new()
            .fill(BG_RAIL)
            .corner_radius(CornerRadius {
                nw: 5,
                ne: 5,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin {
                left: 16,
                right: 16,
                top: 8,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.set_min_width(strip_inner_w);
                ui.set_max_width(strip_inner_w);
                let strip_inner = ui.max_rect();
                let tab_h = 34.0;
                let mut tab_slots: Vec<(T, &str, egui::Rect, egui::Response)> =
                    Vec::with_capacity(tabs.len());

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for &(tab, label) in tabs {
                        let active = *active_tab == tab;
                        let font = if active {
                            Self::font_semibold(12.5)
                        } else {
                            FontId::proportional(12.5)
                        };
                        let galley = ui
                            .painter()
                            .layout_no_wrap(label.to_string(), font, TEXT_PRIMARY);
                        let tab_w = (galley.size().x + 28.0).max(112.0);
                        let (slot, resp) =
                            ui.allocate_exact_size(Vec2::new(tab_w, tab_h), egui::Sense::click());
                        if resp.hovered() && !active {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            clicked_tab = Some(tab);
                        }
                        tab_slots.push((tab, label, slot, resp));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.set_height(tab_h - 4.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if Self::render_modal_close_button(ui, lang) {
                            *close_clicked = true;
                        }
                        right_extra(ui);
                    });
                });

                let shelf_y = tab_slots
                    .first()
                    .map(|(_, _, r, _)| r.bottom())
                    .unwrap_or(strip_inner.bottom());
                let slot_top = tab_slots
                    .first()
                    .map(|(_, _, r, _)| r.top())
                    .unwrap_or(strip_inner.top());
                let mut active_bounds: Option<(f32, f32, f32)> = None;

                for &(tab, label, slot, ref resp) in &tab_slots {
                    let active = *active_tab == tab;
                    let bounds = paint_folder_tab_cap_accent(
                        ui,
                        label,
                        slot.left(),
                        slot.width(),
                        slot_top,
                        shelf_y,
                        active,
                        resp.hovered(),
                        false,
                        ACCENT_GOLD,
                    );
                    if active {
                        active_bounds = Some(bounds);
                    }
                }

                let left_edge = strip_inner.left() - 16.0;
                let right_edge = left_edge + modal_w;
                if let Some((al, ar, at)) = active_bounds {
                    if paint_folder_shelf_hairline_and_lip_accent(
                        ui.painter(),
                        left_edge,
                        right_edge,
                        shelf_y,
                        (al, ar, at),
                        *lip_from,
                        *anim_start,
                        false,
                        ACCENT_GOLD,
                    ) {
                        ctx.request_repaint();
                    }
                    *last_bounds = Some((al, ar));
                }
            });

        if let Some(next) = clicked_tab {
            if *active_tab != next {
                *lip_from = *last_bounds;
                *active_tab = next;
                *anim_start = Instant::now();
            }
        }
    }

    fn render_gold_bullet_list(ui: &mut egui::Ui, items: &[&str], gap_after: f32) {
        for item in items {
            ui.horizontal_top(|ui| {
                ui.label(
                    RichText::new("•")
                        .font(Self::font_semibold(11.5))
                        .color(ACCENT_GOLD),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(*item)
                            .font(FontId::proportional(11.5))
                            .color(TEXT_SECONDARY),
                    )
                    .wrap(),
                );
            });
            ui.add_space(gap_after);
        }
    }

    pub(super) fn render_changelog_modal(&mut self, ctx: &egui::Context) {
        let lang = self.handle.state.lock().config.language;
        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 64.0).clamp(560.0, 760.0);
        let modal_max_h = (screen.height() - 48.0).clamp(320.0, 780.0);
        let mut open = self.changelog_open;
        Self::render_modal_shell(
            ctx,
            "changelog_modal",
            modal_w,
            Some(modal_max_h),
            Margin::ZERO,
            &mut open,
            |ui, close_clicked| {
                ui.spacing_mut().item_spacing.y = 0.0;
                Self::render_tabbed_modal_header(
                    ctx,
                    ui,
                    lang,
                    modal_w,
                    &[
                        (ChangelogTab::Changelog, ChangelogTab::Changelog.label(lang)),
                        (
                            ChangelogTab::TechnicalReview,
                            ChangelogTab::TechnicalReview.label(lang),
                        ),
                    ],
                    &mut self.changelog_tab,
                    &mut self.changelog_tab_lip_from,
                    &mut self.changelog_tab_last_bounds,
                    &mut self.changelog_tab_anim_start,
                    close_clicked,
                    |ui| {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!(
                                "{} v{}",
                                crate::app_info::APP_NAME,
                                crate::app_info::APP_VERSION
                            ))
                            .font(Self::font_mono(11.0))
                            .color(TEXT_MUTED),
                        );
                    },
                );

                // Tab Content Body (symmetric 18px margins + gutter auto-fade scrollbar)
                let body_w = modal_w - 36.0;
                let is_tech = self.changelog_tab == ChangelogTab::TechnicalReview;
                let scroll_id = if is_tech {
                    "changelog_tech_modal_scroll"
                } else {
                    "changelog_modal_scroll"
                };

                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 5,
                        se: 5,
                    })
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_min_width(body_w);
                        ui.set_max_width(body_w);

                        self.render_modal_scroll_area(ui, scroll_id, modal_max_h - 80.0, |ui| {
                            let card_inner_w = (body_w - 24.0).max(240.0);
                            for (idx, rel) in crate::app_info::CHANGELOG.iter().enumerate() {
                                if idx > 0 {
                                    ui.add_space(10.0);
                                }
                                egui::Frame::new()
                                    .fill(BG_CARD)
                                    .corner_radius(CornerRadius::same(4))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if idx == 0 {
                                            ACCENT_GOLD_DIM
                                        } else {
                                            BORDER_SUBTLE
                                        },
                                    ))
                                    .inner_margin(Margin::same(11))
                                    .show(ui, |ui| {
                                        ui.set_min_width(card_inner_w);
                                        ui.set_max_width(card_inner_w);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("v{}", rel.version))
                                                    .font(Self::font_mono_bold(12.0))
                                                    .color(ACCENT_GOLD),
                                            );
                                            ui.label(
                                                RichText::new(rel.title)
                                                    .font(Self::font_semibold(12.0))
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(rel.date)
                                                            .font(Self::font_mono(10.5))
                                                            .color(TEXT_MUTED),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        let bullets = if is_tech {
                                            rel.technical_review
                                        } else {
                                            rel.changes
                                        };
                                        Self::render_gold_bullet_list(ui, bullets, 3.0);
                                    });
                            }
                        });
                    });
            },
        );
        self.changelog_open = open;
    }

    pub(super) fn render_credits_modal(&mut self, ctx: &egui::Context) {
        let lang = self.handle.state.lock().config.language;
        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 64.0).clamp(520.0, 760.0);
        let mut open = self.credits_open;
        Self::render_modal_shell(
            ctx,
            "credits_modal",
            modal_w,
            None,
            Margin::same(18),
            &mut open,
            |ui, close_clicked| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "modals.credits_title"))
                            .font(Self::font_semibold(13.0))
                            .color(ACCENT_GOLD),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if Self::render_modal_close_button(ui, lang) {
                            *close_clicked = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                let card_w_12 = (modal_w - 26.0).max(240.0);
                let card_w = (modal_w - 24.0).max(240.0);

                // Author & Repository card
                egui::Frame::new()
                    .fill(BG_CARD)
                    .corner_radius(CornerRadius::same(4))
                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w_12);
                        ui.set_max_width(card_w_12);
                        ui.horizontal(|ui| {
                            ui.label(
                                        RichText::new(format!(
                                            "{} v{}",
                                            crate::app_info::APP_NAME,
                                            crate::app_info::APP_VERSION
                                        ))
                                        .font(Self::font_semibold(12.5))
                                        .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "modals.credits_by_license",
                                            &[
                                                ("author", crate::app_info::APP_DEVELOPER),
                                                ("license", crate::app_info::APP_LICENSE),
                                            ],
                                        ))
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_SECONDARY),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let repo_display = crate::app_info::APP_REPO_URL
                                                .trim_start_matches("https://")
                                                .trim_start_matches("http://");
                                            let open_repo_tip = tf(
                                                lang,
                                                "footer.open_url",
                                                &[("url", crate::app_info::APP_REPO_URL)],
                                            );
                                            if Self::render_hyperlink_text(
                                                ui,
                                                repo_display,
                                                &open_repo_tip,
                                            ) {
                                                ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                    crate::app_info::APP_REPO_URL,
                                                ));
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(t(lang, "modals.credits_sources_hdr"))
                                .font(Self::font_semibold(10.5))
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);

                        egui::ScrollArea::vertical()
                            .id_salt("credits_modal_scroll")
                            .max_height((screen.height() - 255.0).max(240.0))
                            .show(ui, |ui| {
                                for entry in crate::app_info::CREDITS {
                                    egui::Frame::new()
                                        .fill(BG_CARD)
                                        .corner_radius(CornerRadius::same(4))
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .inner_margin(Margin::symmetric(11, 8))
                                        .show(ui, |ui| {
                                            ui.set_min_width(card_w);
                                            ui.set_max_width(card_w);
                                            ui.horizontal(|ui| {
                                                let open_tip = tf(
                                                    lang,
                                                    "footer.open_url",
                                                    &[("url", entry.url)],
                                                );
                                                if Self::render_styled_hyperlink(
                                                    ui,
                                                    entry.project,
                                                    Self::font_semibold(12.0),
                                                    ACCENT_GOLD,
                                                    Color32::from_rgb(245, 208, 128),
                                                    &open_tip,
                                                ) {
                                                    ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                        entry.url,
                                                    ));
                                                }
                                                ui.label(
                                                    RichText::new(tf(
                                                        lang,
                                                        "modals.credits_by",
                                                        &[("author", entry.author)],
                                                    ))
                                                    .font(FontId::proportional(11.5))
                                                    .color(TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let host = entry
                                                            .url
                                                            .trim_start_matches("https://")
                                                            .trim_start_matches("http://")
                                                            .trim_start_matches("www.")
                                                            .split('/')
                                                            .next()
                                                            .unwrap_or(entry.url);
                                                        if Self::render_hyperlink_text(
                                                            ui, host, &open_tip,
                                                        ) {
                                                            ui.ctx().open_url(
                                                                egui::OpenUrl::new_tab(entry.url),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(2.0);
                                            let role_txt =
                                                crate::i18n::credit_role_for_project(lang, entry.project);
                                            let role_final = if role_txt.is_empty() {
                                                entry.role
                                            } else {
                                                role_txt
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(role_final)
                                                        .font(FontId::proportional(11.0))
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .wrap(),
                                            );
                                        });
                                    ui.add_space(5.0);
                                }
                            });

                        ui.add_space(4.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(17, 20, 28))
                            .corner_radius(CornerRadius::same(4))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(Margin::symmetric(11, 9))
                            .show(ui, |ui| {
                                ui.set_min_width(card_w);
                                ui.set_max_width(card_w);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t(lang, "modals.credits_author_note"))
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(5.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t(lang, "modals.credits_fair_use"))
                                            .font(FontId::proportional(10.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
            },
        );
        self.credits_open = open;
    }

    pub(super) fn render_privacy_modal(&mut self, ctx: &egui::Context) {
        let lang = self.handle.state.lock().config.language;
        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 64.0).clamp(560.0, 760.0);
        let modal_max_h = (screen.height() - 40.0).clamp(320.0, 810.0);
        let mut open = self.privacy_open;
        Self::render_modal_shell(
            ctx,
            "privacy_modal",
            modal_w,
            Some(modal_max_h),
            Margin::ZERO,
            &mut open,
            |ui, close_clicked| {
                ui.spacing_mut().item_spacing.y = 0.0;
                Self::render_tabbed_modal_header(
                    ctx,
                    ui,
                    lang,
                    modal_w,
                    &[
                        (PolicyTab::Privacy, PolicyTab::Privacy.label(lang)),
                        (PolicyTab::CodeSigning, PolicyTab::CodeSigning.label(lang)),
                    ],
                    &mut self.policy_tab,
                    &mut self.policy_tab_lip_from,
                    &mut self.policy_tab_last_bounds,
                    &mut self.policy_tab_anim_start,
                    close_clicked,
                    |ui| {
                        ui.add_space(6.0);
                        let cs_tip = tf(
                            lang,
                            "footer.open_url",
                            &[("url", crate::app_info::APP_CODE_SIGNING_URL)],
                        );
                        if Self::render_hyperlink_text(ui, "CODE_SIGNING.md", &cs_tip) {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                crate::app_info::APP_CODE_SIGNING_URL,
                            ));
                        }
                        ui.label(
                            RichText::new("·")
                                .font(Self::font_mono(10.5))
                                .color(TEXT_MUTED),
                        );
                        let pr_tip = tf(
                            lang,
                            "footer.open_url",
                            &[("url", crate::app_info::APP_PRIVACY_URL)],
                        );
                        if Self::render_hyperlink_text(ui, "PRIVACY.md", &pr_tip) {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                crate::app_info::APP_PRIVACY_URL,
                            ));
                        }
                    },
                );

                // Tab Content Area (exact `modal_w`, symmetric 18px margins, gutter auto-fade scrollbar)
                let body_w = modal_w - 36.0;
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 5,
                        se: 5,
                    })
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_min_width(body_w);
                        ui.set_max_width(body_w);
                        let (scroll_id, sum_title, sum_badge, sum_body, sections) =
                            match self.policy_tab {
                                PolicyTab::Privacy => (
                                    "privacy_modal_scroll",
                                    t(lang, "policy.privacy.title"),
                                    tf(
                                        lang,
                                        "policy.privacy.effective",
                                        &[("date", crate::app_info::PRIVACY_EFFECTIVE_DATE)],
                                    ),
                                    t(lang, "policy.privacy.summary"),
                                    crate::i18n::privacy_policy_sections(lang),
                                ),
                                PolicyTab::CodeSigning => (
                                    "code_signing_modal_scroll",
                                    t(lang, "policy.signing.title"),
                                    t(lang, "policy.signing.badge").to_string(),
                                    t(lang, "policy.signing.summary"),
                                    crate::i18n::code_signing_sections(lang),
                                ),
                            };

                        self.render_modal_scroll_area(ui, scroll_id, modal_max_h - 80.0, |ui| {
                            let sum_inner_w = (body_w - 26.0).max(240.0);
                            let sec_inner_w = (body_w - 24.0).max(240.0);

                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(sum_inner_w);
                                    ui.set_max_width(sum_inner_w);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(sum_title)
                                                .font(Self::font_semibold(11.5))
                                                .color(ACCENT_GOLD),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(sum_badge)
                                                        .font(Self::font_mono(10.5))
                                                        .color(TEXT_MUTED),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(5.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(sum_body)
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                });

                            for (heading, bullets) in &sections {
                                ui.add_space(8.0);
                                egui::Frame::new()
                                    .fill(BG_CARD)
                                    .corner_radius(CornerRadius::same(4))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .inner_margin(Margin::same(11))
                                    .show(ui, |ui| {
                                        ui.set_min_width(sec_inner_w);
                                        ui.set_max_width(sec_inner_w);
                                        ui.label(
                                            RichText::new(*heading)
                                                .font(Self::font_semibold(12.0))
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.add_space(5.0);
                                        Self::render_gold_bullet_list(ui, bullets, 2.0);
                                    });
                            }
                        });
                    });
            },
        );
        self.privacy_open = open;
    }

    pub(super) fn render_update_modal(&mut self, ctx: &egui::Context, state: &TrackerState) {
        let lang = state.config.language;
        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 80.0).clamp(480.0, 620.0);
        let modal_max_h = (screen.height() - 100.0).clamp(320.0, 560.0);
        let accent = self.active_mode_accent();
        let mut open = self.update_modal_open;

        Self::render_modal_shell(
            ctx,
            "app_update_modal",
            modal_w,
            Some(modal_max_h),
            Margin::same(18),
            &mut open,
            |ui, close_clicked| {
                let body_w = modal_w - 36.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "updater.title"))
                            .font(Self::font_semibold(12.0))
                            .color(accent),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "updater.installed",
                            &[("ver", crate::app_info::APP_VERSION)],
                        ))
                        .font(Self::font_mono(10.5))
                        .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if Self::render_modal_close_button(ui, lang) {
                            *close_clicked = true;
                        }
                    });
                });

                ui.add_space(10.0);

                let copied_recent = self
                    .update_copied_at
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                if copied_recent {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }

                let inner_card_w = (body_w - 26.0).max(240.0);
                let mut send_cmd: Option<TrackerCommand> = None;
                let mut copied_now = false;
                let mut next_notice: Option<Option<(String, bool)>> = None;
                let existing_notice = self.update_action_notice.clone();

                self.render_modal_scroll_area(ui, "app_update_modal_scroll", modal_max_h - 110.0, |ui| {
                    match &state.update_status {
                        crate::updater::UpdateInstallStatus::Idle => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(t(lang, "updater.idle_body"))
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(10.0);
                                    let btn = egui::Button::new(
                                        RichText::new(t(lang, "footer.check_updates"))
                                            .font(Self::font_semibold(11.5))
                                            .color(accent),
                                    )
                                    .fill(BG_CARD_ALT)
                                    .stroke(Stroke::new(1.0_f32, accent))
                                    .min_size(Vec2::new(136.0, 28.0));
                                    if ui.add(btn).clicked() {
                                        send_cmd = Some(TrackerCommand::CheckForUpdates);
                                    }
                                });
                        }
                        crate::updater::UpdateInstallStatus::Checking => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(t(lang, "updater.checking_body"))
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_SECONDARY),
                                        );
                                    });
                                });
                        }
                        crate::updater::UpdateInstallStatus::UpToDate { checked_at } => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "updater.up_to_date_body",
                                            &[
                                                ("ver", crate::app_info::APP_VERSION),
                                                ("time", checked_at),
                                            ],
                                        ))
                                        .font(Self::font_semibold(11.5))
                                        .color(ACCENT_GREEN),
                                    );
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "updater.check_again"))
                                                    .min_size(Vec2::new(98.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            send_cmd = Some(TrackerCommand::CheckForUpdates);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "updater.open_releases"))
                                                    .min_size(Vec2::new(128.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            ctx.open_url(egui::OpenUrl::new_tab(
                                                crate::updater::GITHUB_RELEASES_PAGE_URL,
                                            ));
                                        }
                                    });
                                });
                        }
                        crate::updater::UpdateInstallStatus::Available(info) => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, accent))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "updater.avail_header",
                                                &[("ver", &info.version)],
                                            ))
                                            .font(Self::font_semibold(12.0))
                                            .color(accent),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let pub_date = info
                                                    .published_at
                                                    .get(..10)
                                                    .unwrap_or(&info.published_at);
                                                if !pub_date.is_empty() {
                                                    ui.label(
                                                        RichText::new(pub_date)
                                                            .font(Self::font_mono(10.5))
                                                            .color(TEXT_MUTED),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    if !info.title.is_empty() {
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(&info.title)
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_PRIMARY),
                                        );
                                    }

                                    if !info.highlights.is_empty() {
                                        ui.add_space(8.0);
                                        let refs: Vec<&str> =
                                            info.highlights.iter().map(String::as_str).collect();
                                        Self::render_gold_bullet_list(ui, &refs, 2.0);
                                    }

                                    if let Some(sha) = info.platform_archive_sha256() {
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(t(lang, "updater.archive_sha"))
                                                    .font(Self::font_semibold(9.5))
                                                    .color(TEXT_MUTED),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if Self::render_hyperlink_text(
                                                        ui,
                                                        if copied_recent {
                                                            t(lang, "common.copied")
                                                        } else {
                                                            t(lang, "updater.copy_sha")
                                                        },
                                                        t(lang, "updater.copy_sha_tip"),
                                                    ) {
                                                        ctx.copy_text(sha.to_string());
                                                        copied_now = true;
                                                    }
                                                    if !info.checksums_url.is_empty() {
                                                        ui.label(
                                                            RichText::new("·")
                                                                .font(Self::font_mono(10.5))
                                                                .color(TEXT_MUTED),
                                                        );
                                                        if Self::render_hyperlink_text(
                                                            ui,
                                                            "SHA256SUMS.txt",
                                                            t(lang, "updater.open_sums_tip"),
                                                        ) {
                                                            ctx.open_url(egui::OpenUrl::new_tab(
                                                                &info.checksums_url,
                                                            ));
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(2.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(sha)
                                                    .font(Self::font_mono(10.0))
                                                    .color(TEXT_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    }

                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.add_space(8.0);

                                    #[cfg(target_os = "linux")]
                                    {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(t(lang, "updater.linux_note"))
                                                    .font(FontId::proportional(11.0))
                                                    .color(TEXT_MUTED),
                                            )
                                            .wrap(),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                            let can_atomic = info.linux_sha256.is_some()
                                                && !info.linux_url.is_empty();
                                            let install_btn = egui::Button::new(
                                                RichText::new(t(lang, "updater.install_atomic"))
                                                    .font(Self::font_semibold(11.5))
                                                    .color(if can_atomic {
                                                        Color32::from_rgb(16, 18, 24)
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .fill(if can_atomic { accent } else { BG_CARD_ALT })
                                            .stroke(Stroke::new(1.0_f32, accent))
                                            .min_size(Vec2::new(158.0, 28.0));
                                            if ui.add_enabled(can_atomic, install_btn).clicked() {
                                                next_notice = Some(None);
                                                send_cmd = Some(
                                                    TrackerCommand::InstallLinuxUpdate(
                                                        info.clone(),
                                                    ),
                                                );
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(t(
                                                        lang,
                                                        "updater.download_browser",
                                                    ))
                                                    .min_size(Vec2::new(134.0, 28.0)),
                                                )
                                                .clicked()
                                            {
                                                ctx.open_url(egui::OpenUrl::new_tab(
                                                    info.platform_download_url(),
                                                ));
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(t(
                                                        lang,
                                                        "updater.open_folder",
                                                    ))
                                                    .min_size(Vec2::new(114.0, 28.0)),
                                                )
                                                .clicked()
                                            {
                                                match crate::updater::open_app_install_folder() {
                                                    Ok(()) => {
                                                        next_notice = Some(Some((
                                                            t(lang, "updater.opened_folder")
                                                                .to_string(),
                                                            false,
                                                        )));
                                                    }
                                                    Err(err) => {
                                                        next_notice =
                                                            Some(Some((format!("{err:#}"), true)));
                                                    }
                                                }
                                            }
                                        });
                                    }

                                    #[cfg(not(target_os = "linux"))]
                                    {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(t(lang, "updater.windows_note"))
                                                    .font(FontId::proportional(11.0))
                                                    .color(TEXT_MUTED),
                                            )
                                            .wrap(),
                                        );
                                        ui.add_space(8.0);
                                        egui::Frame::new()
                                            .fill(BG_INPUT)
                                            .corner_radius(CornerRadius::same(3))
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            crate::updater::WINGET_UPGRADE_CMD,
                                                        )
                                                        .font(Self::font_mono(11.0))
                                                        .color(TEXT_PRIMARY),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui
                                                                .small_button(if copied_recent {
                                                                    t(lang, "common.copied")
                                                                } else {
                                                                    t(lang, "updater.copy_cmd")
                                                                })
                                                                .clicked()
                                                            {
                                                                ctx.copy_text(
                                                                    crate::updater::WINGET_UPGRADE_CMD
                                                                        .to_string(),
                                                                );
                                                                copied_now = true;
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                            let dl_btn = egui::Button::new(
                                                RichText::new(tf(
                                                    lang,
                                                    "updater.download_ver_browser",
                                                    &[("ver", &info.version)],
                                                ))
                                                .font(Self::font_semibold(11.5))
                                                .color(Color32::from_rgb(16, 18, 24)),
                                            )
                                            .fill(accent)
                                            .stroke(Stroke::new(1.0_f32, accent))
                                            .min_size(Vec2::new(158.0, 28.0));
                                            if ui.add(dl_btn).clicked() {
                                                ctx.open_url(egui::OpenUrl::new_tab(
                                                    info.platform_download_url(),
                                                ));
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(t(
                                                        lang,
                                                        "updater.open_folder",
                                                    ))
                                                    .min_size(Vec2::new(114.0, 28.0)),
                                                )
                                                .clicked()
                                            {
                                                match crate::updater::open_app_install_folder() {
                                                    Ok(()) => {
                                                        next_notice = Some(Some((
                                                            t(lang, "updater.opened_folder")
                                                                .to_string(),
                                                            false,
                                                        )));
                                                    }
                                                    Err(err) => {
                                                        next_notice =
                                                            Some(Some((format!("{err:#}"), true)));
                                                    }
                                                }
                                            }
                                            if ui
                                                .add(
                                                    egui::Button::new(t(lang, "updater.close_app"))
                                                        .min_size(Vec2::new(84.0, 28.0)),
                                                )
                                                .on_hover_text(t(lang, "updater.close_app_tip"))
                                                .clicked()
                                            {
                                                ctx.send_viewport_cmd(
                                                    egui::ViewportCommand::Close,
                                                );
                                            }
                                        });
                                    }
                                });
                        }
                        crate::updater::UpdateInstallStatus::Installing { version, stage } => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, accent))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "updater.installing_hdr",
                                                &[("ver", version)],
                                            ))
                                            .font(Self::font_semibold(11.5))
                                            .color(accent),
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(stage)
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_SECONDARY),
                                    );
                                });
                        }
                        crate::updater::UpdateInstallStatus::ReadyToRestart {
                            version,
                            exe_path,
                        } => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "updater.ready_hdr",
                                            &[("ver", version)],
                                        ))
                                        .font(Self::font_semibold(12.0))
                                        .color(ACCENT_GREEN),
                                    );
                                    ui.add_space(4.0);
                                    let p_str = exe_path.display().to_string();
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(tf(
                                                lang,
                                                "updater.ready_path",
                                                &[("path", &p_str)],
                                            ))
                                            .font(Self::font_mono(10.0))
                                            .color(TEXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        #[cfg(target_os = "linux")]
                                        {
                                            let restart_btn = egui::Button::new(
                                                RichText::new(t(lang, "updater.restart_now"))
                                                    .font(Self::font_semibold(11.5))
                                                    .color(Color32::from_rgb(16, 18, 24)),
                                            )
                                            .fill(ACCENT_GREEN)
                                            .stroke(Stroke::new(1.0_f32, ACCENT_GREEN))
                                            .min_size(Vec2::new(112.0, 28.0));
                                            if ui.add(restart_btn).clicked() {
                                                match crate::updater::restart_current_executable(
                                                    exe_path,
                                                ) {
                                                    Ok(()) => {
                                                        ctx.send_viewport_cmd(
                                                            egui::ViewportCommand::Close,
                                                        );
                                                    }
                                                    Err(err) => {
                                                        next_notice =
                                                            Some(Some((format!("{err:#}"), true)));
                                                    }
                                                }
                                            }
                                            ui.add_space(6.0);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "common.later"))
                                                    .min_size(Vec2::new(72.0, 28.0)),
                                            )
                                            .clicked()
                                        {
                                            *close_clicked = true;
                                        }
                                    });
                                });
                        }
                        crate::updater::UpdateInstallStatus::Error(err) => {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .corner_radius(CornerRadius::same(4))
                                .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_card_w);
                                    ui.set_max_width(inner_card_w);
                                    ui.label(
                                        RichText::new(t(lang, "updater.error_hdr"))
                                            .font(Self::font_semibold(11.5))
                                            .color(ACCENT_RED),
                                    );
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(err)
                                                .font(FontId::proportional(11.0))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                    ui.add_space(10.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "updater.retry_check"))
                                                    .min_size(Vec2::new(96.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            next_notice = Some(None);
                                            send_cmd = Some(TrackerCommand::CheckForUpdates);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "updater.open_releases"))
                                                    .min_size(Vec2::new(128.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            ctx.open_url(egui::OpenUrl::new_tab(
                                                crate::updater::GITHUB_RELEASES_PAGE_URL,
                                            ));
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "updater.open_folder"))
                                                    .min_size(Vec2::new(112.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            let _ = crate::updater::open_app_install_folder();
                                        }
                                    });
                                });
                        }
                    }

                    if let Some((msg, is_err)) = &existing_notice {
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(msg)
                                    .font(FontId::proportional(11.0))
                                    .color(if *is_err { ACCENT_RED } else { ACCENT_GREEN }),
                            )
                            .wrap(),
                        );
                    }
                });

                if copied_now {
                    self.update_copied_at = Some(Instant::now());
                }
                if let Some(updated_notice) = next_notice {
                    self.update_action_notice = updated_notice;
                }
                if let Some(cmd) = send_cmd {
                    self.handle.send(cmd);
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let mut auto_chk = state.config.auto_check_updates;
                    if ui
                        .checkbox(
                            &mut auto_chk,
                            RichText::new(t(lang, "updater.startup_checkbox"))
                                .font(FontId::proportional(11.0))
                                .color(TEXT_SECONDARY),
                        )
                        .changed()
                    {
                        self.draft_cfg.auto_check_updates = auto_chk;
                        if auto_chk {
                            self.update_banner_dismissed_ver = None;
                        }
                        self.handle
                            .send(TrackerCommand::SetAutoCheckUpdates(auto_chk));
                    }
                });
            },
        );
        if self.update_modal_open && !open {
            if let crate::updater::UpdateInstallStatus::Available(info) = &state.update_status {
                self.update_banner_dismissed_ver = Some(info.version.clone());
            }
        }
        self.update_modal_open = open;
    }

    fn top_right_update_notice(
        &self,
        lang: AppLanguage,
        state: &TrackerState,
        accent: Color32,
    ) -> Option<(String, Color32)> {
        match &state.update_status {
            crate::updater::UpdateInstallStatus::ReadyToRestart { version, .. } => Some((
                tf(lang, "status.update_ready", &[("ver", version)]),
                ACCENT_GREEN,
            )),
            crate::updater::UpdateInstallStatus::Available(info)
                if state.config.auto_check_updates
                    && self.update_banner_dismissed_ver.as_deref()
                        != Some(info.version.as_str()) =>
            {
                Some((
                    tf(lang, "status.update_available", &[("ver", &info.version)]),
                    accent,
                ))
            }
            _ => None,
        }
    }

}
