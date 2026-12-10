//! Overview KPI cards (Net Worth, Active Goal, Last Snapshot), adaptive typography fitting, and FX Watchdog.

use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct BuildApproxCardInfo {
    pub(super) total_chaos: f64,
    pub(super) div_rate: f64,
    pub(super) priced: usize,
    pub(super) total: usize,
    pub(super) gear_chaos: f64,
    pub(super) gear_priced: usize,
    pub(super) gear_total: usize,
    pub(super) gems_chaos: f64,
    pub(super) gems_priced: usize,
    pub(super) gems_total: usize,
    pub(super) viscera_chaos: f64,
    pub(super) viscera_priced: usize,
    pub(super) viscera_total: usize,
}


/// Returns the largest crisp 0.5pt font size in `[min_sz, max_sz]` where `text`
/// fits within `max_w` on a single line (1 layout call on the common fast path).
pub(super) fn fit_single_font_size(
    painter: &egui::Painter,
    text: &str,
    make_font: impl Fn(f32) -> FontId,
    max_w: f32,
    max_sz: f32,
    min_sz: f32,
) -> (f32, f32) {
    let target_w = max_w.max(1.0);
    let measure = |sz: f32| -> f32 {
        painter
            .layout_no_wrap(text.to_string(), make_font(sz), TEXT_PRIMARY)
            .size()
            .x
            .ceil()
    };
    let w_max = measure(max_sz);
    if w_max <= target_w || max_sz <= min_sz {
        return (max_sz, w_max);
    }
    let est = ((max_sz * (target_w / w_max)) * 2.0).floor() * 0.5;
    let mut sz = est.clamp(min_sz, max_sz);
    let mut w = measure(sz);
    while w > target_w && sz > min_sz {
        sz = (sz - 0.5).max(min_sz);
        w = measure(sz);
    }
    while sz + 0.5 <= max_sz {
        let next_w = measure(sz + 0.5);
        if next_w <= target_w {
            sz += 0.5;
            w = next_w;
        } else {
            break;
        }
    }
    (sz, w)
}

/// Returns the largest crisp 0.5pt font size in `[min_sz, max_sz]` where `left`
/// and `right` (sized symmetrically) plus `extra_w` fit within `max_w`.
/// Returns `(font_sz, left_w, right_w)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn fit_paired_font_size(
    painter: &egui::Painter,
    left: &str,
    right: &str,
    extra_w: f32,
    max_w: f32,
    make_font: impl Fn(f32) -> FontId,
    max_sz: f32,
    min_sz: f32,
) -> (f32, f32, f32) {
    let target_w = max_w.max(1.0);
    let measure_pair = |sz: f32| -> (f32, f32) {
        let f = make_font(sz);
        let lw = if left.is_empty() {
            0.0
        } else {
            painter
                .layout_no_wrap(left.to_string(), f.clone(), TEXT_PRIMARY)
                .size()
                .x
                .ceil()
        };
        let rw = if right.is_empty() {
            0.0
        } else {
            painter
                .layout_no_wrap(right.to_string(), f, TEXT_PRIMARY)
                .size()
                .x
                .ceil()
        };
        (lw, rw)
    };
    let (lw_max, rw_max) = measure_pair(max_sz);
    let sum_max = lw_max + rw_max;
    if sum_max + extra_w <= target_w || sum_max <= 0.0 || max_sz <= min_sz {
        return (max_sz, lw_max, rw_max);
    }
    let avail_text = (target_w - extra_w).max(16.0);
    let est = ((max_sz * (avail_text / sum_max)) * 2.0).floor() * 0.5;
    let mut sz = est.clamp(min_sz, max_sz);
    let (mut lw, mut rw) = measure_pair(sz);
    while lw + rw + extra_w > target_w && sz > min_sz {
        sz = (sz - 0.5).max(min_sz);
        (lw, rw) = measure_pair(sz);
    }
    while sz + 0.5 <= max_sz {
        let (nlw, nrw) = measure_pair(sz + 0.5);
        if nlw + nrw + extra_w <= target_w {
            sz += 0.5;
            lw = nlw;
            rw = nrw;
        } else {
            break;
        }
    }
    (sz, lw, rw)
}

/// Lays out a Path of Exile item name in `Fontin SmallCaps` (`font_poe_smallcaps`) inside
/// `(max_w, max_h)`: prefers a single scaled line from `21.0pt` down to `13.0pt`, then wraps
/// cleanly onto 2 tight word-broken lines (`12.5pt` down to `10.0pt`) for very long names so
/// nothing gets clipped or overflows the card bounds.
pub(super) fn layout_poe_smallcaps_fitted_name(
    painter: &egui::Painter,
    text: &str,
    color: Color32,
    max_w: f32,
    max_h: f32,
) -> std::sync::Arc<egui::Galley> {
    let target_w = max_w.max(32.0);
    let (single_sz, single_w) = fit_single_font_size(
        painter,
        text,
        PoeWealthApp::font_poe_smallcaps,
        target_w,
        21.0,
        13.0,
    );
    if single_w <= target_w {
        return painter.layout_no_wrap(
            text.to_string(),
            PoeWealthApp::font_poe_smallcaps(single_sz),
            color,
        );
    }
    for &sz in &[12.5_f32, 12.0, 11.5, 11.0, 10.5, 10.0] {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat {
                font_id: PoeWealthApp::font_poe_smallcaps(sz),
                color,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: target_w,
            max_rows: usize::MAX,
            break_anywhere: false,
            overflow_character: None,
        };
        let g = painter.layout_job(job);
        if g.rows.len() <= 2 && g.size().x <= target_w + 0.5 && g.size().y <= max_h {
            return g;
        }
    }
    let mut fallback = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: PoeWealthApp::font_poe_smallcaps(10.5),
            color,
            ..Default::default()
        },
    );
    fallback.wrap = egui::text::TextWrapping {
        max_width: target_w,
        max_rows: 2,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(fallback)
}

