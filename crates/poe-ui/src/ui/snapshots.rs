//! Economy Snapshots tab, Item Flow / Price Changes / Build Changes panels, and spike quarantine strip.

use super::*;

impl PoeWealthApp {
    pub(super) fn render_snapshots(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let lang = state.config.language;
        let div_rate = state.divine_chaos();
        let total_snaps = state.snapshots.len();
        let best_delta = state
            .snapshots
            .iter()
            .map(|s| s.delta_chaos)
            .fold(0.0f64, f64::max);
        let db_mb = state.db_stats.db_size_bytes as f64 / (1024.0 * 1024.0);
        let sync_running = self.handle.is_stash_sync_running();
        let busy = state.busy_message.is_some();

        let avail_w = (ui.available_width() - 2.0).max(320.0);

        // Top Summary & Control Strip
        column_card(ui, avail_w, 0.0, |ui| {
            let snap_btn_h = 24.0_f32;
            let btn_font = Self::font_semibold(11.5);
            let paint_snap_btn = |ui: &mut egui::Ui,
                                  label: &str,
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
                let fg = if enabled { fg_enabled } else { TEXT_MUTED };
                let galley = ui
                    .painter()
                    .layout_no_wrap(label.to_string(), btn_font.clone(), fg);
                let btn_w = (galley.size().x + 18.0).max(112.0).ceil();
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(btn_w, snap_btn_h), sense);
                let hov = enabled && resp.hovered();
                let down = enabled && resp.is_pointer_button_down_on();
                if hov {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let fill = if down {
                    Color32::from_rgb(28, 32, 42)
                } else if hov {
                    BG_HOVER
                } else {
                    BG_CARD_ALT
                };
                let stroke_col = if !enabled {
                    BORDER_SUBTLE
                } else if hov || down {
                    ACCENT_GOLD
                } else {
                    border_enabled
                };
                let p = ui.painter();
                p.rect(
                    rect,
                    CornerRadius::same(4),
                    fill,
                    Stroke::new(1.0_f32, stroke_col),
                    egui::StrokeKind::Inside,
                );
                let gx = (rect.center().x - galley.size().x * 0.5).round();
                let gy = (rect.center().y - galley.size().y * 0.5).round();
                p.galley(egui::pos2(gx, gy), galley, fg);
                let clicked = resp.clicked();
                if let Some(t) = tip {
                    resp.on_hover_text(t);
                }
                enabled && clicked
            };

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), snap_btn_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.header"))
                            .font(Self::font_semibold(10.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if sync_running {
                            if paint_snap_btn(
                                ui,
                                t(lang, "header.btn_stop_sync"),
                                true,
                                ACCENT_RED,
                                ACCENT_RED,
                                Some(t(lang, "header.tip_stop_sync")),
                            ) {
                                self.handle.cancel_stash_sync();
                            }
                        } else if paint_snap_btn(
                            ui,
                            t(lang, "snapshots.take_snapshot"),
                            !busy,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some(t(lang, "snapshots.take_snapshot_tip")),
                        ) {
                            self.handle.send(TrackerCommand::RefreshTrackedStash);
                        }

                        if paint_snap_btn(
                            ui,
                            t(lang, "snapshots.reset_session"),
                            true,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some(t(lang, "snapshots.reset_session_tip")),
                        ) {
                            self.handle.send(TrackerCommand::ResetSession);
                        }

                        if paint_snap_btn(
                            ui,
                            t(lang, "snapshots.compact_db"),
                            true,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some(t(lang, "snapshots.compact_db_tip")),
                        ) {
                            self.handle.send(TrackerCommand::CompactDatabase);
                        }

                        ui.add_space(4.0);
                        let hot_mb = state.db_stats.hot_size_bytes as f64 / (1024.0 * 1024.0);
                        let arch_mb = state.db_stats.archive_size_bytes as f64 / (1024.0 * 1024.0);
                        let hot_snaps = state
                            .db_stats
                            .total_snapshots
                            .saturating_sub(state.db_stats.archived_snapshots);
                        let db_mb_s = format!("{db_mb:.2}");
                        let hot_mb_s = format!("{hot_mb:.2}");
                        let arch_mb_s = format!("{arch_mb:.2}");
                        let hot_s = hot_snaps.to_string();
                        let rows_s = state.db_stats.total_delta_rows.to_string();
                        let arch_s = state.db_stats.archived_snapshots.to_string();
                        let ram_s = state.archived_detail_cache.len().to_string();
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "snapshots.db_size_label",
                                &[("mb", &db_mb_s)],
                            ))
                            .font(Self::font_mono(11.0))
                            .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(tf(
                            lang,
                            "snapshots.db_size_tip",
                            &[
                                ("hot_mb", &hot_mb_s),
                                ("hot_snaps", &hot_s),
                                ("rows", &rows_s),
                                ("arch_mb", &arch_mb_s),
                                ("arch_snaps", &arch_s),
                                ("ram", &ram_s),
                            ],
                        ));
                    });
                },
            );
            ui.add_space(5.0);
            let last_delta = state.snapshots.last().map(|s| s.delta_chaos).unwrap_or(0.0);
            let auto_m_s = state.config.auto_snapshot_mins.to_string();
            let next_str = if state.config.auto_snapshot_mins == 0 {
                t(lang, "snapshots.auto_manual").to_string()
            } else if let Some(next_at) = state.next_auto_snapshot_at {
                let rem_mins = next_at
                    .signed_duration_since(Utc::now())
                    .num_minutes()
                    .max(1);
                let rem_s = rem_mins.to_string();
                tf(
                    lang,
                    "snapshots.auto_every_next",
                    &[("mins", &auto_m_s), ("next", &rem_s)],
                )
            } else {
                tf(lang, "snapshots.auto_every", &[("mins", &auto_m_s)])
            };
            let tot_s = total_snaps.to_string();
            let last_s = format_signed_chaos_or_div(last_delta, div_rate);
            let best_s = format_signed_chaos_or_div(best_delta, div_rate);
            let rate_s = format!("{:.2}", state.session_div_per_hour());
            let summary = tf(
                lang,
                "snapshots.summary_bar",
                &[
                    ("count", &tot_s),
                    ("last", &last_s),
                    ("best", &best_s),
                    ("rate", &rate_s),
                    ("auto", &next_str),
                ],
            );
            ui.add(
                egui::Label::new(
                    RichText::new(summary)
                        .font(Self::font_mono(11.0))
                        .color(TEXT_PRIMARY),
                )
                .wrap(),
            );
        });

        ui.add_space(10.0);
        if !state.pending_price_spikes.is_empty() {
            self.render_pending_price_spike_strip(ui, state, avail_w, div_rate);
            ui.add_space(10.0);
        } else {
            ui.add_space(2.0);
        }

        if state.snapshots.is_empty() {
            column_card(ui, avail_w, 240.0, |ui| {
                ui.add_space(72.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.empty_title"))
                            .font(Self::font_semibold(14.0))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(6.0);
                    let empty_hint = if state.config.auto_snapshot_mins > 0 {
                        let mins_s = state.config.auto_snapshot_mins.to_string();
                        tf(lang, "snapshots.empty_body_auto", &[("mins", &mins_s)])
                    } else {
                        t(lang, "snapshots.empty_body_manual").to_string()
                    };
                    ui.label(RichText::new(empty_hint).color(TEXT_MUTED));
                });
            });
            return;
        }

        let split_gap = 14.0;
        let left_w = ((avail_w - split_gap) * 0.50).floor().max(200.0);
        let right_w = (avail_w - split_gap - left_w).floor().max(200.0);
        let list_h = ui.available_height().max(240.0);

        let mut selected_id = self
            .selected_snapshot_id
            .filter(|id| state.snapshots.iter().any(|s| s.id == *id))
            .or_else(|| state.snapshots.last().map(|s| s.id));
        self.selected_snapshot_id = selected_id;
        if let Some(sid) = selected_id {
            self.snap_dissolve.sync_key(sid);
        }

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = split_gap;

            // Left Card: Chronological Snapshots (newest first) with clean, non-overlapping clickable row & `x` delete button
            column_card(ui, left_w, list_h, |ui| {
                let left_card_inner = egui::Rect::from_min_size(
                    ui.cursor().min,
                    Vec2::new(ui.available_width(), (list_h - 30.0).max(160.0)),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.list_title"))
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(t(lang, "snapshots.tiers_hint"))
                                .font(FontId::proportional(10.0))
                                .color(TEXT_MUTED),
                        )
                        .on_hover_text(t(lang, "snapshots.tiers_tip"));
                    });
                });
                ui.add_space(8.0);
                let scroll_h = (list_h - 58.0).max(160.0);
                let mut override_offset = self
                    .scroll_feels
                    .entry("snapshots_list")
                    .or_default()
                    .begin(ui.ctx(), ui.layer_id());
                if let Some(scroll_sid) = self.pending_scroll_to_snapshot_id.take() {
                    if let Some(pos) = state.snapshots.iter().position(|s| s.id == scroll_sid) {
                        let row_idx = total_snaps - 1 - pos;
                        let row_pitch = 41.0_f32;
                        let max_scroll =
                            ((total_snaps as f32) * row_pitch - 5.0 - scroll_h).max(0.0);
                        let target_y = ((row_idx as f32) * row_pitch - (scroll_h - 36.0) * 0.35)
                            .clamp(0.0, max_scroll);
                        override_offset = Some(target_y);
                        let sf = self.scroll_feels.entry("snapshots_list").or_default();
                        sf.offset_y = target_y;
                        sf.target_y = target_y;
                        sf.stretch = 0.0;
                        sf.stretch_target = 0.0;
                        sf.initialized = true;
                    }
                }
                let jump_flash_alpha = self.jumped_snapshot_highlight.and_then(|(hid, t0)| {
                    if Some(hid) != selected_id {
                        return None;
                    }
                    let elapsed = t0.elapsed().as_secs_f32();
                    if elapsed < 1.5 {
                        ui.ctx().request_repaint();
                        let t = (1.0 - elapsed / 1.5).clamp(0.0, 1.0);
                        Some((t * t * 210.0).round() as u8)
                    } else {
                        None
                    }
                });
                if jump_flash_alpha.is_none()
                    && self
                        .jumped_snapshot_highlight
                        .is_some_and(|(_, t0)| t0.elapsed().as_secs_f32() >= 1.5)
                {
                    self.jumped_snapshot_highlight = None;
                }
                let mut sa = egui::ScrollArea::vertical()
                    .id_salt("snapshots_scroll")
                    .auto_shrink([false, false])
                    .max_height(scroll_h);
                if let Some(off) = override_offset {
                    sa = sa.vertical_scroll_offset(off);
                }
                let mut delete_snap_id: Option<i64> = None;
                let mut hovered_row_fx: Option<(
                    egui::Rect,
                    crate::tracker::SnapshotWatchdogNotice,
                )> = None;
                // Deterministic 36px row height (26px inner row + 2x5px Frame margin) + 5px spacing:
                // virtualized `show_rows` renders only the ~12–18 visible rows out of 50,000+ snapshots!
                const SNAP_ROW_INNER_H: f32 = 26.0;
                const SNAP_ROW_OUTER_H: f32 = 36.0;
                ui.spacing_mut().item_spacing.y = 5.0;
                let out = sa.show_rows(ui, SNAP_ROW_OUTER_H, total_snaps, |ui, row_range| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let (now_secs, pointer_down) =
                        ui.ctx().input(|i| (i.time, i.pointer.primary_down()));
                    if row_range != self.snap_scroll_range {
                        self.snap_scroll_range = row_range.clone();
                        self.snap_scroll_changed_at = now_secs;
                        self.snap_prefetched_range = None;
                    }

                    // Proactive 6-row lookahead + 120ms viewport-settle gate:
                    // While actively dragging/scrolling, ZERO archive decompression jobs are spawned.
                    // Once the viewport settles (including within 6 rows of the 7-day archive boundary),
                    // up to 8 nearby archived snapshots are decompressed in the background into the 32-slot LRU.
                    if self.snap_prefetched_range.as_ref() != Some(&row_range) {
                        let look_start = row_range.start.saturating_sub(2);
                        let look_end = (row_range.end + 6).min(total_snaps);
                        let mut has_uncached_nearby = false;
                        for r_idx in look_start..look_end {
                            let s = &state.snapshots[total_snaps - 1 - r_idx];
                            if s.archive_tier > 0 && !state.archived_detail_cache.contains(s.id) {
                                has_uncached_nearby = true;
                                break;
                            }
                        }
                        if !has_uncached_nearby {
                            self.snap_prefetched_range = Some(row_range.clone());
                        } else if !pointer_down && (now_secs - self.snap_scroll_changed_at) >= 0.12 {
                            let mut batch: Vec<(i64, u8)> = Vec::with_capacity(8);
                            if let Some(sel) = selected_id
                                .and_then(|id| state.snapshots.iter().find(|s| s.id == id))
                            {
                                if sel.archive_tier > 0
                                    && !state.archived_detail_cache.contains(sel.id)
                                {
                                    batch.push((sel.id, sel.archive_tier));
                                    self.snap_last_requested_id = Some(sel.id);
                                }
                            }
                            for r_idx in look_start..look_end {
                                if batch.len() >= 8 {
                                    break;
                                }
                                let s = &state.snapshots[total_snaps - 1 - r_idx];
                                if s.archive_tier > 0
                                    && !state.archived_detail_cache.contains(s.id)
                                    && !batch.iter().any(|(id, _)| *id == s.id)
                                {
                                    batch.push((s.id, s.archive_tier));
                                }
                            }
                            if !batch.is_empty() {
                                self.handle.request_archived_snapshots(batch);
                            }
                            self.snap_prefetched_range = Some(row_range.clone());
                        } else {
                            ui.ctx().request_repaint_after(Duration::from_millis(125));
                        }
                    }

                    let sel_blend = self.snap_dissolve.selection_blend(ui.ctx());
                    // Measure constant monospace column probes once per frame instead of per row
                    let (ts_col_w, span_col_w, method_col_w) = {
                        let p = ui.painter();
                        let ts_w = p
                            .layout_no_wrap(
                                "0000-00-00 00:00".to_string(),
                                Self::font_mono(10.5),
                                TEXT_MUTED,
                            )
                            .size()
                            .x
                            + 8.0;
                        let sp_w = p
                            .layout_no_wrap(
                                "99.9h".to_string(),
                                Self::font_mono(10.0),
                                TEXT_MUTED,
                            )
                            .size()
                            .x
                            + 8.0;
                        let mt_w = p
                            .layout_no_wrap(
                                "manual".to_string(),
                                Self::font_mono(10.0),
                                TEXT_MUTED,
                            )
                            .size()
                            .x
                            + 10.0;
                        (ts_w, sp_w, mt_w)
                    };
                    for row_idx in row_range {
                        let snap_chron_idx = total_snaps - 1 - row_idx;
                        let snap = &state.snapshots[snap_chron_idx];
                        let row_watchdog = snap_chron_idx
                            .checked_sub(1)
                            .and_then(|pi| state.snapshots.get(pi))
                            .and_then(|prev_s| {
                                crate::tracker::analyze_snapshot_divergence(prev_s, snap, None)
                            });
                        let selected = selected_id == Some(snap.id);
                        let local_t = snap.timestamp.with_timezone(&Local);
                        // Uniform ISO 8601 date-time (`YYYY-MM-DD HH:MM`) across every snapshot
                        let time_str = local_t.format("%Y-%m-%d %H:%M").to_string();
                        let span_str = if snap.duration_secs == 0 {
                            t(lang, "snapshots.span_base").to_string()
                        } else if snap.duration_secs < 3600 {
                            format!("{}m", (snap.duration_secs / 60).max(1))
                        } else {
                            format!("{:.1}h", snap.duration_secs as f64 / 3600.0)
                        };

                        let bg_idx = ui.painter().add(egui::Shape::Noop);
                        let frame_resp = egui::Frame::new()
                            .fill(Color32::TRANSPARENT)
                            .corner_radius(CornerRadius::same(3))
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_min_height(SNAP_ROW_INNER_H);
                                ui.set_max_height(SNAP_ROW_INNER_H);
                                let inner_row_w = ui.available_width();
                                let del_w = 22.0_f32;
                                let click_w = (inner_row_w - del_w - 6.0).max(80.0);
                                let row_h = SNAP_ROW_INNER_H;
                                let mut row_hovered = false;
                                let mut row_clicked = false;

                                // Non-overlapping sibling rects: left rect selects snapshot, right rect deletes it!
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_row_w, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (main_r, main_resp) = ui.allocate_exact_size(
                                            Vec2::new(click_w, row_h),
                                            egui::Sense::click(),
                                        );
                                        if main_resp.hovered() {
                                            row_hovered = true;
                                        }
                                        let p = ui.painter_at(main_r);
                                        let cy = main_r.center().y;

                                        // Fixed-width aligned monospace columns from left:
                                        // [YYYY-MM-DD HH:MM] [span] [method] [Net Worth] ... [Signed Delta]
                                        let ts_g = p.layout_no_wrap(
                                            time_str,
                                            Self::font_mono(10.5),
                                            TEXT_MUTED,
                                        );
                                        let span_g = p.layout_no_wrap(
                                            span_str,
                                            Self::font_mono(10.0),
                                            TEXT_MUTED,
                                        );
                                        let method_g = p.layout_no_wrap(
                                            snap.trigger_kind.clone(),
                                            Self::font_mono(10.0),
                                            TEXT_MUTED,
                                        );
                                        let nw_g = p.layout_no_wrap(
                                            format_chaos_or_div(
                                                snap.total_chaos,
                                                snap.divine_chaos,
                                            ),
                                            Self::font_semibold(12.0),
                                            TEXT_PRIMARY,
                                        );
                                        let delta_col = if snap.delta_chaos > 0.05 {
                                            ACCENT_GREEN
                                        } else if snap.delta_chaos < -0.05 {
                                            ACCENT_RED
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let delta_g = p.layout_no_wrap(
                                            format_signed_chaos_or_div(
                                                snap.delta_chaos,
                                                snap.divine_chaos,
                                            ),
                                            Self::font_mono_bold(12.0),
                                            delta_col,
                                        );

                                        let ts_x = main_r.left() + 2.0;
                                        let span_x = ts_x + ts_col_w;
                                        let method_x = span_x + span_col_w;
                                        let delta_x = main_r.right() - delta_g.size().x - 2.0;
                                        let show_fx_pill = row_watchdog
                                            .as_ref()
                                            .is_some_and(|w| w.is_sign_inversion);
                                        let right_col_x = if show_fx_pill {
                                            delta_x - 26.0
                                        } else {
                                            delta_x
                                        };

                                        // Paint ISO timestamp (always aligned)
                                        p.galley(
                                            egui::pos2(ts_x, cy - ts_g.size().y * 0.5),
                                            ts_g,
                                            TEXT_MUTED,
                                        );

                                        // Determine whether span & method columns fit cleanly before net worth + delta
                                        let nw_w = nw_g.size().x;
                                        let show_method =
                                            method_x + method_col_w + nw_w + 8.0 <= right_col_x;
                                        let show_span =
                                            span_x + span_col_w + nw_w + 8.0 <= right_col_x;

                                        let nw_x = if show_method {
                                            p.galley(
                                                egui::pos2(span_x, cy - span_g.size().y * 0.5),
                                                span_g,
                                                TEXT_MUTED,
                                            );
                                            p.galley(
                                                egui::pos2(method_x, cy - method_g.size().y * 0.5),
                                                method_g,
                                                TEXT_MUTED,
                                            );
                                            method_x + method_col_w
                                        } else if show_span {
                                            p.galley(
                                                egui::pos2(span_x, cy - span_g.size().y * 0.5),
                                                span_g,
                                                TEXT_MUTED,
                                            );
                                            span_x + span_col_w
                                        } else {
                                            ts_x + ts_col_w
                                        };

                                        if nw_x + nw_w + 4.0 <= right_col_x {
                                            p.galley(
                                                egui::pos2(nw_x, cy - nw_g.size().y * 0.5),
                                                nw_g,
                                                TEXT_PRIMARY,
                                            );
                                        }
                                        if show_fx_pill {
                                            let fx_r = egui::Rect::from_min_size(
                                                egui::pos2(delta_x - 22.0, cy - 7.5),
                                                Vec2::new(18.0, 15.0),
                                            );
                                            let fx_hovered = main_resp.hovered()
                                                && ui
                                                    .ctx()
                                                    .input(|i| i.pointer.hover_pos())
                                                    .is_some_and(|hp| {
                                                        fx_r.expand(3.0).contains(hp)
                                                    });
                                            p.rect_filled(
                                                fx_r,
                                                CornerRadius::same(3),
                                                if fx_hovered {
                                                    Color32::from_rgb(42, 34, 21)
                                                } else {
                                                    Color32::from_rgb(29, 24, 16)
                                                },
                                            );
                                            p.rect_stroke(
                                                fx_r,
                                                CornerRadius::same(3),
                                                Stroke::new(
                                                    1.0_f32,
                                                    if fx_hovered {
                                                        ACCENT_GOLD
                                                    } else {
                                                        ACCENT_GOLD_DIM
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            p.text(
                                                fx_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "FX",
                                                Self::font_semibold(8.5),
                                                if fx_hovered {
                                                    ACCENT_GOLD
                                                } else {
                                                    ACCENT_AMBER
                                                },
                                            );
                                            if fx_hovered {
                                                if let Some(ref wd) = row_watchdog {
                                                    hovered_row_fx = Some((fx_r, wd.clone()));
                                                }
                                            }
                                        }
                                        p.galley(
                                            egui::pos2(delta_x, cy - delta_g.size().y * 0.5),
                                            delta_g,
                                            delta_col,
                                        );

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
                                                del_r.shrink2(Vec2::new(1.0, 3.0)),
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
                                            Self::font_mono_bold(11.5),
                                            if del_resp.hovered() {
                                                ACCENT_RED
                                            } else {
                                                TEXT_MUTED
                                            },
                                        );
                                        if del_resp.clicked() {
                                            delete_snap_id = Some(snap.id);
                                        }
                                        del_resp.on_hover_text(t(lang, "snapshots.delete_tip"));
                                    },
                                );
                                (row_hovered, row_clicked)
                            });

                        let card_rect = frame_resp.response.rect;
                        let (row_hovered, row_clicked) = frame_resp.inner;
                        if row_clicked {
                            self.selected_snapshot_id = Some(snap.id);
                            selected_id = Some(snap.id);
                            self.snap_dissolve.sync_key(snap.id);
                            if snap.archive_tier > 0
                                && !state.archived_detail_cache.contains(snap.id)
                            {
                                self.snap_last_requested_id = Some(snap.id);
                                self.handle.request_archived_snapshots(vec![(
                                    snap.id,
                                    snap.archive_tier,
                                )]);
                            }
                            if self.snapshot_diff_tab != SnapshotDiffTab::GearUpgrades {
                                let fc = snap.effective_flow_count();
                                let pc = snap.effective_price_count();
                                if fc == 0 && pc > 0 {
                                    self.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
                                } else if fc > 0 && pc == 0 {
                                    self.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
                                }
                            }
                        }
                        let is_visual_sel = selected || row_clicked;
                        ui.painter().set(
                            bg_idx,
                            build_list_card_frame_shapes(
                                card_rect,
                                is_visual_sel,
                                row_hovered,
                                if row_clicked { 0.0 } else { sel_blend },
                                ACCENT_GOLD,
                            ),
                        );
                        if selected {
                            if let Some(a) = jump_flash_alpha.filter(|&a| a > 3) {
                                ui.painter().rect_stroke(
                                    card_rect,
                                    CornerRadius::same(3),
                                    Stroke::new(
                                        1.5_f32,
                                        Color32::from_rgba_unmultiplied(
                                            ACCENT_GOLD.r(),
                                            ACCENT_GOLD.g(),
                                            ACCENT_GOLD.b(),
                                            a,
                                        ),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }
                });
                self.scroll_feels
                    .entry("snapshots_list")
                    .or_default()
                    .end(ui.ctx(), &out, ui.painter());
                if let Some((fx_r, wd)) = hovered_row_fx {
                    show_fx_watchdog_popup(
                        ui.ctx(),
                        &mut self.icons,
                        state,
                        &wd,
                        "snap_row_fx_watchdog_popup",
                        fx_r,
                        left_card_inner,
                        true,
                    );
                }
                if let Some(sid) = delete_snap_id {
                    self.handle.send(TrackerCommand::DeleteSnapshot(sid));
                }
            });

            // Right Card: Full-Economy Item Diff Breakdown (stationary card & eyebrow, 240ms inner dissolve)
            let mut snap_slots: Vec<(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)> =
                Vec::with_capacity(2);
            column_card(ui, right_w, list_h, |ui| {
                let right_card_inner = egui::Rect::from_min_size(
                    ui.cursor().min,
                    Vec2::new(ui.available_width(), (list_h - 30.0).max(160.0)),
                );
                let card_inner_top = ui.cursor().top();
                let c0 = ui.clip_rect();
                if let Some((sel_idx, snap)) = selected_id.and_then(|id| {
                    state
                        .snapshots
                        .iter()
                        .enumerate()
                        .find(|(_, s)| s.id == id)
                }) {
                    let cached_archive = if snap.archive_tier > 0 {
                        state.archived_detail_cache.get(snap.id)
                    } else {
                        None
                    };
                    let archive_loading = snap.archive_tier > 0
                        && snap.deltas.is_empty()
                        && snap.price_deltas.is_empty()
                        && cached_archive.is_none();
                    if archive_loading && self.snap_last_requested_id != Some(snap.id) {
                        self.snap_last_requested_id = Some(snap.id);
                        self.handle
                            .request_archived_snapshots(vec![(snap.id, snap.archive_tier)]);
                    } else if !archive_loading && self.snap_last_requested_id == Some(snap.id) {
                        self.snap_last_requested_id = None;
                    }
                    let deltas: &[crate::tracker::SnapshotItemDelta] =
                        if !snap.deltas.is_empty() || snap.archive_tier == 0 {
                            &snap.deltas
                        } else if let Some(arch) = cached_archive {
                            &arch.deltas
                        } else {
                            &[]
                        };
                    let price_deltas: &[crate::tracker::SnapshotPriceDelta] =
                        if !snap.price_deltas.is_empty() || snap.archive_tier == 0 {
                            &snap.price_deltas
                        } else if let Some(arch) = cached_archive {
                            &arch.price_deltas
                        } else {
                            &[]
                        };
                    let sel_watchdog = sel_idx
                        .checked_sub(1)
                        .and_then(|pi| state.snapshots.get(pi))
                        .and_then(|prev_s| {
                            crate::tracker::analyze_snapshot_divergence(
                                prev_s,
                                snap,
                                Some(price_deltas),
                            )
                        });

                    let mut header_fx_anchor: Option<egui::Rect> = None;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t(lang, "snapshots.diff_title"))
                                .font(Self::font_semibold(10.5))
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let del_btn = egui::Button::new(
                                    RichText::new(t(lang, "common.delete"))
                                        .font(FontId::proportional(10.5))
                                        .color(ACCENT_RED),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(217, 107, 107, 90),
                                ))
                                .corner_radius(CornerRadius::same(4))
                                .min_size(Vec2::new(50.0, 22.0));
                                let del_resp = ui
                                    .add(del_btn)
                                    .on_hover_text(t(lang, "snapshots.delete_tip"));
                                if del_resp.clicked() {
                                    self.handle.send(TrackerCommand::DeleteSnapshot(snap.id));
                                }
                                let hdr_pill_h = del_resp.rect.height();
                                ui.add_space(8.0);
                                let ds = next_shape_idx(ui.ctx(), ui.layer_id());
                                let delta_lbl_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(format_signed_chaos_or_div(
                                            snap.delta_chaos,
                                            snap.divine_chaos,
                                        ))
                                        .font(Self::font_mono_bold(13.0))
                                        .color(if snap.delta_chaos > 0.05 {
                                            ACCENT_GREEN
                                        } else if snap.delta_chaos < -0.05 {
                                            ACCENT_RED
                                        } else {
                                            TEXT_MUTED
                                        }),
                                    )
                                    .sense(egui::Sense::hover()),
                                );
                                if sel_watchdog.is_some() {
                                    ui.add_space(6.0);
                                    let fx_resp = render_fx_pill(
                                        ui,
                                        Vec2::new(28.0, hdr_pill_h),
                                        10.0,
                                        4,
                                        delta_lbl_resp.hovered(),
                                    );
                                    if fx_resp.hovered() || delta_lbl_resp.hovered() {
                                        header_fx_anchor = Some(del_resp.rect.union(fx_resp.rect));
                                    }
                                }
                                let de = next_shape_idx(ui.ctx(), ui.layer_id());
                                snap_slots.push((ds, de, c0));
                            },
                        );
                    });
                    if let (Some(anchor), Some(ref wd)) = (header_fx_anchor, &sel_watchdog) {
                        show_fx_watchdog_popup(
                            ui.ctx(),
                            &mut self.icons,
                            state,
                            wd,
                            "snap_hdr_fx_watchdog_popup",
                            anchor,
                            right_card_inner,
                            true,
                        );
                    }
                    let eff_flow_count = if archive_loading {
                        snap.effective_flow_count()
                    } else {
                        deltas.len()
                    };
                    let eff_price_count = if archive_loading {
                        snap.effective_price_count()
                    } else {
                        price_deltas.len()
                    };

                    let s0 = next_shape_idx(ui.ctx(), ui.layer_id());
                    ui.add_space(4.0);
                    let local_t = snap.timestamp.with_timezone(&Local);
                    let span_lbl = if snap.duration_secs == 0 {
                        t(lang, "snapshots.span_baseline").to_string()
                    } else if snap.duration_secs < 3600 {
                        let m_s = (snap.duration_secs / 60).max(1).to_string();
                        tf(lang, "snapshots.span_m", &[("m", &m_s)])
                    } else {
                        let h_s = format!("{:.1}", snap.duration_secs as f64 / 3600.0);
                        tf(lang, "snapshots.span_h", &[("h", &h_s)])
                    };
                    let ts_s = local_t.format("%Y-%m-%d %H:%M").to_string();
                    let nw_s = format_chaos_or_div(snap.total_chaos, snap.divine_chaos);
                    let fc_s = eff_flow_count.to_string();
                    ui.add(
                        egui::Label::new(
                            RichText::new(tf(
                                lang,
                                "snapshots.meta_row",
                                &[
                                    ("ts", &ts_s),
                                    ("nw", &nw_s),
                                    ("count", &fc_s),
                                    ("span", &span_lbl),
                                ],
                            ))
                            .font(Self::font_mono(11.0))
                            .color(TEXT_SECONDARY),
                        )
                        .truncate(),
                    );
                    let item_flow_chaos: f64 = deltas.iter().map(|d| d.total_chaos).sum();
                    let market_shift_chaos = snap.delta_chaos - item_flow_chaos;
                    let price_list_chaos: f64 = price_deltas.iter().map(|d| d.total_chaos).sum();
                    let is_legacy_unrecorded_price_only = eff_price_count == 0
                        && eff_flow_count == 0
                        && snap.duration_secs > 0;
                    let shown_price_shift = if is_legacy_unrecorded_price_only {
                        market_shift_chaos
                    } else {
                        price_list_chaos
                    };

                    // Sub-tabs splitting physical stack changes (`Item Flow`) from held-item repricing (`Price Changes`)
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let render_sub_tab =
                            |ui: &mut egui::Ui, active: bool, label: String| -> bool {
                                let btn = egui::Button::new(
                                    RichText::new(label)
                                        .font(if active {
                                            Self::font_semibold(11.0)
                                        } else {
                                            FontId::proportional(11.0)
                                        })
                                        .color(if active { ACCENT_GOLD } else { TEXT_SECONDARY }),
                                )
                                .fill(if active {
                                    Color32::from_rgba_unmultiplied(
                                        ACCENT_GOLD.r(),
                                        ACCENT_GOLD.g(),
                                        ACCENT_GOLD.b(),
                                        24,
                                    )
                                } else {
                                    BG_CARD_ALT
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if active {
                                        ACCENT_GOLD_DIM
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(0.0, 24.0));
                                ui.add(btn).clicked()
                            };

                        let fc_s = eff_flow_count.to_string();
                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::ItemFlow,
                            tf(lang, "snapshots.tab_item_flow", &[("count", &fc_s)]),
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
                        }
                        let filtered_cnt = state
                            .filtered_spikes_by_snapshot
                            .get(&snap.id)
                            .map(Vec::len)
                            .unwrap_or(0);
                        let pc_s = eff_price_count.to_string();
                        let flt_s = filtered_cnt.to_string();
                        let price_tab_lbl = if filtered_cnt > 0 {
                            tf(
                                lang,
                                "snapshots.tab_price_filtered",
                                &[("count", &pc_s), ("filtered", &flt_s)],
                            )
                        } else {
                            tf(lang, "snapshots.tab_price_changes", &[("count", &pc_s)])
                        };
                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::PriceChanges,
                            price_tab_lbl,
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
                        }
                        let ge_s = snap.gear_events.len().to_string();
                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::GearUpgrades,
                            tf(lang, "snapshots.tab_gear_upgrades", &[("count", &ge_s)]),
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match self.snapshot_diff_tab {
                                SnapshotDiffTab::ItemFlow | SnapshotDiffTab::PriceChanges => {
                                    if archive_loading {
                                        ui.label(
                                            RichText::new(t(lang, "snapshots.archive_loading"))
                                                .font(Self::font_mono(10.5))
                                                .color(TEXT_MUTED),
                                        );
                                    } else {
                                        let (active_val, key) = match self.snapshot_diff_tab {
                                            SnapshotDiffTab::ItemFlow => {
                                                (item_flow_chaos, "snapshots.flow_prefix")
                                            }
                                            SnapshotDiffTab::PriceChanges => {
                                                (shown_price_shift, "snapshots.shift_prefix")
                                            }
                                            SnapshotDiffTab::GearUpgrades => unreachable!(),
                                        };
                                        let col = if active_val > 0.05 {
                                            ACCENT_GREEN
                                        } else if active_val < -0.05 {
                                            ACCENT_RED
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let val_s = format_signed_chaos_or_div(
                                            active_val,
                                            snap.divine_chaos,
                                        );
                                        ui.label(
                                            RichText::new(tf(lang, key, &[("val", &val_s)]))
                                                .font(Self::font_mono(10.5))
                                                .color(col),
                                        );
                                    }
                                }
                                SnapshotDiffTab::GearUpgrades => {
                                    if snap.build_delta_chaos.abs() >= 1.0 {
                                        let col = if snap.build_delta_chaos > 0.0 {
                                            ACCENT_GREEN
                                        } else {
                                            ACCENT_RED
                                        };
                                        let val_s = format_signed_chaos_or_div(
                                            snap.build_delta_chaos,
                                            snap.divine_chaos,
                                        );
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "snapshots.build_delta_prefix",
                                                &[("val", &val_s)],
                                            ))
                                            .font(Self::font_mono(10.5))
                                            .color(col),
                                        );
                                    } else if snap.build_chaos > 0.0 {
                                        let val_s = format_chaos_or_div(
                                            snap.build_chaos,
                                            snap.divine_chaos,
                                        );
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "snapshots.build_approx_prefix",
                                                &[("val", &val_s)],
                                            ))
                                            .font(Self::font_mono(10.5))
                                            .color(ACCENT_GOLD),
                                        );
                                    }
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);

                    let used_header_h = (ui.cursor().top() - card_inner_top).max(0.0);
                    let diff_h = ((list_h - 30.0) - used_header_h).max(100.0);
                    match self.snapshot_diff_tab {
                        SnapshotDiffTab::ItemFlow => {
                            if archive_loading {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t(lang, "snapshots.decompressing"))
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            } else if deltas.is_empty() {
                                let empty_msg = if snap.duration_secs == 0 {
                                    let tot_s =
                                        format_chaos_or_div(snap.total_chaos, snap.divine_chaos);
                                    let st_s = snap.item_count.to_string();
                                    tf(
                                        lang,
                                        "snapshots.baseline_notice",
                                        &[("total", &tot_s), ("stacks", &st_s)],
                                    )
                                } else if snap.delta_chaos.abs() >= 1.0 {
                                    let d_s = format_signed_chaos_or_div(
                                        snap.delta_chaos,
                                        snap.divine_chaos,
                                    );
                                    tf(lang, "snapshots.pure_price_notice", &[("delta", &d_s)])
                                } else {
                                    t(lang, "snapshots.no_flow_threshold").to_string()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(empty_msg)
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            } else {
                                let diff_offset = self
                                    .scroll_feels
                                    .entry("snapshot_diff")
                                    .or_default()
                                    .begin(ui.ctx(), ui.layer_id());
                                let mut sa = egui::ScrollArea::vertical()
                                    .id_salt("snapshot_diff_scroll")
                                    .auto_shrink([false, false])
                                    .max_height(diff_h);
                                if let Some(off) = diff_offset {
                                    sa = sa.vertical_scroll_offset(off);
                                }
                                let diff_out = ui
                                    .scope(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        sa.show_rows(ui, 26.0, deltas.len(), |ui, row_range| {
                                            for item in &deltas[row_range] {
                                                ui.vertical(|ui| {
                                                    ui.set_min_height(26.0);
                                                    ui.set_max_height(26.0);
                                                    ui.horizontal(|ui| {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add_space(2.0);
                                                                let is_spent = item.quantity < 0;
                                                                right_aligned_slot(ui, 72.0, 22.0, |ui| {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            format_signed_chaos_or_div(
                                                                                item.total_chaos,
                                                                                snap.divine_chaos,
                                                                            ),
                                                                        )
                                                                        .font(Self::font_mono_bold(12.0))
                                                                        .color(if is_spent {
                                                                            ACCENT_RED
                                                                        } else {
                                                                            ACCENT_GOLD
                                                                        }),
                                                                    );
                                                                });
                                                                ui.add_space(8.0);
                                                                ui.with_layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        self.icons.paint_icon(
                                                                            ui, &item.icon, 20.0,
                                                                        );
                                                                        let qty_txt =
                                                                            if item.quantity > 0 {
                                                                                format!(
                                                                                    "+{}x",
                                                                                    item.quantity
                                                                                )
                                                                            } else {
                                                                                format!(
                                                                                    "{}x",
                                                                                    item.quantity
                                                                                )
                                                                            };
                                                                        right_aligned_slot(ui, 52.0, 22.0, |ui| {
                                                                            ui.label(
                                                                                RichText::new(qty_txt)
                                                                                    .font(Self::font_mono(11.5))
                                                                                    .color(if is_spent {
                                                                                        ACCENT_RED
                                                                                    } else {
                                                                                        ACCENT_GREEN
                                                                                    }),
                                                                            );
                                                                        });
                                                                        ui.add(
                                                                            egui::Label::new(
                                                                                RichText::new(
                                                                                    &item.name,
                                                                                )
                                                                                .font(
                                                                                    FontId::proportional(
                                                                                        12.5,
                                                                                    ),
                                                                                )
                                                                                .color(if is_spent {
                                                                                    TEXT_SECONDARY
                                                                                } else {
                                                                                    TEXT_PRIMARY
                                                                                }),
                                                                            )
                                                                            .truncate(),
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                        );
                                                    });
                                                    ui.separator();
                                                });
                                            }
                                        })
                                    })
                                    .inner;
                                self.scroll_feels
                                    .entry("snapshot_diff")
                                    .or_default()
                                    .end(ui.ctx(), &diff_out, ui.painter());
                            }
                        }
                        SnapshotDiffTab::PriceChanges => {
                            if archive_loading {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t(lang, "snapshots.decompressing"))
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            } else {
                                let snap_filtered = state
                                    .filtered_spikes_by_snapshot
                                    .get(&snap.id)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]);
                                let total_avoided_chaos: f64 =
                                    snap_filtered.iter().map(|s| s.avoided_chaos).sum();

                                // Scope toggle bar: `Market Shifts (M)` | `Filtered Spikes (N)` + avoided bloat summary
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let render_price_pill = |ui: &mut egui::Ui,
                                                             active: bool,
                                                             has_alert: bool,
                                                             label: String|
                                     -> bool {
                                        let fg = if active {
                                            TEXT_PRIMARY
                                        } else if has_alert {
                                            ACCENT_AMBER
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let border = if active || has_alert {
                                            ACCENT_GOLD_DIM
                                        } else {
                                            BORDER_SUBTLE
                                        };
                                        let fill = if active {
                                            Color32::from_rgb(30, 35, 46)
                                        } else if has_alert {
                                            Color32::from_rgb(26, 22, 16)
                                        } else {
                                            Color32::from_rgb(17, 20, 27)
                                        };
                                        let btn = egui::Button::new(
                                            RichText::new(label)
                                                .font(if active || has_alert {
                                                    Self::font_semibold(10.5)
                                                } else {
                                                    FontId::proportional(10.5)
                                                })
                                                .color(fg),
                                        )
                                        .fill(fill)
                                        .stroke(Stroke::new(1.0_f32, border))
                                        .corner_radius(CornerRadius::same(3))
                                        .min_size(Vec2::new(0.0, 22.0));
                                        ui.add(btn).clicked()
                                    };

                                    let ep_s = eff_price_count.to_string();
                                    let sf_s = snap_filtered.len().to_string();
                                    if render_price_pill(
                                        ui,
                                        !self.price_changes_show_filtered,
                                        false,
                                        tf(lang, "snapshots.market_shifts", &[("count", &ep_s)]),
                                    ) {
                                        self.price_changes_show_filtered = false;
                                    }
                                    if render_price_pill(
                                        ui,
                                        self.price_changes_show_filtered,
                                        !snap_filtered.is_empty(),
                                        tf(lang, "snapshots.filtered_spikes", &[("count", &sf_s)]),
                                    ) {
                                        self.price_changes_show_filtered = true;
                                    }

                                    if !snap_filtered.is_empty() {
                                        let av_s = format_chaos_or_div(
                                            total_avoided_chaos,
                                            snap.divine_chaos,
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(tf(
                                                        lang,
                                                        "snapshots.avoided_bloat",
                                                        &[("val", &av_s)],
                                                    ))
                                                    .font(Self::font_mono(10.0))
                                                    .color(ACCENT_AMBER),
                                                );
                                            },
                                        );
                                    }
                                });
                                ui.add_space(6.0);

                                let show_notice_banner =
                                    !self.price_changes_show_filtered && !snap_filtered.is_empty();
                                if show_notice_banner {
                                    let summary_txt = if snap_filtered.len() == 1 {
                                        let sp = &snap_filtered[0];
                                        let action_txt = match sp.action_kind.as_str() {
                                            "vendor_cap" => t(lang, "snapshots.spike_act_vendor"),
                                            "card_cap" => t(lang, "snapshots.spike_act_card"),
                                            "quarantined" => {
                                                t(lang, "snapshots.spike_act_quarantined")
                                            }
                                            "rejected" => t(lang, "snapshots.spike_act_rejected"),
                                            "reverted" => t(lang, "snapshots.spike_act_reverted"),
                                            _ => t(lang, "snapshots.spike_act_clamped"),
                                        };
                                        let raw_s = format_chaos_or_div(
                                            sp.raw_unit_chaos,
                                            snap.divine_chaos,
                                        );
                                        let safe_s = format_chaos_or_div(
                                            sp.safe_unit_chaos,
                                            snap.divine_chaos,
                                        );
                                        tf(
                                            lang,
                                            "snapshots.spotted_single_spike",
                                            &[
                                                ("name", &sp.name),
                                                ("raw", &raw_s),
                                                ("safe", &safe_s),
                                                ("action", action_txt),
                                            ],
                                        )
                                    } else {
                                        let sf_s = snap_filtered.len().to_string();
                                        let av_s = format_chaos_or_div(
                                            total_avoided_chaos,
                                            snap.divine_chaos,
                                        );
                                        tf(
                                            lang,
                                            "snapshots.spotted_spikes",
                                            &[("count", &sf_s), ("val", &av_s)],
                                        )
                                    };

                                    let banner_inner = egui::Frame::new()
                                        .fill(Color32::from_rgb(27, 22, 15))
                                        .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                                        .corner_radius(CornerRadius::same(3))
                                        .inner_margin(egui::Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(t(
                                                                lang,
                                                                "snapshots.inspect_arrow",
                                                            ))
                                                            .font(Self::font_semibold(10.5))
                                                            .color(ACCENT_GOLD),
                                                        );
                                                        ui.add_space(8.0);
                                                        ui.with_layout(
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(summary_txt)
                                                                            .font(
                                                                                FontId::proportional(
                                                                                    11.0,
                                                                                ),
                                                                            )
                                                                            .color(ACCENT_AMBER),
                                                                    )
                                                                    .truncate(),
                                                                );
                                                            },
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    let banner_resp = ui
                                        .interact(
                                            banner_inner.response.rect,
                                            ui.id().with(("price_spike_notice", snap.id)),
                                            egui::Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if banner_resp.clicked() {
                                        self.price_changes_show_filtered = true;
                                    }
                                    ui.add_space(6.0);
                                }

                                let chrome_h = if show_notice_banner { 60.0 } else { 28.0 };
                                let price_diff_h = (diff_h - chrome_h).max(96.0);

                                if self.price_changes_show_filtered {
                                    if snap_filtered.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(t(
                                                    lang,
                                                    "snapshots.no_filtered_spikes",
                                                ))
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_MUTED),
                                            )
                                            .wrap(),
                                        );
                                    } else {
                                        let f_offset = self
                                            .scroll_feels
                                            .entry("snapshot_filtered_spikes")
                                            .or_default()
                                            .begin(ui.ctx(), ui.layer_id());
                                        let mut sa = egui::ScrollArea::vertical()
                                            .id_salt("snapshot_filtered_spikes_scroll")
                                            .auto_shrink([false, false])
                                            .max_height(price_diff_h);
                                        if let Some(off) = f_offset {
                                            sa = sa.vertical_scroll_offset(off);
                                        }
                                        let f_out = sa.show(ui, |ui| {
                                            for sp in snap_filtered {
                                                let (badge_lbl, badge_fg, badge_bg, badge_border) =
                                                    match sp.action_kind.as_str() {
                                                        "vendor_cap" => (
                                                            t(lang, "snapshots.badge_vendor_cap"),
                                                            ACCENT_GOLD,
                                                            Color32::from_rgb(29, 24, 16),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "card_cap" => (
                                                            t(lang, "snapshots.badge_card_cap"),
                                                            ACCENT_GOLD,
                                                            Color32::from_rgb(29, 24, 16),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "quarantined" => (
                                                            t(lang, "snapshots.badge_quarantined"),
                                                            ACCENT_AMBER,
                                                            Color32::from_rgb(31, 23, 15),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "rejected" => (
                                                            t(lang, "snapshots.badge_excluded"),
                                                            TEXT_SECONDARY,
                                                            Color32::from_rgb(22, 26, 35),
                                                            BORDER_STRONG,
                                                        ),
                                                        "reverted" => (
                                                            t(lang, "snapshots.badge_reverted"),
                                                            ACCENT_GREEN,
                                                            Color32::from_rgb(16, 28, 23),
                                                            Color32::from_rgb(44, 92, 70),
                                                        ),
                                                        _ => (
                                                            t(lang, "snapshots.badge_filtered"),
                                                            ACCENT_GOLD,
                                                            Color32::from_rgb(29, 24, 16),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                    };

                                                ui.horizontal(|ui| {
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.add_space(2.0);
                                                            let av_item_s = format_chaos_or_div(
                                                                sp.avoided_chaos,
                                                                snap.divine_chaos,
                                                            );
                                                            ui.label(
                                                                RichText::new(tf(
                                                                    lang,
                                                                    "snapshots.avoided_item",
                                                                    &[("val", &av_item_s)],
                                                                ))
                                                                .font(Self::font_mono_bold(11.5))
                                                                .color(ACCENT_AMBER),
                                                            );
                                                            ui.add_space(10.0);
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "API {} -> {}",
                                                                    format_chaos_or_div(
                                                                        sp.raw_unit_chaos,
                                                                        snap.divine_chaos
                                                                    ),
                                                                    format_chaos_or_div(
                                                                        sp.safe_unit_chaos,
                                                                        snap.divine_chaos
                                                                    )
                                                                ))
                                                                .font(Self::font_mono(10.5))
                                                                .color(TEXT_MUTED),
                                                            );
                                                            ui.add_space(8.0);
                                                            ui.with_layout(
                                                                egui::Layout::left_to_right(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    self.icons.paint_icon(
                                                                        ui, &sp.icon, 20.0,
                                                                    );
                                                                    right_aligned_slot(ui, 46.0, 22.0, |ui| {
                                                                        ui.label(
                                                                            RichText::new(format!(
                                                                                "{}x",
                                                                                sp.quantity
                                                                            ))
                                                                            .font(Self::font_mono(11.0))
                                                                            .color(TEXT_MUTED),
                                                                        );
                                                                    });
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(&sp.name)
                                                                                .font(FontId::proportional(12.5))
                                                                                .color(TEXT_PRIMARY),
                                                                        )
                                                                        .truncate(),
                                                                    );
                                                                    ui.add_space(4.0);
                                                                    egui::Frame::new()
                                                                        .fill(badge_bg)
                                                                        .stroke(Stroke::new(
                                                                            1.0_f32,
                                                                            badge_border,
                                                                        ))
                                                                        .corner_radius(
                                                                            CornerRadius::same(3),
                                                                        )
                                                                        .inner_margin(
                                                                            egui::Margin::symmetric(
                                                                                5, 1,
                                                                            ),
                                                                        )
                                                                        .show(ui, |ui| {
                                                                            ui.label(
                                                                                RichText::new(
                                                                                    badge_lbl,
                                                                                )
                                                                                .font(Self::font_semibold(9.0))
                                                                                .color(badge_fg),
                                                                            );
                                                                        });
                                                                },
                                                            );
                                                        },
                                                    );
                                                });
                                                if !sp.reason.is_empty() {
                                                    ui.horizontal(|ui| {
                                                        ui.add_space(26.0);
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&sp.reason)
                                                                    .font(FontId::proportional(
                                                                        11.0,
                                                                    ))
                                                                    .color(TEXT_SECONDARY),
                                                            )
                                                            .wrap(),
                                                        );
                                                    });
                                                }
                                                ui.separator();
                                            }
                                        });
                                        self.scroll_feels
                                            .entry("snapshot_filtered_spikes")
                                            .or_default()
                                            .end(ui.ctx(), &f_out, ui.painter());
                                    }
                                } else if price_deltas.is_empty() {
                                    let empty_msg = if snap.duration_secs == 0 {
                                        t(lang, "snapshots.price_baseline_empty").to_string()
                                    } else if is_legacy_unrecorded_price_only
                                        && market_shift_chaos.abs() >= 1.0
                                    {
                                        let sh_s = format_signed_chaos_or_div(
                                            market_shift_chaos,
                                            snap.divine_chaos,
                                        );
                                        tf(lang, "snapshots.price_legacy_empty", &[("shift", &sh_s)])
                                    } else if eff_flow_count > 0
                                        && market_shift_chaos.abs() >= 1.0
                                    {
                                        let sh_s = format_signed_chaos_or_div(
                                            market_shift_chaos,
                                            snap.divine_chaos,
                                        );
                                        tf(
                                            lang,
                                            "snapshots.price_threshold_empty",
                                            &[("shift", &sh_s)],
                                        )
                                    } else {
                                        t(lang, "snapshots.price_none_empty").to_string()
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(empty_msg)
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                } else {
                                    let p_offset = self
                                        .scroll_feels
                                        .entry("snapshot_price_diff")
                                        .or_default()
                                        .begin(ui.ctx(), ui.layer_id());
                                    let mut sa = egui::ScrollArea::vertical()
                                        .id_salt("snapshot_price_diff_scroll")
                                        .auto_shrink([false, false])
                                        .max_height(price_diff_h);
                                    if let Some(off) = p_offset {
                                        sa = sa.vertical_scroll_offset(off);
                                    }
                                    let p_out = ui
                                        .scope(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            sa.show_rows(
                                                ui,
                                                28.0,
                                                price_deltas.len(),
                                                |ui, row_range| {
                                                    for item in &price_deltas[row_range] {
                                                        let div_floor = snap.divine_chaos.max(20.0);
                                                        let can_revert_spike = !item
                                                            .name
                                                            .eq_ignore_ascii_case("Divine Orb")
                                                            && !item
                                                                .name
                                                                .eq_ignore_ascii_case("Chaos Orb")
                                                            && item.total_chaos >= div_floor * 1.5
                                                            && (item.prev_unit_chaos <= 0.01
                                                                || item.curr_unit_chaos
                                                                    >= item.prev_unit_chaos * 1.5);
                                                        ui.vertical(|ui| {
                                                            ui.set_min_height(28.0);
                                                            ui.set_max_height(28.0);
                                                            ui.horizontal(|ui| {
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        ui.add_space(2.0);
                                                                        if can_revert_spike {
                                                                            let rev_btn = egui::Button::new(
                                                                                RichText::new(t(lang, "snapshots.revert_spike"))
                                                                                    .font(Self::font_semibold(10.0))
                                                                                    .color(ACCENT_GOLD),
                                                                            )
                                                                            .fill(Color32::from_rgb(28, 24, 18))
                                                                            .stroke(Stroke::new(
                                                                                1.0_f32,
                                                                                ACCENT_GOLD_DIM,
                                                                            ))
                                                                            .corner_radius(CornerRadius::same(3));
                                                                            if ui
                                                                                .add(rev_btn)
                                                                                .on_hover_text(t(
                                                                                    lang,
                                                                                    "snapshots.revert_spike_tip",
                                                                                ))
                                                                                .clicked()
                                                                            {
                                                                                self.handle.send(
                                                                                    TrackerCommand::RevertSnapshotPriceSpike {
                                                                                        snapshot_id: snap.id,
                                                                                        item_name: item.name.clone(),
                                                                                    },
                                                                                );
                                                                            }
                                                                            ui.add_space(6.0);
                                                                        }
                                                                        let is_drop = item.total_chaos < 0.0;
                                                                        right_aligned_slot(ui, 70.0, 22.0, |ui| {
                                                                            ui.label(
                                                                                RichText::new(
                                                                                    format_signed_chaos_or_div(
                                                                                        item.total_chaos,
                                                                                        snap.divine_chaos,
                                                                                    ),
                                                                                )
                                                                                .font(Self::font_mono_bold(12.0))
                                                                                .color(if is_drop {
                                                                                    ACCENT_RED
                                                                                } else {
                                                                                    ACCENT_GREEN
                                                                                }),
                                                                            );
                                                                        });
                                                                        let range_txt =
                                                                            format_price_change_pair(
                                                                                &item.name,
                                                                                item.prev_unit_chaos,
                                                                                item.curr_unit_chaos,
                                                                                snap.divine_chaos,
                                                                            );
                                                                        right_aligned_slot(ui, 148.0, 22.0, |ui| {
                                                                            ui.label(
                                                                                RichText::new(range_txt)
                                                                                    .font(Self::font_mono(10.5))
                                                                                    .color(TEXT_MUTED),
                                                                            );
                                                                        });
                                                                        ui.add_space(8.0);
                                                                        ui.with_layout(
                                                                            egui::Layout::left_to_right(
                                                                                egui::Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                self.icons.paint_icon(
                                                                                    ui, &item.icon,
                                                                                    20.0,
                                                                                );
                                                                                right_aligned_slot(ui, 46.0, 22.0, |ui| {
                                                                                    ui.label(
                                                                                        RichText::new(format!(
                                                                                            "{}x",
                                                                                            item.quantity
                                                                                        ))
                                                                                        .font(Self::font_mono(11.0))
                                                                                        .color(TEXT_MUTED),
                                                                                    );
                                                                                });
                                                                                ui.add(
                                                                                    egui::Label::new(
                                                                                        RichText::new(
                                                                                            &item.name,
                                                                                        )
                                                                                        .font(
                                                                                            FontId::proportional(
                                                                                                12.5,
                                                                                            ),
                                                                                        )
                                                                                        .color(
                                                                                            if is_drop {
                                                                                                TEXT_SECONDARY
                                                                                            } else {
                                                                                                TEXT_PRIMARY
                                                                                            },
                                                                                        ),
                                                                                    )
                                                                                    .truncate(),
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            });
                                                            ui.separator();
                                                        });
                                                    }
                                                },
                                            )
                                        })
                                        .inner;
                                    self.scroll_feels
                                        .entry("snapshot_price_diff")
                                        .or_default()
                                        .end(ui.ctx(), &p_out, ui.painter());
                                }
                            }
                        }
                        SnapshotDiffTab::GearUpgrades => {
                            let all_events = state.gear_upgrade_history.as_ref();
                            let snap_events = &snap.gear_events;
                            // Scope toggle bar: `This Snapshot (N)` | `All History (M)` + queued pill
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let render_scope_pill =
                                    |ui: &mut egui::Ui, active: bool, label: String| -> bool {
                                        let btn = egui::Button::new(
                                            RichText::new(label)
                                                .font(if active {
                                                    Self::font_semibold(10.5)
                                                } else {
                                                    FontId::proportional(10.5)
                                                })
                                                .color(if active {
                                                    TEXT_PRIMARY
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .fill(if active {
                                            Color32::from_rgb(30, 35, 46)
                                        } else {
                                            Color32::from_rgb(17, 20, 27)
                                        })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if active {
                                                ACCENT_GOLD_DIM
                                            } else {
                                                BORDER_SUBTLE
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(3))
                                        .min_size(Vec2::new(0.0, 22.0));
                                        ui.add(btn).clicked()
                                    };
                                let se_s = snap_events.len().to_string();
                                let ae_s = all_events.len().to_string();
                                if render_scope_pill(
                                    ui,
                                    !self.gear_upgrades_all_history,
                                    tf(lang, "snapshots.this_snapshot", &[("count", &se_s)]),
                                ) {
                                    self.gear_upgrades_all_history = false;
                                }
                                if render_scope_pill(
                                    ui,
                                    self.gear_upgrades_all_history,
                                    tf(lang, "snapshots.all_history", &[("count", &ae_s)]),
                                ) {
                                    self.gear_upgrades_all_history = true;
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if state.char_snapshot_queued {
                                            let q_txt = if state.queued_gear_snapshot_events > 0 {
                                                let qn =
                                                    state.queued_gear_snapshot_events.to_string();
                                                tf(
                                                    lang,
                                                    "snapshots.queued_count",
                                                    &[("count", &qn)],
                                                )
                                            } else {
                                                t(lang, "snapshots.queued_char").to_string()
                                            };
                                            ui.label(
                                                RichText::new(q_txt)
                                                    .font(Self::font_mono(10.0))
                                                    .color(Color32::from_rgb(138, 206, 178)),
                                            );
                                        }
                                    },
                                );
                            });

                            let snap_char_name: &str = if !snap.build_character.is_empty() {
                                &snap.build_character
                            } else if !state.config.character_name.is_empty() {
                                &state.config.character_name
                            } else {
                                ""
                            };
                            let league_lbl = state.config.league.trim();
                            let show_context_strip = if self.gear_upgrades_all_history {
                                !league_lbl.is_empty()
                            } else {
                                !snap_char_name.is_empty()
                                    || snap.build_chaos > 0.0
                                    || snap.gear_chaos > 0.0
                                    || snap.gems_chaos > 0.0
                            };
                            let mut context_strip_h = 0.0_f32;
                            if show_context_strip {
                                ui.add_space(6.0);
                                let strip_resp = egui::Frame::new()
                                    .fill(BG_CARD_ALT)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            if self.gear_upgrades_all_history {
                                                ui.label(
                                                    RichText::new(league_lbl)
                                                        .font(Self::font_semibold(11.0))
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "snapshots.all_characters",
                                                    ))
                                                    .font(FontId::proportional(10.5))
                                                    .color(TEXT_MUTED),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        let rec_lbl = if all_events.len() == 1 {
                                                            t(lang, "snapshots.recorded_event_one")
                                                                .to_string()
                                                        } else {
                                                            let ae_s = all_events.len().to_string();
                                                            tf(
                                                                lang,
                                                                "snapshots.recorded_events",
                                                                &[("count", &ae_s)],
                                                            )
                                                        };
                                                        ui.label(
                                                            RichText::new(rec_lbl)
                                                                .font(Self::font_mono(10.0))
                                                                .color(TEXT_MUTED),
                                                        );
                                                    },
                                                );
                                            } else {
                                                let char_display = if snap_char_name.is_empty() {
                                                    t(lang, "snapshots.char_build")
                                                } else {
                                                    snap_char_name
                                                };
                                                ui.label(
                                                    RichText::new(char_display)
                                                        .font(Self::font_semibold(11.0))
                                                        .color(TEXT_PRIMARY),
                                                );
                                                if !league_lbl.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!("·  {league_lbl}"))
                                                            .font(FontId::proportional(10.5))
                                                            .color(TEXT_MUTED),
                                                    );
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if snap.gear_chaos > 0.0
                                                            || snap.gems_chaos > 0.0
                                                        {
                                                            let gear_s = format_chaos_or_div(
                                                                snap.gear_chaos,
                                                                snap.divine_chaos,
                                                            );
                                                            let gems_s = format_chaos_or_div(
                                                                snap.gems_chaos,
                                                                snap.divine_chaos,
                                                            );
                                                            ui.label(
                                                                RichText::new(tf(
                                                                    lang,
                                                                    "snapshots.gear_gems_summary",
                                                                    &[
                                                                        ("gear", &gear_s),
                                                                        ("gems", &gems_s),
                                                                    ],
                                                                ))
                                                                .font(Self::font_mono(10.0))
                                                                .color(TEXT_MUTED),
                                                            );
                                                            if snap.build_chaos > 0.0 {
                                                                ui.label(
                                                                    RichText::new("·")
                                                                        .font(Self::font_mono(10.0))
                                                                        .color(TEXT_MUTED),
                                                                );
                                                            }
                                                        }
                                                        if snap.build_delta_chaos.abs() >= 1.0 {
                                                            let d_col = if snap.build_delta_chaos
                                                                > 0.0
                                                            {
                                                                ACCENT_GREEN
                                                            } else {
                                                                ACCENT_RED
                                                            };
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "({})",
                                                                    format_signed_chaos_or_div(
                                                                        snap.build_delta_chaos,
                                                                        snap.divine_chaos
                                                                    )
                                                                ))
                                                                .font(Self::font_mono(10.0))
                                                                .color(d_col),
                                                            );
                                                        }
                                                        if snap.build_chaos > 0.0 {
                                                            let b_s = format_chaos_or_div(
                                                                snap.build_chaos,
                                                                snap.divine_chaos,
                                                            );
                                                            ui.label(
                                                                RichText::new(tf(
                                                                    lang,
                                                                    "snapshots.build_tilde",
                                                                    &[("val", &b_s)],
                                                                ))
                                                                .font(Self::font_mono_bold(10.5))
                                                                .color(ACCENT_GOLD),
                                                            );
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                    });
                                context_strip_h = strip_resp.response.rect.height() + 6.0;
                            }
                            ui.add_space(6.0);

                            let active_events: &[crate::db::CharacterGearEvent] =
                                if self.gear_upgrades_all_history {
                                    all_events.as_slice()
                                } else {
                                    snap_events.as_slice()
                                };
                            let gear_diff_h = (diff_h - 30.0 - context_strip_h).max(100.0);

                            if active_events.is_empty() {
                                let empty_msg = if self.gear_upgrades_all_history {
                                    t(lang, "snapshots.no_build_upgrades_league").to_string()
                                } else if !all_events.is_empty() {
                                    let ae_s = all_events.len().to_string();
                                    tf(lang, "snapshots.no_gear_upgrades", &[("count", &ae_s)])
                                } else {
                                    t(lang, "snapshots.no_build_upgrades_snap").to_string()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(empty_msg)
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            } else {
                                let g_offset = self
                                    .scroll_feels
                                    .entry("snapshot_gear_upgrades")
                                    .or_default()
                                    .begin(ui.ctx(), ui.layer_id());
                                let mut sa = egui::ScrollArea::vertical()
                                    .id_salt("snapshot_gear_upgrades_scroll")
                                    .auto_shrink([false, false])
                                    .max_height(gear_diff_h);
                                if let Some(off) = g_offset {
                                    sa = sa.vertical_scroll_offset(off);
                                }
                                let show_all = self.gear_upgrades_all_history;
                                let g_out = sa.show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    let row_w = (ui.available_width() - 8.0).max(200.0);
                                    for (idx, ev) in active_events.iter().enumerate() {
                                        let row_h = 46.0_f32;
                                        let (row_r, resp) = ui.allocate_exact_size(
                                            Vec2::new(row_w, row_h),
                                            egui::Sense::hover(),
                                        );
                                        let (title_col, border_col, _) =
                                            poe_rarity_palette(ev.new_frame_type);
                                        let is_gem = ev.item_kind == "gem";
                                        let is_viscera = ev.item_kind == "viscera";
                                        let rp = ui.painter();
                                        let bg = if resp.hovered() {
                                            Color32::from_rgb(23, 27, 36)
                                        } else if idx % 2 == 1 {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 5)
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        if bg != Color32::TRANSPARENT {
                                            rp.rect_filled(row_r, CornerRadius::same(4), bg);
                                        }
                                        rp.line_segment(
                                            [
                                                egui::pos2(row_r.left() + 4.0, row_r.bottom()),
                                                egui::pos2(row_r.right() - 4.0, row_r.bottom()),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(54, 62, 78, 90),
                                            ),
                                        );

                                        // Icon box
                                        let icon_r = egui::Rect::from_min_size(
                                            egui::pos2(row_r.left() + 6.0, row_r.center().y - 12.0),
                                            Vec2::splat(24.0),
                                        );
                                        rp.rect_filled(
                                            icon_r,
                                            CornerRadius::same(3),
                                            Color32::from_rgb(10, 12, 16),
                                        );
                                        rp.rect_stroke(
                                            icon_r,
                                            CornerRadius::same(3),
                                            Stroke::new(1.0_f32, border_col),
                                            egui::StrokeKind::Inside,
                                        );
                                        if !ev.new_icon.is_empty() {
                                            self.icons.paint_icon_in_rect(
                                                rp,
                                                icon_r.shrink(2.0),
                                                &ev.new_icon,
                                            );
                                        } else {
                                            let initial = if is_gem {
                                                "G"
                                            } else if is_viscera {
                                                "V"
                                            } else {
                                                "I"
                                            };
                                            rp.text(
                                                icon_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                initial,
                                                Self::font_poe_bold(10.0),
                                                title_col,
                                            );
                                        }

                                        // Right value + paid column (strictly clipped)
                                        let right_w = 156.0_f32.min(row_w * 0.34);
                                        let right_clip = egui::Rect::from_min_max(
                                            egui::pos2(row_r.right() - right_w, row_r.top()),
                                            row_r.max,
                                        );
                                        let ev_div = ev.divine_chaos.max(20.0);
                                        let (top_val_txt, top_val_col) = match ev.event_kind.as_str()
                                        {
                                            "unequipped" => {
                                                if ev.old_est_chaos > 0.0 {
                                                    (
                                                        format_signed_chaos_or_div(
                                                            -ev.old_est_chaos,
                                                            ev_div,
                                                        ),
                                                        ACCENT_RED,
                                                    )
                                                } else {
                                                    (
                                                        t(lang, "snapshots.event_unequipped")
                                                            .to_string(),
                                                        TEXT_MUTED,
                                                    )
                                                }
                                            }
                                            "equipped" => {
                                                if ev.new_est_chaos > 0.0 {
                                                    (
                                                        format_signed_chaos_or_div(
                                                            ev.new_est_chaos,
                                                            ev_div,
                                                        ),
                                                        ACCENT_GREEN,
                                                    )
                                                } else if let Some(pc) = ev.paid_chaos {
                                                    (
                                                        format_chaos_or_div(pc, ev_div),
                                                        Color32::from_rgb(138, 200, 178),
                                                    )
                                                } else {
                                                    (
                                                        t(lang, "snapshots.event_equipped")
                                                            .to_string(),
                                                        TEXT_MUTED,
                                                    )
                                                }
                                            }
                                            _ => {
                                                if ev.new_est_chaos > 0.0 && ev.old_est_chaos > 0.0
                                                {
                                                    let d = ev.new_est_chaos - ev.old_est_chaos;
                                                    (
                                                        format_signed_chaos_or_div(d, ev_div),
                                                        if d >= 0.0 {
                                                            ACCENT_GREEN
                                                        } else {
                                                            ACCENT_RED
                                                        },
                                                    )
                                                } else if ev.new_est_chaos > 0.0 {
                                                    (
                                                        format_chaos_or_div(
                                                            ev.new_est_chaos,
                                                            ev_div,
                                                        ),
                                                        ACCENT_GOLD,
                                                    )
                                                } else if let Some(pc) = ev.paid_chaos {
                                                    (
                                                        format_chaos_or_div(pc, ev_div),
                                                        Color32::from_rgb(138, 200, 178),
                                                    )
                                                } else {
                                                    ("--".to_string(), TEXT_MUTED)
                                                }
                                            }
                                        };
                                        rp.with_clip_rect(right_clip).text(
                                            egui::pos2(row_r.right() - 6.0, row_r.top() + 14.0),
                                            egui::Align2::RIGHT_CENTER,
                                            top_val_txt,
                                            Self::font_mono_bold(11.5),
                                            top_val_col,
                                        );

                                        let (bot_val_txt, bot_val_col) = if let Some(pc) =
                                            ev.paid_chaos.filter(|v| *v > 0.0)
                                        {
                                            let p_s = format_chaos_or_div(pc, ev_div);
                                            (
                                                tf(lang, "snapshots.event_paid", &[("val", &p_s)]),
                                                Color32::from_rgb(138, 200, 178),
                                            )
                                        } else if ev.paid_currency.as_deref() == Some("self_found")
                                        {
                                            (
                                                t(lang, "character.self_found").to_string(),
                                                TEXT_MUTED,
                                            )
                                        } else if ev.new_est_chaos > 0.0 && ev.old_est_chaos > 0.0 {
                                            (
                                                format!(
                                                    "{} -> {}",
                                                    format_chaos_or_div(ev.old_est_chaos, ev_div),
                                                    format_chaos_or_div(ev.new_est_chaos, ev_div)
                                                ),
                                                TEXT_MUTED,
                                            )
                                        } else {
                                            (String::new(), TEXT_MUTED)
                                        };
                                        if !bot_val_txt.is_empty() {
                                            rp.with_clip_rect(right_clip).text(
                                                egui::pos2(row_r.right() - 6.0, row_r.top() + 33.0),
                                                egui::Align2::RIGHT_CENTER,
                                                bot_val_txt,
                                                Self::font_mono(10.0),
                                                bot_val_col,
                                            );
                                        }

                                        // Middle section: kind pill + title on top, action + time on bottom
                                        let mid_left = icon_r.right() + 8.0;
                                        let mid_right =
                                            (right_clip.left() - 8.0).max(mid_left + 40.0);
                                        let pill_w = 34.0_f32;
                                        let pill_r = egui::Rect::from_min_size(
                                            egui::pos2(mid_left, row_r.top() + 6.5),
                                            Vec2::new(pill_w, 15.0),
                                        );
                                        let (pill_bg, pill_stroke, pill_col, pill_lbl) = if is_gem {
                                            (
                                                Color32::from_rgb(16, 36, 38),
                                                Color32::from_rgb(44, 146, 140),
                                                Color32::from_rgb(86, 206, 200),
                                                t(lang, "snapshots.pill_gem"),
                                            )
                                        } else {
                                            (
                                                Color32::from_rgb(38, 30, 18),
                                                ACCENT_GOLD_DIM,
                                                ACCENT_GOLD,
                                                t(lang, "snapshots.pill_gear"),
                                            )
                                        };
                                        rp.rect_filled(pill_r, CornerRadius::same(2), pill_bg);
                                        rp.rect_stroke(
                                            pill_r,
                                            CornerRadius::same(2),
                                            Stroke::new(0.8_f32, pill_stroke),
                                            egui::StrokeKind::Inside,
                                        );
                                        rp.with_clip_rect(pill_r).text(
                                            pill_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            pill_lbl,
                                            Self::font_mono(8.5),
                                            pill_col,
                                        );

                                        let title_left = pill_r.right() + 6.0;
                                        let top_clip = egui::Rect::from_min_max(
                                            egui::pos2(title_left, row_r.top()),
                                            egui::pos2(mid_right, row_r.top() + 24.0),
                                        );
                                        let mut title_txt =
                                            format!("{} · {}", ev.new_name, ev.slot_label);
                                        if ev.snapshot_id.is_none() {
                                            title_txt.push_str(t(lang, "snapshots.event_queued_sfx"));
                                        }
                                        rp.with_clip_rect(top_clip).text(
                                            egui::pos2(title_left, row_r.top() + 14.0),
                                            egui::Align2::LEFT_CENTER,
                                            title_txt,
                                            Self::font_poe_smallcaps(12.5),
                                            title_col,
                                        );

                                        let bot_clip = egui::Rect::from_min_max(
                                            egui::pos2(mid_left, row_r.top() + 24.0),
                                            egui::pos2(mid_right, row_r.bottom()),
                                        );
                                        let action_desc = match ev.event_kind.as_str() {
                                            "upgraded" if !ev.old_name.is_empty() => {
                                                if ev.old_name.eq_ignore_ascii_case(&ev.new_name) {
                                                    t(lang, "snapshots.event_upgraded_roll")
                                                        .to_string()
                                                } else {
                                                    tf(
                                                        lang,
                                                        "snapshots.event_replaced",
                                                        &[("name", &ev.old_name)],
                                                    )
                                                }
                                            }
                                            "equipped" => {
                                                t(lang, "snapshots.event_equipped").to_string()
                                            }
                                            "unequipped" => {
                                                t(lang, "snapshots.event_unequipped").to_string()
                                            }
                                            _ => t(lang, "snapshots.event_updated").to_string(),
                                        };
                                        let sub_txt = if show_all {
                                            let ts_local = ev.timestamp.with_timezone(&Local);
                                            format!(
                                                "{} · {} · {}",
                                                ts_local.format("%m-%d %H:%M"),
                                                ev.character_name,
                                                action_desc
                                            )
                                        } else {
                                            action_desc
                                        };
                                        rp.with_clip_rect(bot_clip).text(
                                            egui::pos2(mid_left, row_r.top() + 33.0),
                                            egui::Align2::LEFT_CENTER,
                                            sub_txt,
                                            FontId::proportional(10.5),
                                            TEXT_SECONDARY,
                                        );
                                    }
                                });
                                self.scroll_feels
                                    .entry("snapshot_gear_upgrades")
                                    .or_default()
                                    .end(ui.ctx(), &g_out, ui.painter());
                            }
                        }
                    }
                    let e0 = next_shape_idx(ui.ctx(), ui.layer_id());
                    snap_slots.push((s0, e0, c0));
                }
            });
            self.snap_dissolve
                .apply(ui.ctx(), ui.layer_id(), &snap_slots);
        });
    }

    /// Compact inline check-gate card rendered on Overview and Snapshots strictly when an item in
    /// the player's checked Stash tabs exhibits suspicious price growth (`>= 2 div` stack jump AND
    /// (`>= 8x` historic price OR `<= 2/7` active trade days on `poe.ninja`)).
    /// Zero new windows: plots the 7-day `poe.ninja` curve + missing-trade gaps against the local
    /// historic baseline so wash-trades vs. organic meta climbs can be verified in one click.
    pub(super) fn render_pending_price_spike_strip(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        outer_w: f32,
        div_rate: f64,
    ) {
        let lang = state.config.language;
        let Some(spike) = state.pending_price_spikes.first() else {
            return;
        };
        let total_pending = state.pending_price_spikes.len();
        let w = outer_w.max(320.0);
        let mut action_decision: Option<(String, bool)> = None;

        let frame_resp = ui.allocate_ui_with_layout(
            Vec2::new(w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.set_min_width(w);
                ui.set_max_width(w);
                egui::Frame::new()
                    .fill(Color32::from_rgb(20, 22, 30))
                    .corner_radius(CornerRadius::same(3))
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(214, 166, 72, 138),
                    ))
                    .inner_margin(Margin {
                        left: 16,
                        right: 12,
                        top: 8,
                        bottom: 8,
                    })
                    .show(ui, |ui| {
                        let inner_w = ui.available_width().max(260.0);
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);

                        let paint_gate_btn = |ui: &mut egui::Ui,
                                              label: &str,
                                              min_size: Vec2,
                                              fg_col: Color32,
                                              border_col: Color32,
                                              hover_border: Color32,
                                              tip: &str|
                         -> bool {
                            let galley = ui.painter().layout_no_wrap(
                                label.to_string(),
                                Self::font_semibold(11.0),
                                fg_col,
                            );
                            let sz = Vec2::new(
                                (galley.size().x + 18.0).max(min_size.x).ceil(),
                                min_size.y,
                            );
                            let (rect, resp) = ui.allocate_exact_size(sz, egui::Sense::click());
                            let hov = resp.hovered();
                            let down = resp.is_pointer_button_down_on();
                            if hov {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let fill = if down {
                                Color32::from_rgb(28, 32, 42)
                            } else if hov {
                                BG_HOVER
                            } else {
                                BG_CARD_ALT
                            };
                            let stroke_c = if hov || down { hover_border } else { border_col };
                            let p = ui.painter();
                            p.rect(
                                rect,
                                CornerRadius::same(4),
                                fill,
                                Stroke::new(1.0_f32, stroke_c),
                                egui::StrokeKind::Inside,
                            );
                            let gx = (rect.center().x - galley.size().x * 0.5).round();
                            let gy = (rect.center().y - galley.size().y * 0.5).round();
                            p.galley(egui::pos2(gx, gy), galley, fg_col);
                            let clicked = resp.clicked();
                            resp.on_hover_text(tip);
                            clicked
                        };

                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, 36.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;

                                if paint_gate_btn(
                                    ui,
                                    t(lang, "snapshots.spike_keep_historic"),
                                    Vec2::new(100.0, 26.0),
                                    TEXT_PRIMARY,
                                    BORDER_STRONG,
                                    ACCENT_RED,
                                    t(lang, "snapshots.spike_keep_historic_tip"),
                                ) {
                                    action_decision = Some((spike.item_key.clone(), false));
                                }

                                if paint_gate_btn(
                                    ui,
                                    t(lang, "snapshots.spike_confirm_organic"),
                                    Vec2::new(116.0, 26.0),
                                    ACCENT_GOLD,
                                    ACCENT_GOLD_DIM,
                                    ACCENT_GOLD,
                                    t(lang, "snapshots.spike_confirm_organic_tip"),
                                ) {
                                    action_decision = Some((spike.item_key.clone(), true));
                                }

                                if inner_w >= 680.0 {
                                    ui.add_space(4.0);
                                    render_spike_verification_graph(ui, lang, spike, div_rate);
                                    ui.add_space(4.0);
                                }

                                let rem_w = ui.available_width().max(120.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(rem_w, 36.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        self.icons.paint_icon(ui, &spike.icon, 24.0);
                                        let txt_w = ui.available_width().max(80.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(txt_w, 36.0),
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.set_max_width(txt_w);
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                let queue_tag = if total_pending > 1 {
                                                    format!(" (1/{total_pending})")
                                                } else {
                                                    String::new()
                                                };
                                                let var_tag = if spike.variant_label.is_empty() {
                                                    String::new()
                                                } else {
                                                    format!(" [{}]", spike.variant_label)
                                                };
                                                let qty_s = spike.quantity.to_string();
                                                let cat_disp = t_category(lang, &spike.category);
                                                let line1 = tf(
                                                    lang,
                                                    "snapshots.spike_strip_line1",
                                                    &[
                                                        ("queue", &queue_tag),
                                                        ("qty", &qty_s),
                                                        ("name", &spike.name),
                                                        ("var", &var_tag),
                                                        ("cat", &cat_disp),
                                                    ],
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(line1)
                                                            .font(Self::font_semibold(11.5))
                                                            .color(ACCENT_GOLD),
                                                    )
                                                    .truncate(),
                                                );

                                                let hist_s = format_chaos_or_div(
                                                    spike.historic_unit_chaos,
                                                    div_rate,
                                                );
                                                let spiked_s = format_chaos_or_div(
                                                    spike.spiked_unit_chaos,
                                                    div_rate,
                                                );
                                                let jump_s = format_chaos_or_div(
                                                    spike.stack_jump_chaos,
                                                    div_rate,
                                                );
                                                let line2 = tf(
                                                    lang,
                                                    "snapshots.spike_strip_line2",
                                                    &[
                                                        ("hist", &hist_s),
                                                        ("spiked", &spiked_s),
                                                        ("jump", &jump_s),
                                                        ("reason", &spike.reason_summary),
                                                    ],
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(line2)
                                                            .font(Self::font_mono(10.5))
                                                            .color(TEXT_SECONDARY),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    })
            },
        );

        let r = frame_resp.inner.response.rect;
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(r.left() + 1.0, r.top() + 4.0),
                egui::pos2(r.left() + 4.0, r.bottom() - 4.0),
            ),
            CornerRadius::same(2),
            ACCENT_GOLD,
        );

        if let Some((item_key, confirm_organic)) = action_decision {
            self.handle.send(TrackerCommand::ResolvePriceSpike {
                item_key,
                confirm_organic,
            });
        }
    }

}
