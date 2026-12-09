//! Stash Valuation tab, tracked tab filter sidebar, and virtualized item table.

use super::*;

impl PoeWealthApp {
    pub(super) fn render_inventory(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let div_rate = state.divine_chaos();
        let avail_w = (ui.available_width() - 2.0).max(320.0);
        let avail_h = ui.available_height().max(320.0);

        let playable_tabs: Vec<&crate::poe_api::StashTabMeta> = state
            .stash_tabs
            .iter()
            .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
            .collect();

        let items_key = (
            state.items_gen,
            state.items.len(),
            std::sync::Arc::as_ptr(&state.items) as usize,
        );
        if self.stash_cat_items_key != items_key {
            let mut names: Vec<String> = state
                .items
                .iter()
                .map(|r| r.category.clone())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            names.sort();
            self.stash_cat_names = names;
            self.stash_cat_items_key = items_key;
        }

        let gap = 14.0;
        let left_w = 248.0_f32.min((avail_w * 0.34).floor()).max(210.0);
        let right_w = (avail_w - left_w - gap).floor().max(300.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left panel: WealthyExile-style colored Tracked Tabs list with live checkboxes.
            // Checked tabs are the EXACT tabs queried from GGG on Sync Stash / Snapshots & valued!
            let checked_set: HashSet<&str> = state
                .config
                .tracked_tab_ids
                .iter()
                .map(String::as_str)
                .collect();
            let checked_count = playable_tabs
                .iter()
                .filter(|t| checked_set.contains(t.id.as_str()))
                .count();
            let has_any_cached_items = state.tab_item_counts.values().any(|&c| c > 0);
            column_card(ui, left_w, avail_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Queried tabs ({}/{})",
                            checked_count,
                            playable_tabs.len()
                        ))
                        .font(Self::font_semibold(11.5))
                        .color(TEXT_PRIMARY),
                    );
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui
                        .small_button("All")
                        .on_hover_text("Check all stash tabs for syncing")
                        .clicked()
                    {
                        let all_ids: Vec<String> =
                            playable_tabs.iter().map(|t| t.id.clone()).collect();
                        self.draft_cfg.tracked_tab_ids = all_ids.clone();
                        self.handle
                            .send(TrackerCommand::UpdateTrackedTabs(all_ids));
                    }
                    if has_any_cached_items
                        && ui
                            .small_button("Non-empty")
                            .on_hover_text(
                                "Check only tabs with cached items (skips empty tabs to save GGG API quota)",
                            )
                            .clicked()
                    {
                        let non_empty: Vec<String> = playable_tabs
                            .iter()
                            .filter(|t| {
                                state.tab_item_counts.get(&t.id).copied().unwrap_or(0) > 0
                            })
                            .map(|t| t.id.clone())
                            .collect();
                        self.draft_cfg.tracked_tab_ids = non_empty.clone();
                        self.handle
                            .send(TrackerCommand::UpdateTrackedTabs(non_empty));
                        self.filter_tab_id = None;
                    }
                    if ui
                        .small_button("None")
                        .on_hover_text("Uncheck all stash tabs")
                        .clicked()
                    {
                        self.draft_cfg.tracked_tab_ids.clear();
                        self.handle
                            .send(TrackerCommand::UpdateTrackedTabs(Vec::new()));
                        self.filter_tab_id = None;
                    }
                });
                ui.add_space(6.0);

                if playable_tabs.is_empty() {
                    let msg = if state.busy_message.is_some() && state.is_account_bound() {
                        "Loading stash tabs from Path of Exile..."
                    } else if !state.is_account_bound() {
                        "Sign in with Path of Exile in Settings to load your stash tabs."
                    } else {
                        "No stash tabs loaded yet. Click Load Stash Tabs in Settings."
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(msg)
                                .font(FontId::proportional(11.5))
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                } else {
                    if let Some(ref tid) = self.filter_tab_id {
                        if !playable_tabs.iter().any(|t| &t.id == tid) {
                            self.filter_tab_id = None;
                        }
                    }
                    self.inv_dissolve.sync_key(
                        self.filter_tab_id
                            .clone()
                            .unwrap_or_else(|| "All".to_string()),
                    );
                    let inv_sel_blend = self.inv_dissolve.selection_blend(ui.ctx());
                    let tabs_offset = self
                        .scroll_feels
                        .entry("tracked_tabs")
                        .or_default()
                        .begin(ui.ctx(), ui.layer_id());
                    let list_h = (avail_h - 82.0).max(150.0);
                    let mut sa = egui::ScrollArea::vertical()
                        .id_salt("we_tracked_tabs_scroll")
                        .auto_shrink([false, false])
                        .max_height(list_h);
                    if let Some(off) = tabs_offset {
                        sa = sa.vertical_scroll_offset(off);
                    }
                    let strip_h = 25.0;
                    let tabs_out = ui
                        .scope(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            sa.show_rows(ui, strip_h, playable_tabs.len(), |ui, row_range| {
                                let row_w = (ui.available_width() - 2.0).max(110.0);
                                let strip_w = (row_w - 26.0).max(86.0);

                                for tab in &playable_tabs[row_range] {
                            let is_checked = checked_set.contains(tab.id.as_str());
                            let is_focused = self.filter_tab_id.as_deref() == Some(tab.id.as_str());
                            let is_substash_tab = matches!(
                                tab.tab_type.as_str(),
                                "MapStash" | "UniqueStash"
                            );
                            let cached_cnt =
                                state.tab_item_counts.get(&tab.id).copied().unwrap_or(0);

                            let (r, g, b) = tab
                                .colour
                                .as_ref()
                                .map(|c| (c.r, c.g, c.b))
                                .unwrap_or((90, 96, 110));
                            let fill = toned_tab_fill(r, g, b);
                            let text_col = contrast_tab_text(fill);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;

                                // Colored PoE stash tab bar (click to focus table on this tab)
                                let (bar_rect, bar_resp) = ui.allocate_exact_size(
                                    Vec2::new(strip_w, strip_h),
                                    egui::Sense::click(),
                                );
                                let bg = if bar_resp.hovered() {
                                    brighten_color(fill, 14)
                                } else {
                                    fill
                                };
                                let painter = ui.painter_at(bar_rect);
                                painter.rect_filled(bar_rect, CornerRadius::same(2), bg);
                                if is_focused {
                                    painter.rect_stroke(
                                        bar_rect,
                                        CornerRadius::same(2),
                                        Stroke::new(
                                            1.5_f32,
                                            lerp_color(
                                                ACCENT_HOVER_BLUE,
                                                ACCENT_GOLD,
                                                inv_sel_blend,
                                            ),
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if bar_resp.hovered() {
                                    painter.rect_stroke(
                                        bar_rect,
                                        CornerRadius::same(2),
                                        Stroke::new(1.25_f32, ACCENT_HOVER_BLUE),
                                        egui::StrokeKind::Inside,
                                    );
                                } else {
                                    painter.line_segment(
                                        [
                                            egui::pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                                            egui::pos2(bar_rect.right(), bar_rect.bottom() - 0.5),
                                        ],
                                        Stroke::new(
                                            1.0_f32,
                                            Color32::from_rgba_unmultiplied(0, 0, 0, 70),
                                        ),
                                    );
                                }

                                // Official in-game Path of Exile stash tab WebP icon (disk-cached, alpha-transparent)
                                let icon_rect = egui::Rect::from_center_size(
                                    egui::pos2(bar_rect.min.x + 13.0, bar_rect.center().y),
                                    Vec2::splat(16.0),
                                );
                                let tab_icon_url = official_stash_tab_icon_url(&tab.tab_type);
                                self.icons
                                    .paint_icon_in_rect(&painter, icon_rect, tab_icon_url);

                                // Subtle right-aligned item count (or `sub` for MapStash/UniqueStash).
                                // Before any sync has populated local items, hide misleading `0` counts.
                                let badge_str = if is_substash_tab && cached_cnt == 0 {
                                    "sub".to_string()
                                } else if has_any_cached_items {
                                    cached_cnt.to_string()
                                } else {
                                    String::new()
                                };
                                let badge_col = Color32::from_rgba_unmultiplied(
                                    text_col.r(),
                                    text_col.g(),
                                    text_col.b(),
                                    if cached_cnt == 0 { 115 } else { 180 },
                                );
                                let badge_g = painter.layout_no_wrap(
                                    badge_str,
                                    Self::font_mono(10.0),
                                    badge_col,
                                );
                                let badge_x = bar_rect.max.x - 5.0 - badge_g.size().x;

                                // Tab name clipped cleanly before the item count badge (zero overlap!)
                                let text_x = bar_rect.min.x + 25.0;
                                let text_max_w = (badge_x - text_x - 6.0).max(20.0);
                                let mut job = egui::text::LayoutJob::single_section(
                                    tab.name.clone(),
                                    egui::TextFormat {
                                        font_id: Self::font_semibold(12.0),
                                        color: text_col,
                                        ..Default::default()
                                    },
                                );
                                job.wrap = egui::text::TextWrapping {
                                    max_width: text_max_w,
                                    max_rows: 1,
                                    break_anywhere: true,
                                    overflow_character: Some('.'),
                                };
                                let galley = painter.layout_job(job);
                                painter.galley(
                                    egui::pos2(
                                        text_x,
                                        bar_rect.center().y - galley.size().y * 0.5,
                                    ),
                                    galley,
                                    text_col,
                                );
                                painter.galley(
                                    egui::pos2(
                                        badge_x,
                                        bar_rect.center().y - badge_g.size().y * 0.5,
                                    ),
                                    badge_g,
                                    badge_col,
                                );

                                if bar_resp.clicked() {
                                    if self.filter_tab_id.as_deref() == Some(tab.id.as_str()) {
                                        self.filter_tab_id = None;
                                    } else {
                                        self.filter_tab_id = Some(tab.id.clone());
                                    }
                                    self.inv_dissolve.sync_key(
                                        self.filter_tab_id
                                            .clone()
                                            .unwrap_or_else(|| "All".to_string()),
                                    );
                                }
                                if is_substash_tab {
                                    bar_resp.on_hover_text(
                                        "GGG's cookie endpoint returns empty for MapStash / UniqueStash sub-tabs. Uncheck to save quota unless using an OAuth client_id.",
                                    );
                                }

                                // Right-hand checkbox directly controls which tabs are queried from GGG & valued
                                let mut checked = is_checked;
                                let cb_resp = ui.checkbox(&mut checked, "");
                                if cb_resp.changed() {
                                    let mut next_ids = state.config.tracked_tab_ids.clone();
                                    if checked {
                                        if !next_ids.contains(&tab.id) {
                                            next_ids.push(tab.id.clone());
                                        }
                                    } else {
                                        next_ids.retain(|id| id != &tab.id);
                                    }
                                    self.draft_cfg.tracked_tab_ids = next_ids.clone();
                                    self.handle
                                        .send(TrackerCommand::UpdateTrackedTabs(next_ids));
                                }
                            });
                        }
                            })
                        })
                        .inner;
                    self.scroll_feels
                        .entry("tracked_tabs")
                        .or_default()
                        .end(ui.ctx(), &tabs_out, ui.painter());
                }
            });

            // Compute/reuse cached Stash filtered item indices so 60-240 Hz scroll & hover frames
            // skip O(N) string scans, String cloning, and O(N log N) sorting on cache hits.
            let cache_hit = self.stash_cache_stamp.as_ref().is_some_and(|st| {
                st.items_key == items_key
                    && st.tab_id == self.filter_tab_id
                    && st.category == self.filter_category
                    && st.query == self.search_query
                    && st.sort_col == self.sort_col
                    && st.sort_desc == self.sort_desc
            });
            if !cache_hit {
                let q = self.search_query.trim().to_lowercase();
                let mut indices: Vec<usize> = state
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, r)| {
                        if let Some(ref tid) = self.filter_tab_id {
                            if &r.tab_id != tid {
                                return None;
                            }
                        }
                        if !q.is_empty()
                            && !contains_case_insensitive(&r.name, &q)
                            && !contains_case_insensitive(&r.variant_label, &q)
                            && !r
                                .tooltip
                                .implicit_mods
                                .iter()
                                .any(|m| contains_case_insensitive(m, &q))
                        {
                            return None;
                        }
                        if self.filter_category != "All" && r.category != self.filter_category {
                            return None;
                        }
                        Some(idx)
                    })
                    .collect();

                let sort_col = self.sort_col;
                let sort_desc = self.sort_desc;
                indices.sort_by(|&ia, &ib| {
                    let a = &state.items[ia];
                    let b = &state.items[ib];
                    let ord = match sort_col {
                        SortColumn::Name => a.name.cmp(&b.name),
                        SortColumn::Category => a.category.cmp(&b.category),
                        SortColumn::Source => a.source_tab.cmp(&b.source_tab),
                        SortColumn::Quantity => a.quantity.cmp(&b.quantity),
                        SortColumn::Unit => a.unit_chaos.total_cmp(&b.unit_chaos),
                        SortColumn::Total => a.total_chaos.total_cmp(&b.total_chaos),
                        SortColumn::Change7d => a
                            .change_7d_pct
                            .unwrap_or(-9999.0)
                            .total_cmp(&b.change_7d_pct.unwrap_or(-9999.0)),
                    };
                    if sort_desc { ord.reverse() } else { ord }
                });

                let raw_sum: f64 = indices.iter().map(|&i| state.items[i].total_chaos).sum();
                self.stash_filtered_sum = if raw_sum.abs() < 1e-6 { 0.0 } else { raw_sum };
                self.stash_filtered_indices = indices;
                self.stash_cache_stamp = Some(StashFilterStamp {
                    items_key,
                    tab_id: self.filter_tab_id.clone(),
                    category: self.filter_category.clone(),
                    query: self.search_query.clone(),
                    sort_col: self.sort_col,
                    sort_desc: self.sort_desc,
                });
            }

            let selected_count = self.stash_filtered_indices.len();
            let filtered_sum = self.stash_filtered_sum;

            // Right panel: Aligned Filter Strip + full-height virtualized item table with transparent icons
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, avail_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);

                    column_card(ui, right_w, 0.0, |ui| {
                        let inner_w = ui.available_width();
                        let wide_bar = inner_w >= 640.0;
                        let search_w = if wide_bar {
                            ((inner_w - 430.0).clamp(220.0, 390.0)).min((inner_w * 0.42).max(196.0))
                        } else {
                            (inner_w * 0.38).clamp(172.0, 250.0)
                        };

                        let bar_h = 28.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, bar_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().interact_size.y = bar_h;
                                ui.spacing_mut().item_spacing.x = 8.0;

                                // Unified search box with inline Backspace (erase 1 char) & Clear (erase all) buttons
                                render_search_input_with_actions(
                                    ui,
                                    "stash_search_input",
                                    &mut self.search_query,
                                    "Filter item, gem Q, or Viscera mod...",
                                    search_w,
                                    bar_h,
                                );

                                egui::ComboBox::from_id_salt("filter_cat_cb")
                                    .selected_text(format!("Category: {}", self.filter_category))
                                    .width(136.0)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.filter_category,
                                            "All".to_string(),
                                            "All",
                                        );
                                        for c in &self.stash_cat_names {
                                            ui.selectable_value(
                                                &mut self.filter_category,
                                                c.clone(),
                                                c,
                                            );
                                        }
                                    });

                                if let Some(tid) = self.filter_tab_id.clone() {
                                    let tab_lbl = state
                                        .stash_tabs
                                        .iter()
                                        .find(|t| t.id == tid)
                                        .map(|t| t.name.as_str())
                                        .unwrap_or(tid.as_str());
                                    let clear_lbl = format!("Tab: {tab_lbl}  x");
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(clear_lbl)
                                                    .font(FontId::proportional(11.5))
                                                    .color(ACCENT_GOLD),
                                            )
                                            .min_size(Vec2::new(0.0, bar_h)),
                                        )
                                        .clicked()
                                    {
                                        self.filter_tab_id = None;
                                        self.inv_dissolve.sync_key("All".to_string());
                                    }
                                }

                                // Right side of the filter card: `# Items Selected` + Divine / Chaos toggle
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(format!("{selected_count} Items Selected"))
                                                .font(Self::font_mono(11.0))
                                                .color(TEXT_SECONDARY),
                                        );
                                        if wide_bar {
                                            ui.add_space(6.0);
                                            if ui
                                                .selectable_label(
                                                    self.table_unit == CurrencyUnit::Chaos,
                                                    RichText::new("Chaos")
                                                        .font(Self::font_mono(11.5)),
                                                )
                                                .clicked()
                                            {
                                                self.table_unit = CurrencyUnit::Chaos;
                                            }
                                            if ui
                                                .selectable_label(
                                                    self.table_unit == CurrencyUnit::Divine,
                                                    RichText::new("Divine")
                                                        .font(Self::font_mono(11.5)),
                                                )
                                                .clicked()
                                            {
                                                self.table_unit = CurrencyUnit::Divine;
                                            }
                                        }
                                    },
                                );
                            },
                        );
                    });

                    ui.add_space(12.0);

                    let table_card_h = ui.available_height().max(220.0);
                    let mut inv_slots: Vec<(
                        egui::layers::ShapeIdx,
                        egui::layers::ShapeIdx,
                        egui::Rect,
                    )> = Vec::with_capacity(2);

                    let valuation_card_rect =
                        egui::Rect::from_min_size(ui.cursor().min, Vec2::new(right_w, table_card_h));
                    column_card(ui, right_w, table_card_h, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("STASH VALUATION")
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let tot_s = next_shape_idx(ui.ctx(), ui.layer_id());
                                    let tot_c = ui.clip_rect();
                                    ui.label(
                                        RichText::new(format!(
                                            "Filtered Total: {} ({:.0} c)",
                                            format_chaos_or_div(filtered_sum, div_rate),
                                            filtered_sum
                                        ))
                                        .font(Self::font_mono(11.5))
                                        .color(ACCENT_GOLD),
                                    );
                                    let tot_e = next_shape_idx(ui.ctx(), ui.layer_id());
                                    inv_slots.push((tot_s, tot_e, tot_c));
                                },
                            );
                        });
                        ui.add_space(8.0);

                        if state.config.tracked_tab_ids.is_empty()
                            || self.stash_filtered_indices.is_empty()
                        {
                            self.stash_hover_key = None;
                            self.stash_hover_scale = 0.0;
                            self.stash_hover_width = 0.0;
                            let es = next_shape_idx(ui.ctx(), ui.layer_id());
                            let eclip = ui.clip_rect();
                            let avail_w = ui.available_width().max(240.0);
                            let avail_h = ui.available_height().max(160.0);
                            let panel_w = (avail_w - 48.0).clamp(240.0, 580.0);
                            let no_tabs_checked = state.config.tracked_tab_ids.is_empty();
                            let has_active_filter = !self.search_query.trim().is_empty()
                                || self.filter_category != "All"
                                || self.filter_tab_id.is_some();

                            let est_h = if no_tabs_checked { 248.0 } else { 116.0 };
                            let top_pad = ((avail_h - est_h) * 0.36).max(16.0);

                            egui::ScrollArea::vertical()
                                .id_salt("stash_empty_state_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add_space(top_pad);
                                    ui.horizontal(|ui| {
                                        let side_pad = ((ui.available_width() - panel_w) * 0.5).max(8.0);
                                        ui.add_space(side_pad);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(panel_w, 0.0),
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.set_min_width(panel_w);
                                                ui.set_max_width(panel_w);
                                                if no_tabs_checked {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("Select Stash Tabs to Query")
                                                                .font(Self::font_semibold(18.0))
                                                                .color(ACCENT_GOLD),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(8.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(
                                                                "Please select the stash tabs you want to query and gather valuation information about from the Queried tabs list on the left.",
                                                            )
                                                            .font(FontId::proportional(14.0))
                                                            .color(TEXT_PRIMARY),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(14.0);

                                                    let adv_resp = egui::Frame::new()
                                                        .fill(Color32::from_rgb(20, 22, 30))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            Color32::from_rgba_unmultiplied(
                                                                214, 166, 72, 95,
                                                            ),
                                                        ))
                                                        .inner_margin(Margin {
                                                            left: 18,
                                                            right: 16,
                                                            top: 13,
                                                            bottom: 13,
                                                        })
                                                        .show(ui, |ui| {
                                                            ui.set_width((panel_w - 34.0).max(180.0));
                                                            ui.label(
                                                                RichText::new("GGG API QUOTA ADVISORY")
                                                                    .font(Self::font_semibold(11.0))
                                                                    .color(ACCENT_GOLD),
                                                            );
                                                            ui.add_space(6.0);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(
                                                                        "Be advised that every checked tab consumes a separate request from your Path of Exile API rate-limit quota on every sync. Selecting empty tabs, unsupported sub-tabs (sub), or tabs holding virtually no priced value drains your querying quota drastically while adding little or nothing to data collection. Please refrain from enabling tabs that do not hold tradeable wealth.",
                                                                    )
                                                                    .font(FontId::proportional(13.5))
                                                                    .color(Color32::from_rgb(
                                                                        216, 220, 232,
                                                                    )),
                                                                )
                                                                .wrap(),
                                                            );
                                                        });
                                                    // Crisp gold accent bar along the left edge of the advisory card
                                                    let ar = adv_resp.response.rect;
                                                    ui.painter().rect_filled(
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(ar.left() + 1.0, ar.top() + 5.0),
                                                            egui::pos2(
                                                                ar.left() + 4.0,
                                                                ar.bottom() - 5.0,
                                                            ),
                                                        ),
                                                        CornerRadius::same(2),
                                                        ACCENT_GOLD,
                                                    );

                                                    ui.add_space(12.0);
                                                    let tip_msg = if has_any_cached_items {
                                                        "Tip: Enable only active wealth tabs (Currency, Fragments, Divination Cards, Essences, Gems, Delve, Blight, Viscera), or click Non-empty above the tab list."
                                                    } else {
                                                        "Tip: Enable only active wealth tabs (Currency, Fragments, Divination Cards, Essences, Gems, Delve, Blight, Viscera), then click Sync Stash in the top-right corner."
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(tip_msg)
                                                                .font(FontId::proportional(12.5))
                                                                .color(TEXT_MUTED),
                                                        )
                                                        .wrap(),
                                                    );
                                                } else if has_active_filter {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("No Matching Items")
                                                                .font(Self::font_semibold(16.0))
                                                                .color(TEXT_PRIMARY),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(6.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(
                                                                "No priced items match your current search query, category, or focused tab filter.",
                                                            )
                                                            .font(FontId::proportional(13.5))
                                                            .color(TEXT_SECONDARY),
                                                        )
                                                        .wrap(),
                                                    );
                                                } else {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("Ready to Sync Checked Tabs")
                                                                .font(Self::font_semibold(16.0))
                                                                .color(ACCENT_GOLD),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(6.0);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(
                                                                "Click Sync Stash in the top bar to query your checked tabs and gather valuation data. Be advised to keep empty or low-value tabs unchecked to preserve your GGG API querying quota.",
                                                            )
                                                            .font(FontId::proportional(13.5))
                                                            .color(TEXT_SECONDARY),
                                                        )
                                                        .wrap(),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            let ee = next_shape_idx(ui.ctx(), ui.layer_id());
                            inv_slots.push((es, ee, eclip));
                        } else {
                        let fmt_val = |chaos: f64| -> String {
                            match self.table_unit {
                                CurrencyUnit::Divine => format_chaos_or_div(chaos, div_rate),
                                CurrencyUnit::Chaos => {
                                    if chaos >= 10.0 {
                                        format!("{chaos:.0}c")
                                    } else {
                                        format!("{chaos:.1}c")
                                    }
                                }
                            }
                        };

                        let cols = [
                            (SortColumn::Name, "ITEM"),
                            (SortColumn::Category, "CATEGORY"),
                            (SortColumn::Source, "SOURCE"),
                            (SortColumn::Quantity, "QTY"),
                            (SortColumn::Unit, "UNIT"),
                            (SortColumn::Total, "TOTAL"),
                            (SortColumn::Change7d, "LAST 7 DAYS"),
                        ];

                        let inv_offset = self
                            .scroll_feels
                            .entry("inventory_table")
                            .or_default()
                            .begin(ui.ctx(), ui.layer_id());
                        let inv_row_h = 30.0;
                        let card_inner_rem =
                            (ui.max_rect().bottom() - ui.cursor().top()).max(160.0);
                        let table_h = (card_inner_rem - 26.0).floor().max(120.0);

                        let (hover_pos, is_scrolling) = ui.ctx().input(|i| {
                            (
                                i.pointer.hover_pos(),
                                i.raw_scroll_delta.y.abs() > 0.1 || i.pointer.any_down(),
                            )
                        });
                        let mut hovered_stash_item: Option<(String, &PricedItemRow, egui::Pos2)> =
                            None;
                        let mut inv_out: Option<egui::scroll_area::ScrollAreaOutput<()>> = None;
                        let mut body_range: Option<(egui::layers::ShapeIdx, egui::layers::ShapeIdx)> =
                            None;
                        let inv_col_defs = [
                            ColWidth::Remainder { min: 160.0 },
                            ColWidth::Exact(88.0),
                            ColWidth::Exact(92.0),
                            ColWidth::Exact(50.0),
                            ColWidth::Exact(82.0),
                            ColWidth::Exact(90.0),
                            ColWidth::Exact(122.0),
                        ];
                        let row_count = self.stash_filtered_indices.len();
                        egui::ScrollArea::horizontal()
                            .id_salt("inventory_table_hscroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let (out, br) = VirtualTable::new("inventory_vtable", &inv_col_defs)
                                    .header_height(26.0)
                                    .row_height(inv_row_h)
                                    .max_scroll_height(table_h)
                                    .vertical_scroll_offset(inv_offset)
                                    .show(
                                        ui,
                                        row_count,
                                        |col_idx, ui| {
                                            let (col_id, label) = cols[col_idx];
                                            let active = self.sort_col == col_id;
                                            let suffix = if active {
                                                if self.sort_desc { " v" } else { " ^" }
                                            } else {
                                                ""
                                            };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(format!("{label}{suffix}"))
                                                            .font(Self::font_semibold(10.0))
                                                            .color(if active {
                                                                ACCENT_GOLD
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                if self.sort_col == col_id {
                                                    self.sort_desc = !self.sort_desc;
                                                } else {
                                                    self.sort_col = col_id;
                                                    self.sort_desc = true;
                                                }
                                            }
                                        },
                                        |row_ui| {
                                            let row = &state.items
                                                [self.stash_filtered_indices[row_ui.index()]];
                                            let mut item_hit = egui::Rect::NOTHING;
                                            let mut item_clip = egui::Rect::NOTHING;
                                            row_ui.col(|ui| {
                                                item_clip = ui.clip_rect();
                                                let start_x = ui.cursor().min.x;
                                                self.icons.paint_icon(ui, &row.icon, 22.0);
                                                let icon_r = egui::Rect::from_min_size(
                                                    egui::pos2(start_x, ui.max_rect().top()),
                                                    Vec2::new(28.0, inv_row_h),
                                                );
                                                ui.add_space(6.0);

                                                let is_viscera = row.frame_type == 15
                                                    || row.category == "Viscera";
                                                let show_pill =
                                                    !is_viscera && !row.variant_label.is_empty();
                                                let spike_badge = state.spike_badge_for_row(row);
                                                let spike_badge_spec = spike_badge.map(|b| {
                                                    let (lbl, fg, bg, stroke) = if b.is_pending {
                                                        (
                                                            "SPIKE ?",
                                                            ACCENT_GOLD,
                                                            Color32::from_rgba_unmultiplied(
                                                                214, 166, 72, 34,
                                                            ),
                                                            Color32::from_rgba_unmultiplied(
                                                                214, 166, 72, 160,
                                                            ),
                                                        )
                                                    } else {
                                                        (
                                                            "CLAMPED",
                                                            TEXT_MUTED,
                                                            Color32::from_rgba_unmultiplied(
                                                                40, 46, 60, 120,
                                                            ),
                                                            BORDER_STRONG,
                                                        )
                                                    };
                                                    let g = ui.painter().layout_no_wrap(
                                                        lbl.to_string(),
                                                        Self::font_mono_bold(10.0),
                                                        fg,
                                                    );
                                                    let w = (g.size().x + 10.0).ceil();
                                                    (b, g, w, fg, bg, stroke)
                                                });
                                                let extra_spike_w = spike_badge_spec
                                                    .as_ref()
                                                    .map(|(_, _, w, _, _, _)| *w + 6.0)
                                                    .unwrap_or(0.0);

                                                if show_pill {
                                                    let (pill_fg, pill_bg, pill_stroke) =
                                                        if row.frame_type == 4 {
                                                            let q = row.gem_quality.unwrap_or(0);
                                                            let base_fg = if q >= 20 {
                                                                Color32::from_rgb(64, 210, 198)
                                                            } else if q > 0 {
                                                                Color32::from_rgb(146, 196, 196)
                                                            } else {
                                                                Color32::from_rgb(146, 154, 170)
                                                            };
                                                            let base_bg = if q >= 20 {
                                                                Color32::from_rgba_unmultiplied(
                                                                    20, 82, 78, 95,
                                                                )
                                                            } else if q > 0 {
                                                                Color32::from_rgba_unmultiplied(
                                                                    28, 50, 56, 95,
                                                                )
                                                            } else {
                                                                Color32::from_rgba_unmultiplied(
                                                                    36, 40, 52, 105,
                                                                )
                                                            };
                                                            let stroke = if row.corrupted {
                                                                Color32::from_rgba_unmultiplied(
                                                                    196, 76, 80, 150,
                                                                )
                                                            } else if q >= 20 {
                                                                Color32::from_rgba_unmultiplied(
                                                                    52, 168, 158, 125,
                                                                )
                                                            } else {
                                                                Color32::from_rgba_unmultiplied(
                                                                    78, 88, 108, 110,
                                                                )
                                                            };
                                                            (base_fg, base_bg, stroke)
                                                        } else {
                                                            (
                                                                ACCENT_GOLD,
                                                                Color32::from_rgba_unmultiplied(
                                                                    196, 162, 74, 28,
                                                                ),
                                                                Color32::from_rgba_unmultiplied(
                                                                    196, 162, 74, 96,
                                                                ),
                                                            )
                                                        };

                                                    let pill_galley = ui.painter().layout_no_wrap(
                                                        row.variant_label.clone(),
                                                        Self::font_mono(10.5),
                                                        pill_fg,
                                                    );
                                                    let pill_w =
                                                        (pill_galley.size().x + 10.0).ceil();
                                                    let pill_h = 17.0;
                                                    let name_galley = ui.painter().layout_no_wrap(
                                                        row.name.clone(),
                                                        FontId::proportional(12.5),
                                                        TEXT_PRIMARY,
                                                    );
                                                    let avail = ui.available_width().max(40.0);
                                                    let name_w = (name_galley.size().x + 2.0).min(
                                                        (avail - pill_w - extra_spike_w - 8.0)
                                                            .max(36.0),
                                                    );

                                                    let lbl_resp = ui
                                                        .allocate_ui_with_layout(
                                                            Vec2::new(name_w, inv_row_h),
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&row.name)
                                                                            .font(
                                                                                FontId::proportional(
                                                                                    12.5,
                                                                                ),
                                                                            )
                                                                            .color(TEXT_PRIMARY),
                                                                    )
                                                                    .truncate(),
                                                                )
                                                            },
                                                        )
                                                        .inner;

                                                    ui.add_space(6.0);
                                                    let (pill_rect, _) = ui.allocate_exact_size(
                                                        Vec2::new(pill_w, pill_h),
                                                        egui::Sense::hover(),
                                                    );
                                                    ui.painter().rect(
                                                        pill_rect,
                                                        CornerRadius::same(3),
                                                        pill_bg,
                                                        Stroke::new(1.0_f32, pill_stroke),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    ui.painter().galley(
                                                        egui::pos2(
                                                            pill_rect.center().x
                                                                - pill_galley.size().x * 0.5,
                                                            pill_rect.center().y
                                                                - pill_galley.size().y * 0.5,
                                                        ),
                                                        pill_galley,
                                                        pill_fg,
                                                    );
                                                    item_hit = icon_r
                                                        .union(
                                                            lbl_resp
                                                                .rect
                                                                .expand2(Vec2::new(2.0, 5.0)),
                                                        )
                                                        .union(
                                                            pill_rect.expand2(Vec2::new(2.0, 4.0)),
                                                        );
                                                } else if extra_spike_w > 0.0 {
                                                    let name_galley = ui.painter().layout_no_wrap(
                                                        row.name.clone(),
                                                        FontId::proportional(12.5),
                                                        TEXT_PRIMARY,
                                                    );
                                                    let avail = ui.available_width().max(40.0);
                                                    let name_w = (name_galley.size().x + 2.0)
                                                        .min((avail - extra_spike_w - 4.0).max(36.0));
                                                    let lbl_resp = ui
                                                        .allocate_ui_with_layout(
                                                            Vec2::new(name_w, inv_row_h),
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&row.name)
                                                                            .font(
                                                                                FontId::proportional(
                                                                                    12.5,
                                                                                ),
                                                                            )
                                                                            .color(TEXT_PRIMARY),
                                                                    )
                                                                    .truncate(),
                                                                )
                                                            },
                                                        )
                                                        .inner;
                                                    item_hit = icon_r.union(
                                                        lbl_resp.rect.expand2(Vec2::new(2.0, 5.0)),
                                                    );
                                                } else {
                                                    let lbl_resp = ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&row.name)
                                                                .font(FontId::proportional(12.5))
                                                                .color(TEXT_PRIMARY),
                                                        )
                                                        .truncate(),
                                                    );
                                                    item_hit = icon_r.union(
                                                        lbl_resp.rect.expand2(Vec2::new(2.0, 5.0)),
                                                    );
                                                }

                                                if let Some((b, bg_galley, bw, bfg, bbg, bstroke)) =
                                                    spike_badge_spec
                                                {
                                                    ui.add_space(6.0);
                                                    let (brect, bresp) = ui.allocate_exact_size(
                                                        Vec2::new(bw, 17.0),
                                                        egui::Sense::click(),
                                                    );
                                                    if bresp.hovered() {
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    }
                                                    ui.painter().rect(
                                                        brect,
                                                        CornerRadius::same(3),
                                                        bbg,
                                                        Stroke::new(
                                                            1.0_f32,
                                                            if bresp.hovered() {
                                                                ACCENT_GOLD
                                                            } else {
                                                                bstroke
                                                            },
                                                        ),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    ui.painter().galley(
                                                        egui::pos2(
                                                            brect.center().x
                                                                - bg_galley.size().x * 0.5,
                                                            brect.center().y
                                                                - bg_galley.size().y * 0.5,
                                                        ),
                                                        bg_galley,
                                                        bfg,
                                                    );
                                                    let hist_s = format_chaos_or_div(
                                                        b.historic_unit_chaos,
                                                        div_rate,
                                                    );
                                                    let spk_s = format_chaos_or_div(
                                                        b.spiked_unit_chaos,
                                                        div_rate,
                                                    );
                                                    let jmp_s = format_chaos_or_div(
                                                        b.stack_jump_chaos,
                                                        div_rate,
                                                    );
                                                    if b.is_pending {
                                                        if bresp.clicked() {
                                                            self.handle.send(
                                                                TrackerCommand::ResolvePriceSpike {
                                                                    item_key: b.item_key.clone(),
                                                                    confirm_organic: true,
                                                                },
                                                            );
                                                        } else if bresp.secondary_clicked() {
                                                            self.handle.send(
                                                                TrackerCommand::ResolvePriceSpike {
                                                                    item_key: b.item_key.clone(),
                                                                    confirm_organic: false,
                                                                },
                                                            );
                                                        }
                                                        bresp.on_hover_text(format!(
                                                            "Quarantined price spike: {hist_s} -> {spk_s} (+{jmp_s} held out of Net Worth, div/hr & Snapshots).\nLeft-click to Confirm Organic  •  Right-click to Keep Historic."
                                                        ));
                                                    } else {
                                                        if bresp.clicked() {
                                                            self.handle.send(
                                                                TrackerCommand::ResolvePriceSpike {
                                                                    item_key: b.item_key.clone(),
                                                                    confirm_organic: true,
                                                                },
                                                            );
                                                        }
                                                        bresp.on_hover_text(format!(
                                                            "Spike rejected: poe.ninja reports {spk_s}, clamped to historic {hist_s} (+{jmp_s} excluded).\nClick if you want to unlock the live poe.ninja price instead."
                                                        ));
                                                    }
                                                }
                                            });
                                            if !is_scrolling {
                                                if let Some(pos) = hover_pos {
                                                    if item_hit.intersect(item_clip).contains(pos) {
                                                        let hkey = format!(
                                                            "{}|{}|{}|{}|{}",
                                                            row.tab_id,
                                                            row.source_tab,
                                                            row.name,
                                                            row.category,
                                                            row.variant_label
                                                        );
                                                        hovered_stash_item =
                                                            Some((hkey, row, pos));
                                                    }
                                                }
                                            }
                                            row_ui.col(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&row.category)
                                                            .font(FontId::proportional(11.5))
                                                            .color(TEXT_SECONDARY),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            row_ui.col(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&row.source_tab)
                                                            .font(FontId::proportional(11.5))
                                                            .color(TEXT_SECONDARY),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            row_ui.col(|ui| {
                                                ui.label(
                                                    RichText::new(format!("{}", row.quantity))
                                                        .font(Self::font_mono(12.0))
                                                        .color(TEXT_PRIMARY),
                                                );
                                            });
                                            row_ui.col(|ui| {
                                                ui.label(
                                                    RichText::new(fmt_val(row.unit_chaos))
                                                        .font(Self::font_mono(11.5))
                                                        .color(TEXT_SECONDARY),
                                                );
                                            });
                                            row_ui.col(|ui| {
                                                ui.label(
                                                    RichText::new(fmt_val(row.total_chaos))
                                                        .font(Self::font_mono_bold(12.0))
                                                        .color(ACCENT_GOLD),
                                                );
                                            });
                                            row_ui.col(|ui| {
                                                render_trend_7d(
                                                    ui,
                                                    &row.sparkline,
                                                    row.change_7d_pct,
                                                );
                                            });
                                        },
                                    );
                                body_range = Some(br);
                                inv_out = Some(out);
                            });
                        if let Some(out) = inv_out {
                            self.scroll_feels
                                .entry("inventory_table")
                                .or_default()
                                .end(ui.ctx(), &out, ui.painter());
                            if let Some((bs, be)) = body_range {
                                inv_slots.push((bs, be, out.inner_rect));
                            }
                        }
                        self.update_and_render_stash_hover_tooltip(
                            ui.ctx(),
                            state,
                            hovered_stash_item,
                            div_rate,
                            valuation_card_rect,
                        );
                        }
                    });
                    self.inv_dissolve
                        .apply(ui.ctx(), ui.layer_id(), &inv_slots);
                },
            );
        });
    }

}