pub(super) fn render_net_worth_kpi_card(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    width: f32,
    value: &str,
    sub: &str,
    build_approx: Option<BuildApproxCardInfo>,
) {
    column_card(ui, width, 104.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner_w = ui.available_width();
        let col_gap = 10.0_f32;

        let build_info = build_approx.map(|b| {
            let mid_c = b.total_chaos;
            let dr = b.div_rate.max(20.0);
            let hi_div = mid_c / dr;
            let lo_div = (mid_c * 0.85) / dr;
            let approx_str = if hi_div >= 10.0 {
                format!("~{:.0} div", hi_div.round())
            } else if hi_div >= 1.0 {
                format!("~{hi_div:.1} div")
            } else {
                format!("~{:.0}c", mid_c.round())
            };
            let range_txt = if hi_div >= 2.0 {
                format!("{:.0}-{:.0} div (-15%)", lo_div.round(), hi_div.round())
            } else {
                format!(
                    "{:.0}-{:.0}c (-15%)",
                    (mid_c * 0.85).round(),
                    mid_c.round()
                )
            };
            let mut breakdown_lines = String::new();
            if b.gems_total > 0 || b.viscera_total > 0 {
                let gv = format_chaos_or_div(b.gear_chaos, dr);
                let gp = b.gear_priced.to_string();
                let gt = b.gear_total.to_string();
                breakdown_lines.push_str(&tf(
                    lang,
                    "overview.equipped_gear_line",
                    &[("val", &gv), ("priced", &gp), ("total", &gt)],
                ));
                if b.gems_total > 0 {
                    let mv = format_chaos_or_div(b.gems_chaos, dr);
                    let mp = b.gems_priced.to_string();
                    let mt = b.gems_total.to_string();
                    breakdown_lines.push_str(&tf(
                        lang,
                        "overview.equipped_gems_line",
                        &[("val", &mv), ("priced", &mp), ("total", &mt)],
                    ));
                }
                if b.viscera_total > 0 {
                    let vv = format_chaos_or_div(b.viscera_chaos, dr);
                    let vp = b.viscera_priced.to_string();
                    let vt = b.viscera_total.to_string();
                    breakdown_lines.push_str(&tf(
                        lang,
                        "overview.equipped_viscera_line",
                        &[("val", &vv), ("priced", &vp), ("total", &vt)],
                    ));
                }
            }
            let p_s = b.priced.to_string();
            let t_s = b.total.to_string();
            let hi_s = format!("{hi_div:.1}");
            let ch_s = format!("{mid_c:.0}");
            let lo_r = format!("{lo_div:.0}");
            let hi_r = format!("{hi_div:.0}");
            let tip = tf(
                lang,
                "overview.build_approx_tip",
                &[
                    ("priced", &p_s),
                    ("total", &t_s),
                    ("breakdown", &breakdown_lines),
                    ("hi_div", &hi_s),
                    ("chaos", &ch_s),
                    ("lo", &lo_r),
                    ("hi", &hi_r),
                ],
            );
            (approx_str, range_txt, tip)
        });

        // Row 1 (`16px`): identical font, size, Y position, and color on both sides
        let (r1, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        let nw_hdr = t(lang, "overview.net_worth");
        let build_hdr = t(lang, "overview.build_price_approx");
        if build_info.is_some() {
            let (hdr_sz, left_hdr_meas, right_hdr_meas) = fit_paired_font_size(
                p,
                nw_hdr,
                build_hdr,
                col_gap,
                inner_w,
                PoeWealthApp::font_semibold,
                10.0,
                8.0,
            );
            let hdr_font = PoeWealthApp::font_semibold(hdr_sz);
            let (left_hdr_w, right_hdr_w) = if left_hdr_meas + right_hdr_meas + col_gap <= inner_w {
                (left_hdr_meas + 2.0, right_hdr_meas + 2.0)
            } else {
                let rw = right_hdr_meas.min((inner_w * 0.58).floor());
                ((inner_w - rw - 6.0).max(44.0), rw)
            };
            p.with_clip_rect(egui::Rect::from_min_size(
                r1.min,
                Vec2::new(left_hdr_w, 16.0),
            ))
            .text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                nw_hdr,
                hdr_font.clone(),
                TEXT_MUTED,
            );
            let r1_right = egui::Rect::from_min_max(
                egui::pos2(
                    (r1.right() - right_hdr_w).max(r1.left() + left_hdr_w),
                    r1.top(),
                ),
                r1.max,
            );
            p.with_clip_rect(r1_right).text(
                egui::pos2(r1.right(), r1.center().y),
                egui::Align2::RIGHT_CENTER,
                build_hdr,
                hdr_font,
                TEXT_MUTED,
            );
        } else {
            let (hdr_sz, _) = fit_single_font_size(
                p,
                nw_hdr,
                PoeWealthApp::font_semibold,
                inner_w,
                10.0,
                8.0,
            );
            p.with_clip_rect(r1).text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                nw_hdr,
                PoeWealthApp::font_semibold(hdr_sz),
                TEXT_MUTED,
            );
        }

        ui.add_space(8.0);

        // Row 2 (`28px`): identical font, size, Y position, and ACCENT_GOLD color on both sides.
        // Scales both numbers down symmetrically together whenever needed so large values always fit.
        let (r2, _) = ui.allocate_exact_size(Vec2::new(inner_w, 28.0), egui::Sense::hover());
        let p = ui.painter();
        let mut hover_right_w = 0.0_f32;
        if let Some((approx_str, _, _)) = &build_info {
            let (val_font_sz, left_val_w, right_val_w) = fit_paired_font_size(
                p,
                value,
                approx_str,
                col_gap,
                inner_w,
                PoeWealthApp::font_mono_bold,
                21.0,
                9.5,
            );
            let val_font = PoeWealthApp::font_mono_bold(val_font_sz);
            let (left_w, right_w) = if left_val_w + right_val_w + col_gap <= inner_w {
                (left_val_w + 2.0, right_val_w + 2.0)
            } else {
                let rw = right_val_w.min((inner_w * 0.48).floor());
                ((inner_w - rw - 6.0).max(48.0), rw)
            };
            hover_right_w = hover_right_w.max(right_w);
            p.with_clip_rect(egui::Rect::from_min_size(r2.min, Vec2::new(left_w, 28.0)))
                .text(
                    egui::pos2(r2.left(), r2.center().y),
                    egui::Align2::LEFT_CENTER,
                    value,
                    val_font.clone(),
                    ACCENT_GOLD,
                );
            let r2_right = egui::Rect::from_min_max(
                egui::pos2((r2.right() - right_w).max(r2.left() + left_w), r2.top()),
                r2.max,
            );
            p.with_clip_rect(r2_right).text(
                egui::pos2(r2.right(), r2.center().y),
                egui::Align2::RIGHT_CENTER,
                approx_str,
                val_font,
                ACCENT_GOLD,
            );
        } else {
            let (val_font_sz, _) = fit_single_font_size(
                p,
                value,
                PoeWealthApp::font_mono_bold,
                inner_w,
                21.0,
                10.0,
            );
            p.with_clip_rect(r2).text(
                egui::pos2(r2.left(), r2.center().y),
                egui::Align2::LEFT_CENTER,
                value,
                PoeWealthApp::font_mono_bold(val_font_sz),
                ACCENT_GOLD,
            );
        }

        ui.add_space(6.0);

        // Row 3 (`16px`): identical font, size, Y position, and TEXT_SECONDARY color on both sides.
        let (r3, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        if let Some((_, range_txt, tip)) = &build_info {
            let mut left_sub = sub.to_string();
            let (mut sub_font_sz, mut left_sub_w, mut right_sub_w) = fit_paired_font_size(
                p,
                &left_sub,
                range_txt,
                col_gap,
                inner_w,
                FontId::proportional,
                11.0,
                9.5,
            );
            if left_sub_w + right_sub_w + col_gap > inner_w {
                left_sub = sub.replace(" valued stacks", " stacks");
                (sub_font_sz, left_sub_w, right_sub_w) = fit_paired_font_size(
                    p,
                    &left_sub,
                    range_txt,
                    6.0,
                    inner_w,
                    FontId::proportional,
                    11.0,
                    8.5,
                );
            }
            let sub_font = FontId::proportional(sub_font_sz);
            let (left_w, right_w) = if left_sub_w + right_sub_w + 6.0 <= inner_w {
                (left_sub_w + 2.0, right_sub_w + 2.0)
            } else {
                let rw = right_sub_w.min((inner_w * 0.50).floor());
                ((inner_w - rw - 6.0).max(48.0), rw)
            };
            hover_right_w = hover_right_w.max(right_w).max(118.0);
            let mut left_job = egui::text::LayoutJob::single_section(
                left_sub,
                egui::TextFormat {
                    font_id: sub_font.clone(),
                    color: TEXT_SECONDARY,
                    ..Default::default()
                },
            );
            left_job.wrap = egui::text::TextWrapping {
                max_width: left_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let left_g = p.layout_job(left_job);
            let left_y = (r3.center().y - left_g.size().y * 0.5).round();
            p.with_clip_rect(egui::Rect::from_min_size(r3.min, Vec2::new(left_w, 16.0)))
                .galley(egui::pos2(r3.left(), left_y), left_g, TEXT_SECONDARY);
            let r3_right = egui::Rect::from_min_max(
                egui::pos2((r3.right() - right_w).max(r3.left() + left_w), r3.top()),
                r3.max,
            );
            p.with_clip_rect(r3_right).text(
                egui::pos2(r3.right(), r3.center().y),
                egui::Align2::RIGHT_CENTER,
                range_txt,
                sub_font,
                TEXT_SECONDARY,
            );
            let hit = egui::Rect::from_min_max(
                egui::pos2((r1.right() - hover_right_w).max(r1.center().x), r1.top()),
                r3.max,
            );
            ui.interact(
                hit,
                ui.id().with("overview_build_approx_hover"),
                egui::Sense::hover(),
            )
            .on_hover_text(tip);
        } else {
            let (sub_font_sz, _) = fit_single_font_size(
                p,
                sub,
                FontId::proportional,
                inner_w,
                11.0,
                9.0,
            );
            let mut sub_job = egui::text::LayoutJob::single_section(
                sub.to_string(),
                egui::TextFormat {
                    font_id: FontId::proportional(sub_font_sz),
                    color: TEXT_SECONDARY,
                    ..Default::default()
                },
            );
            sub_job.wrap = egui::text::TextWrapping {
                max_width: inner_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let sub_g = p.layout_job(sub_job);
            let sub_y = (r3.center().y - sub_g.size().y * 0.5).round();
            p.with_clip_rect(r3)
                .galley(egui::pos2(r3.left(), sub_y), sub_g, TEXT_SECONDARY);
        }
    });
}

pub(super) fn format_kpi_eta_caps(lang: AppLanguage, hours: f64) -> String {
    if hours <= 0.01 {
        return t(lang, "overview.goal_affordable").to_string();
    }
    let total_mins = (hours * 60.0).round() as u64;
    if total_mins < 60 {
        let ms = total_mins.max(1).to_string();
        return tf(lang, "overview.goal_eta_m", &[("m", &ms)]);
    }
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h < 48 {
        let hs = h.to_string();
        if m == 0 {
            tf(lang, "overview.goal_eta_h", &[("h", &hs)])
        } else {
            let ms = m.to_string();
            tf(lang, "overview.goal_eta_hm", &[("h", &hs), ("m", &ms)])
        }
    } else {
        let d = (hours / 24.0).round().max(1.0) as u64;
        if d == 1 {
            t(lang, "overview.goal_eta_1d").to_string()
        } else {
            let ds = d.to_string();
            tf(lang, "overview.goal_eta_days", &[("d", &ds)])
        }
    }
}

pub(super) struct ActiveGoalCardInfo {
    pub(super) name: String,
    pub(super) icon: String,
    name_color: Color32,
    header_right: String,
    pct_label: String,
    ratio_label: String,
    pub(super) progress: f32,
    affordable: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_active_goal_card_info(
    lang: AppLanguage,
    goal: &TrackedGoal,
    unit_val: f64,
    cur_val: f64,
    div_rate: f64,
    base_unit_sfx: &str,
    history: &[NetWorthPoint],
    rate_per_hour: f64,
    fallback_change_7d: Option<f64>,
) -> ActiveGoalCardInfo {
    let target_val = unit_val * goal.target_qty.max(1) as f64;
    let eta = estimate_goal_eta(target_val, cur_val, history, rate_per_hour);
    let progress = if target_val > 0.0 {
        (cur_val / target_val).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let affordable = target_val > 0.0 && cur_val >= target_val;
    let header_right = if affordable {
        t(lang, "overview.goal_affordable").to_string()
    } else if let Some(hrs) = eta.eta_hours {
        format_kpi_eta_caps(lang, hrs)
    } else if let Some(p) = fallback_change_7d.filter(|p| p.abs() >= 0.5) {
        let sign = if p > 0.0 { "+" } else { "" };
        format!("7D {sign}{p:.0}%")
    } else {
        String::new()
    };
    let pct = if affordable {
        100u32
    } else {
        (progress * 100.0).round().min(99.0) as u32
    };
    let pct_s = pct.to_string();
    let pct_label = tf(lang, "overview.goal_pct_done", &[("pct", &pct_s)]);
    let ratio_label = if target_val <= 0.0 {
        "--".to_string()
    } else if target_val >= div_rate * 0.95 {
        let cur_d = cur_val / div_rate;
        let tgt_d = target_val / div_rate;
        if tgt_d >= 100.0 {
            format!(
                "{} / {} div",
                crate::tracker::format_grouped_int(cur_d),
                crate::tracker::format_grouped_int(tgt_d)
            )
        } else {
            format!("{cur_d:.1} / {tgt_d:.1} div")
        }
    } else {
        format!(
            "{} / {} {base_unit_sfx}",
            crate::tracker::format_grouped_int(cur_val),
            crate::tracker::format_grouped_int(target_val)
        )
    };
    let (rarity_col, _, _) = poe_rarity_palette(goal.effective_item_class());
    let name_display = if goal.target_qty > 1 {
        format!("{}x {}", goal.target_qty, goal.name)
    } else {
        goal.name.clone()
    };
    ActiveGoalCardInfo {
        name: name_display,
        icon: goal.icon.clone(),
        name_color: rarity_col,
        header_right,
        pct_label,
        ratio_label,
        progress,
        affordable,
    }
}

/// Shared static 104px `ACTIVE GOAL` KPI card for both PoE 1 (live pinned goal + progress bar + ETA)
/// and PoE 2 (matching empty/ready state), aligned pixel-for-pixel with `NET WORTH` and `LAST SNAPSHOT`.
pub(super) fn render_active_goal_kpi_card(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    icons: Option<&mut IconCache>,
    width: f32,
    goal: Option<&ActiveGoalCardInfo>,
    accent: Color32,
) {
    column_card(ui, width, 104.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner_w = ui.available_width();
        let active_goal_hdr = t(lang, "overview.active_goal");

        if let Some(g) = goal {
            // Row 1 (`16px`): ALL-CAPS `ACTIVE GOAL` left | ALL-CAPS `ETA ~...` (or `AFFORDABLE`) right
            let (r1, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
            let p = ui.painter();
            if g.header_right.is_empty() {
                let (hdr_sz, _) = fit_single_font_size(
                    p,
                    active_goal_hdr,
                    PoeWealthApp::font_semibold,
                    inner_w,
                    10.0,
                    8.0,
                );
                p.with_clip_rect(r1).text(
                    egui::pos2(r1.left(), r1.center().y),
                    egui::Align2::LEFT_CENTER,
                    active_goal_hdr,
                    PoeWealthApp::font_semibold(hdr_sz),
                    TEXT_MUTED,
                );
            } else {
                let (hdr_sz, left_hdr_w, right_hdr_w) = fit_paired_font_size(
                    p,
                    active_goal_hdr,
                    &g.header_right,
                    8.0,
                    inner_w,
                    PoeWealthApp::font_semibold,
                    10.0,
                    8.0,
                );
                let hdr_font = PoeWealthApp::font_semibold(hdr_sz);
                let (lw, rw) = if left_hdr_w + right_hdr_w + 8.0 <= inner_w {
                    (left_hdr_w + 2.0, right_hdr_w + 2.0)
                } else {
                    let r = right_hdr_w.min((inner_w * 0.52).floor());
                    ((inner_w - r - 6.0).max(44.0), r)
                };
                p.with_clip_rect(egui::Rect::from_min_size(r1.min, Vec2::new(lw, 16.0)))
                    .text(
                        egui::pos2(r1.left(), r1.center().y),
                        egui::Align2::LEFT_CENTER,
                        active_goal_hdr,
                        hdr_font.clone(),
                        TEXT_MUTED,
                    );
                let r1_right = egui::Rect::from_min_max(
                    egui::pos2((r1.right() - rw).max(r1.left() + lw), r1.top()),
                    r1.max,
                );
                p.with_clip_rect(r1_right).text(
                    egui::pos2(r1.right(), r1.center().y),
                    egui::Align2::RIGHT_CENTER,
                    &g.header_right,
                    hdr_font,
                    if g.affordable { ACCENT_GREEN } else { TEXT_MUTED },
                );
            }

            ui.add_space(8.0);

            // Row 2 (`28px`): Large 26px item icon + authentic PoE Fontin SmallCaps name
            // (scales single-line 21pt -> 13pt, then wraps cleanly onto 2 tight lines for long names)
            let (r2, _) = ui.allocate_exact_size(Vec2::new(inner_w, 28.0), egui::Sense::hover());
            let mut text_left = r2.left();
            if let Some(ic) = icons {
                if !g.icon.is_empty() {
                    let icon_sz = 26.0_f32;
                    let icon_r = egui::Rect::from_min_size(
                        egui::pos2(r2.left(), (r2.center().y - icon_sz * 0.5).round()),
                        Vec2::splat(icon_sz),
                    );
                    ic.paint_icon_in_rect(ui.painter(), icon_r, &g.icon);
                    text_left = icon_r.right() + 8.0;
                }
            }
            let name_max_w = (r2.right() - text_left).max(40.0);
            let p = ui.painter();
            let name_galley =
                layout_poe_smallcaps_fitted_name(p, &g.name, g.name_color, name_max_w, 29.5);
            let name_y = if name_galley.mesh_bounds.is_positive() {
                (r2.center().y
                    - (name_galley.mesh_bounds.top() + name_galley.mesh_bounds.bottom()) * 0.5)
                    .round()
            } else {
                (r2.center().y - name_galley.size().y * 0.5).round()
            };
            p.with_clip_rect(egui::Rect::from_min_max(
                egui::pos2(text_left, r2.top() - 2.0),
                egui::pos2(r2.right(), r2.bottom() + 2.0),
            ))
            .galley(egui::pos2(text_left, name_y), name_galley, g.name_color);

            ui.add_space(6.0);

            // Row 3 (`16px`): `XX% done` left | optical-midline progress bar | `current / target div` right
            let (r3, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
            let p = ui.painter();
            let pct_col = if g.affordable {
                ACCENT_GREEN
            } else {
                TEXT_SECONDARY
            };
            let (mut sub_sz, left_w, right_w) = fit_paired_font_size(
                p,
                &g.pct_label,
                &g.ratio_label,
                40.0, // 24px minimum progress bar + 16px side gaps
                inner_w,
                FontId::proportional,
                11.0,
                9.0,
            );
            if left_w + right_w + 40.0 > inner_w {
                (sub_sz, _, _) = fit_paired_font_size(
                    p,
                    &g.pct_label,
                    &g.ratio_label,
                    8.0,
                    inner_w,
                    FontId::proportional,
                    9.5,
                    8.5,
                );
            }
            let sub_font = FontId::proportional(sub_sz);
            let left_g = p.layout_no_wrap(g.pct_label.clone(), sub_font.clone(), pct_col);
            let right_g = p.layout_no_wrap(g.ratio_label.clone(), sub_font, TEXT_SECONDARY);
            let actual_left_w = left_g.size().x;
            let actual_right_w = right_g.size().x;

            let left_y = (r3.center().y - left_g.size().y * 0.5).round();
            let right_y = (r3.center().y - right_g.size().y * 0.5).round();
            let optical_cy = if left_g.mesh_bounds.is_positive() {
                (left_y + (left_g.mesh_bounds.top() + left_g.mesh_bounds.bottom()) * 0.5).round()
            } else {
                r3.center().y.round()
            };

            let (left_clip_w, right_clip_w) = if actual_left_w + actual_right_w + 8.0 <= inner_w {
                (actual_left_w + 2.0, actual_right_w + 2.0)
            } else {
                let rw = actual_right_w.min((inner_w * 0.58).floor());
                ((inner_w - rw - 6.0).max(36.0), rw)
            };
            p.with_clip_rect(egui::Rect::from_min_size(r3.min, Vec2::new(left_clip_w, 16.0)))
                .galley(egui::pos2(r3.left(), left_y), left_g, pct_col);
            let r3_right = egui::Rect::from_min_max(
                egui::pos2((r3.right() - right_clip_w).max(r3.left() + left_clip_w), r3.top()),
                r3.max,
            );
            p.with_clip_rect(r3_right).galley(
                egui::pos2((r3.right() - actual_right_w).round(), right_y),
                right_g,
                TEXT_SECONDARY,
            );

            let bar_l = (r3.left() + actual_left_w + 8.0).round();
            let bar_r = (r3.right() - actual_right_w - 8.0).round();
            if bar_r - bar_l >= 16.0 {
                let bar_rect = egui::Rect::from_min_max(
                    egui::pos2(bar_l, optical_cy - 2.0),
                    egui::pos2(bar_r, optical_cy + 2.0),
                );
                p.rect_filled(bar_rect, CornerRadius::same(2), BORDER_SUBTLE);
                let fill_w = (bar_rect.width() * g.progress.clamp(0.0, 1.0))
                    .max(if g.progress > 0.005 { 3.0 } else { 0.0 });
                if fill_w > 0.0 {
                    p.rect_filled(
                        egui::Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, 4.0)),
                        CornerRadius::same(2),
                        if g.affordable { ACCENT_GREEN } else { accent },
                    );
                }
            }
        } else {
            // Row 1 (`16px`): ALL-CAPS `ACTIVE GOAL`
            let (r1, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
            let (hdr_sz, _) = fit_single_font_size(
                ui.painter(),
                active_goal_hdr,
                PoeWealthApp::font_semibold,
                inner_w,
                10.0,
                8.0,
            );
            ui.painter().with_clip_rect(r1).text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                active_goal_hdr,
                PoeWealthApp::font_semibold(hdr_sz),
                TEXT_MUTED,
            );
            ui.add_space(8.0);
            // Row 2 (`28px`): `None` at 21pt matching sibling cards
            let (r2, _) = ui.allocate_exact_size(Vec2::new(inner_w, 28.0), egui::Sense::hover());
            ui.painter().with_clip_rect(r2).text(
                egui::pos2(r2.left(), r2.center().y),
                egui::Align2::LEFT_CENTER,
                t(lang, "common.none"),
                PoeWealthApp::font_mono_bold(21.0),
                TEXT_MUTED,
            );
            ui.add_space(6.0);
            // Row 3 (`16px`): Guidance prompt aligned on `r3.center().y`
            let (r3, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
            let p = ui.painter();
            let empty_msg = t(lang, "overview.goal_pin_hint");
            let (sub_sz, _) = fit_single_font_size(
                p,
                empty_msg,
                FontId::proportional,
                inner_w,
                11.0,
                9.0,
            );
            let mut sub_job = egui::text::LayoutJob::single_section(
                empty_msg.to_string(),
                egui::TextFormat {
                    font_id: FontId::proportional(sub_sz),
                    color: TEXT_SECONDARY,
                    ..Default::default()
                },
            );
            sub_job.wrap = egui::text::TextWrapping {
                max_width: inner_w,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let sub_g = p.layout_job(sub_job);
            let sub_y = (r3.center().y - sub_g.size().y * 0.5).round();
            p.with_clip_rect(r3)
                .galley(egui::pos2(r3.left(), sub_y), sub_g, TEXT_SECONDARY);
        }
    });
}

/// Paints a static, non-expanding `FX` indicator pill (hover-only, zero geometry growth on hover)
/// with `StrokeKind::Inside` so it aligns on the exact same pixel grid as adjacent controls.
pub(super) fn render_fx_pill(
    ui: &mut egui::Ui,
    size: Vec2,
    font_size: f32,
    rounding: u8,
    force_highlight: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let hovered = resp.hovered() || force_highlight;
    let fill = if hovered {
        Color32::from_rgb(42, 34, 21)
    } else {
        Color32::from_rgb(29, 24, 16)
    };
    let border = if hovered {
        ACCENT_GOLD
    } else {
        ACCENT_GOLD_DIM
    };
    let text_col = if hovered { ACCENT_GOLD } else { ACCENT_AMBER };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(rounding), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(rounding),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "FX",
        PoeWealthApp::font_semibold(font_size),
        text_col,
    );
    resp
}

/// Renders the structured currency-shift scorecard body using real `Divine Orb` and `Chaos Orb`
/// icons, fixed right-aligned delta columns, and a 2-line summary.
pub(super) fn render_fx_watchdog_card_contents(
    icons: &mut IconCache,
    ui: &mut egui::Ui,
    state: &TrackerState,
    wd: &crate::tracker::SnapshotWatchdogNotice,
    card_w: f32,
) {
    let lang = state.config.language;
    ui.set_min_width(card_w);
    ui.set_max_width(card_w);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t(lang, "overview.fx_title"))
                .font(PoeWealthApp::font_semibold(10.0))
                .color(ACCENT_GOLD),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(t(lang, "overview.fx_subtitle"))
                    .font(FontId::proportional(9.5))
                    .color(TEXT_MUTED),
            );
        });
    });
    ui.add_space(5.0);

    let div_url = state.prices.currency_icon_url("Divine Orb");
    let chaos_url = state.prices.currency_icon_url("Chaos Orb");

    let mut render_metric_row = |icon_url: &str,
                                 label: &str,
                                 pair_txt: String,
                                 badge_txt: String,
                                 badge_col: Color32| {
        ui.allocate_ui_with_layout(
            Vec2::new(card_w, 20.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(76.0, 20.0),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.label(
                            RichText::new(badge_txt)
                                .font(PoeWealthApp::font_mono_bold(11.0))
                                .color(badge_col),
                        );
                    },
                );
                ui.add_space(10.0);
                ui.label(
                    RichText::new(pair_txt)
                        .font(PoeWealthApp::font_mono(10.5))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    icons.paint_icon(ui, icon_url, 16.0);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(label)
                            .font(FontId::proportional(11.0))
                            .color(TEXT_SECONDARY),
                    );
                });
            },
        );
    };

    render_metric_row(
        &div_url,
        t(lang, "overview.fx_one_div"),
        format!("{:.1}c -> {:.1}c", wd.prev_divine_rate, wd.curr_divine_rate),
        format!("{:+.1}%", wd.divine_rate_pct),
        ACCENT_AMBER,
    );
    render_metric_row(
        &chaos_url,
        t(lang, "overview.fx_chaos_total"),
        format!(
            "{}c -> {}c",
            crate::tracker::format_grouped_int(wd.prev_chaos),
            crate::tracker::format_grouped_int(wd.curr_chaos)
        ),
        format!("{}c", crate::tracker::format_signed_grouped_int(wd.chaos_delta)),
        if wd.chaos_delta >= 0.0 {
            ACCENT_GREEN
        } else {
            ACCENT_RED
        },
    );
    render_metric_row(
        &div_url,
        t(lang, "overview.fx_buying_power"),
        format!("{:.1}d -> {:.1}d", wd.prev_total_div, wd.curr_total_div),
        format!("{:+.1} div", wd.real_div_delta),
        if wd.real_div_delta >= 0.0 {
            ACCENT_GREEN
        } else {
            ACCENT_RED
        },
    );

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(3.0);
    ui.add(
        egui::Label::new(
            RichText::new(&wd.summary_lines[0])
                .font(FontId::proportional(11.0))
                .color(TEXT_PRIMARY),
        )
        .wrap(),
    );
    ui.add(
        egui::Label::new(
            RichText::new(&wd.summary_lines[1])
                .font(FontId::proportional(11.0))
                .color(ACCENT_AMBER),
        )
        .wrap(),
    );
}

/// Renders the currency-shift scorecard instantaneously (0ms hover delay) inside an `Order::Tooltip`
/// `egui::Area` clamped strictly inside `bounds` so it never overflows past card or window borders.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_fx_watchdog_popup(
    ctx: &egui::Context,
    icons: &mut IconCache,
    state: &TrackerState,
    wd: &crate::tracker::SnapshotWatchdogNotice,
    id_salt: &str,
    anchor_rect: egui::Rect,
    bounds: egui::Rect,
    align_right_to_bounds: bool,
) {
    let margin_x = 12_i8;
    let margin_y = 10_i8;
    let max_outer_w = bounds.width().max(260.0);
    let inner_w = (max_outer_w - f32::from(margin_x) * 2.0 - 2.0).clamp(240.0, 322.0);
    let est_outer_w = inner_w + f32::from(margin_x) * 2.0 + 2.0;
    let est_outer_h = 166.0_f32;

    let place_below = anchor_rect.bottom() + 6.0 + est_outer_h <= bounds.bottom()
        || anchor_rect.top() - est_outer_h - 6.0 < bounds.top();
    let (pivot, anchor_pos) = if align_right_to_bounds {
        let x = bounds.right();
        if place_below {
            (egui::Align2::RIGHT_TOP, egui::pos2(x, anchor_rect.bottom() + 6.0))
        } else {
            (egui::Align2::RIGHT_BOTTOM, egui::pos2(x, anchor_rect.top() - 6.0))
        }
    } else {
        let min_x = bounds.left();
        let max_x = (bounds.right() - est_outer_w).max(min_x);
        let x = anchor_rect.left().clamp(min_x, max_x);
        if place_below {
            (egui::Align2::LEFT_TOP, egui::pos2(x, anchor_rect.bottom() + 6.0))
        } else {
            (egui::Align2::LEFT_BOTTOM, egui::pos2(x, anchor_rect.top() - 6.0))
        }
    };

    egui::Area::new(egui::Id::new(id_salt))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fade_in(false)
        .constrain_to(bounds)
        .pivot(pivot)
        .fixed_pos(anchor_pos)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(BG_CANVAS)
                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(margin_x, margin_y))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 4],
                    blur: 14,
                    spread: 0,
                    color: Color32::from_black_alpha(150),
                })
                .show(ui, |ui| {
                    render_fx_watchdog_card_contents(icons, ui, state, wd, inner_w);
                });
        });
}

/// Responsive 4-card KPI grid: 4 equal columns when `avail_w >= 720px`, else a 2x2 grid.
pub(super) fn render_kpi_grid_4(
    ui: &mut egui::Ui,
    avail_w: f32,
    gap: f32,
    mut render_card: impl FnMut(&mut egui::Ui, usize, f32),
) {
    if avail_w >= 720.0 {
        let card_w = ((avail_w - gap * 3.0) / 4.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for idx in 0..4 {
                render_card(ui, idx, card_w);
            }
        });
    } else {
        let card_w = ((avail_w - gap) / 2.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            render_card(ui, 0, card_w);
            render_card(ui, 1, card_w);
        });
        ui.add_space(gap);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            render_card(ui, 2, card_w);
            render_card(ui, 3, card_w);
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_last_snapshot_kpi_card(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    state: &TrackerState,
    width: f32,
    header_right: Option<&str>,
    value: &str,
    value_color: Color32,
    rate_label: &str,
    rate_color: Color32,
    rate_hover: Option<&str>,
    sub: &str,
    sub_hover: Option<&str>,
    watchdog: Option<&crate::tracker::SnapshotWatchdogNotice>,
) {
    let card_outer_rect =
        egui::Rect::from_min_size(ui.cursor().min, Vec2::new(width.max(120.0), 104.0));
    let mut show_fx_popup = false;
    column_card(ui, width, 104.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner_w = ui.available_width();

        let lang = state.config.language;
        let last_snap_hdr = t(lang, "overview.last_snapshot");
        // Row 1 (`16px`): ALL-CAPS `LAST SNAPSHOT` left | ALL-CAPS `TAKEN ... AGO` right (exact NET WORTH grid)
        let (r1, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        if let Some(hr) = header_right {
            let (hdr_sz, left_hdr_w, right_hdr_w) = fit_paired_font_size(
                p,
                last_snap_hdr,
                hr,
                8.0,
                inner_w,
                PoeWealthApp::font_semibold,
                10.0,
                8.0,
            );
            let hdr_font = PoeWealthApp::font_semibold(hdr_sz);
            let (lw, rw) = if left_hdr_w + right_hdr_w + 8.0 <= inner_w {
                (left_hdr_w + 2.0, right_hdr_w + 2.0)
            } else {
                let r = right_hdr_w.min((inner_w * 0.56).floor());
                ((inner_w - r - 6.0).max(48.0), r)
            };
            p.with_clip_rect(egui::Rect::from_min_size(r1.min, Vec2::new(lw, 16.0)))
                .text(
                    egui::pos2(r1.left(), r1.center().y),
                    egui::Align2::LEFT_CENTER,
                    last_snap_hdr,
                    hdr_font.clone(),
                    TEXT_MUTED,
                );
            let r1_right = egui::Rect::from_min_max(
                egui::pos2((r1.right() - rw).max(r1.left() + lw), r1.top()),
                r1.max,
            );
            p.with_clip_rect(r1_right).text(
                egui::pos2(r1.right(), r1.center().y),
                egui::Align2::RIGHT_CENTER,
                hr,
                hdr_font,
                TEXT_MUTED,
            );
        } else {
            let (hdr_sz, _) = fit_single_font_size(
                p,
                last_snap_hdr,
                PoeWealthApp::font_semibold,
                inner_w,
                10.0,
                8.0,
            );
            p.with_clip_rect(r1).text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                last_snap_hdr,
                PoeWealthApp::font_semibold(hdr_sz),
                TEXT_MUTED,
            );
        }

        ui.add_space(8.0);

        // Row 2 (`28px`): symmetric `font_mono_bold` scaling on BOTH delta & farming rate
        // (scales cleanly all the way from 21pt down to 9.5pt for large deltas & high div/hr rates)
        let (r2, _) = ui.allocate_exact_size(Vec2::new(inner_w, 28.0), egui::Sense::hover());
        let has_fx = watchdog.is_some_and(|w| w.is_sign_inversion);
        let mut col_gap = if rate_label.is_empty() { 0.0_f32 } else { 10.0_f32 };
        let mut fx_w = 24.0_f32;
        let mut fx_h = 18.0_f32;
        let mut fx_gap = 6.0_f32;
        let mut fx_font_sz = 9.0_f32;
        let mut fx_reserve = if has_fx { fx_w + fx_gap } else { 0.0_f32 };
        let (mut val_font_sz, mut left_val_w, mut right_val_w) = fit_paired_font_size(
            ui.painter(),
            value,
            rate_label,
            fx_reserve + col_gap,
            inner_w,
            PoeWealthApp::font_mono_bold,
            21.0,
            9.5,
        );
        if val_font_sz < 13.5 && (has_fx || !rate_label.is_empty()) {
            col_gap = if rate_label.is_empty() { 0.0 } else { 6.0 };
            fx_w = 21.0;
            fx_h = 16.0;
            fx_gap = 4.0;
            fx_font_sz = 8.0;
            fx_reserve = if has_fx { fx_w + fx_gap } else { 0.0 };
            (val_font_sz, left_val_w, right_val_w) = fit_paired_font_size(
                ui.painter(),
                value,
                rate_label,
                fx_reserve + col_gap,
                inner_w,
                PoeWealthApp::font_mono_bold,
                21.0,
                9.5,
            );
        }
        let val_font = PoeWealthApp::font_mono_bold(val_font_sz);
        let left_clip_w = if left_val_w + fx_reserve + right_val_w + col_gap <= inner_w {
            left_val_w + 2.0
        } else {
            let max_left = (inner_w - fx_reserve - right_val_w.min(inner_w * 0.48) - col_gap).max(40.0);
            left_val_w.min(max_left)
        };
        let left_hit = egui::Rect::from_min_size(
            r2.min,
            Vec2::new(left_clip_w.min(inner_w), 28.0),
        );
        let val_resp = ui.interact(
            left_hit,
            ui.id().with("overview_last_snap_val_hover"),
            egui::Sense::hover(),
        );
        ui.painter().with_clip_rect(left_hit).text(
            egui::pos2(r2.left(), r2.center().y),
            egui::Align2::LEFT_CENTER,
            value,
            val_font.clone(),
            value_color,
        );
        let mut left_group_end = left_hit.right();
        if has_fx {
            let fx_x = (r2.left() + left_val_w + fx_gap).min(r2.right() - fx_w);
            let fx_rect = egui::Rect::from_min_size(
                egui::pos2(fx_x, (r2.center().y - fx_h * 0.5).round()),
                Vec2::new(fx_w, fx_h),
            );
            left_group_end = fx_rect.right();
            let fx_resp = ui.interact(
                fx_rect,
                ui.id().with("overview_last_snap_fx_pill"),
                egui::Sense::hover(),
            );
            let hovered = fx_resp.hovered() || val_resp.hovered();
            let p = ui.painter();
            p.rect_filled(
                fx_rect,
                CornerRadius::same(3),
                if hovered {
                    Color32::from_rgb(42, 34, 21)
                } else {
                    Color32::from_rgb(29, 24, 16)
                },
            );
            p.rect_stroke(
                fx_rect,
                CornerRadius::same(3),
                Stroke::new(
                    1.0_f32,
                    if hovered { ACCENT_GOLD } else { ACCENT_GOLD_DIM },
                ),
                egui::StrokeKind::Inside,
            );
            p.text(
                fx_rect.center(),
                egui::Align2::CENTER_CENTER,
                "FX",
                PoeWealthApp::font_semibold(fx_font_sz),
                if hovered { ACCENT_GOLD } else { ACCENT_AMBER },
            );
            if hovered {
                show_fx_popup = true;
            }
        }
        if !rate_label.is_empty() {
            let min_rate_x = (left_group_end + 2.0).min(r2.right());
            let rate_hit = egui::Rect::from_min_max(
                egui::pos2((r2.right() - right_val_w - 2.0).max(min_rate_x), r2.top()),
                r2.max,
            );
            ui.painter().with_clip_rect(rate_hit).text(
                egui::pos2(r2.right(), r2.center().y),
                egui::Align2::RIGHT_CENTER,
                rate_label,
                val_font,
                rate_color,
            );
            let rate_resp = ui.interact(
                rate_hit,
                ui.id().with("overview_last_snap_rate_hover"),
                egui::Sense::hover(),
            );
            if let Some(tip) = rate_hover {
                rate_resp.on_hover_text(tip);
            }
        }

        ui.add_space(6.0);

        // Row 3 (`16px`): Subtitle aligned directly on `r3.center().y` (scales 11pt -> 9.5pt before ellipsis)
        let (r3, sub_resp) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        let (sub_font_sz, _) = fit_single_font_size(
            p,
            sub,
            FontId::proportional,
            inner_w,
            11.0,
            9.5,
        );
        let mut sub_job = egui::text::LayoutJob::single_section(
            sub.to_string(),
            egui::TextFormat {
                font_id: FontId::proportional(sub_font_sz),
                color: TEXT_SECONDARY,
                ..Default::default()
            },
        );
        sub_job.wrap = egui::text::TextWrapping {
            max_width: inner_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let sub_g = p.layout_job(sub_job);
        let sub_y = (r3.center().y - sub_g.size().y * 0.5).round();
        p.with_clip_rect(r3)
            .galley(egui::pos2(r3.left(), sub_y), sub_g, TEXT_SECONDARY);
        if has_fx {
            if sub_resp.hovered() {
                show_fx_popup = true;
            }
        } else if let Some(tip) = sub_hover {
            sub_resp.on_hover_text(tip);
        }
    });
    if show_fx_popup {
        if let Some(wd) = watchdog.filter(|w| w.is_sign_inversion) {
            let screen_bounds = ui.ctx().screen_rect().shrink(16.0);
            show_fx_watchdog_popup(
                ui.ctx(),
                icons,
                state,
                wd,
                "overview_last_snap_fx_popup",
                card_outer_rect,
                screen_bounds,
                false,
            );
        }
    }
}

