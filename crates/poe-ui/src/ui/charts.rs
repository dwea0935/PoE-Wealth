//! Time-series charts, sparklines, Catmull-Rom smoothing, and price-spike verification graphs.

use super::*;

/// Paints a uniform, solidified integral area fill beneath a monotonic polyline `pts` down to
/// `base_y`, using shared vertex indices and zero-width step elision so every pixel inside the
/// integrated region is shaded identically with zero diagonal Gouraud creases, zero vertical
/// brightness walls at rapid snapshot steps, and zero double-blended overlaps.
pub(super) fn paint_uniform_integral_area(
    painter: &egui::Painter,
    pts: &[egui::Pos2],
    base_y: f32,
    accent: Color32,
    fill_alpha: u8,
) {
    if pts.len() < 2 {
        return;
    }
    let fill_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), fill_alpha);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(pts.len() * 2);
    mesh.indices.reserve(pts.len().saturating_sub(1) * 6);
    let mut prev_x = pts[0].x;
    let first_y = pts[0].y.min(base_y);
    let mut prev_top = mesh.vertices.len() as u32;
    mesh.colored_vertex(egui::pos2(prev_x, first_y), fill_col);
    let mut prev_bot = mesh.vertices.len() as u32;
    mesh.colored_vertex(egui::pos2(prev_x, base_y), fill_col);

    for &raw_pt in &pts[1..] {
        let cx = raw_pt.x.max(prev_x);
        let cy = raw_pt.y.min(base_y);
        if cx - prev_x >= 0.05 {
            let curr_top = mesh.vertices.len() as u32;
            mesh.colored_vertex(egui::pos2(cx, cy), fill_col);
            let curr_bot = mesh.vertices.len() as u32;
            mesh.colored_vertex(egui::pos2(cx, base_y), fill_col);
            mesh.add_triangle(prev_top, curr_top, curr_bot);
            mesh.add_triangle(prev_top, curr_bot, prev_bot);
            prev_x = cx;
            prev_top = curr_top;
            prev_bot = curr_bot;
        } else {
            let next_top = mesh.vertices.len() as u32;
            mesh.colored_vertex(egui::pos2(prev_x, cy), fill_col);
            prev_top = next_top;
        }
    }

    if !mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }

    let x_first = pts[0].x;
    let x_last = prev_x;
    let last_y = pts[pts.len() - 1].y.min(base_y);
    let edge_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 56);
    if (x_last - x_first) >= 0.5 {
        painter.line_segment(
            [egui::pos2(x_first, base_y), egui::pos2(x_last, base_y)],
            Stroke::new(1.0_f32, edge_col),
        );
    }
    if (base_y - first_y) >= 1.5 {
        painter.line_segment(
            [egui::pos2(x_first, first_y), egui::pos2(x_first, base_y)],
            Stroke::new(1.0_f32, edge_col),
        );
    }
    if (base_y - last_y) >= 1.5 && (x_last - x_first) >= 1.0 {
        painter.line_segment(
            [egui::pos2(x_last, last_y), egui::pos2(x_last, base_y)],
            Stroke::new(1.0_f32, edge_col),
        );
    }
}

/// Pixel-column min/max polyline reducer for dense time-series charts (`N > plot_width`):
/// preserves exact endpoints and every local peak/trough per ~2px column while capping GPU
/// mesh/line tessellation to O(plot_width) vertices even across 5,000+ snapshots.
pub(super) fn downsample_chart_polyline(pts: &[egui::Pos2], plot_width: f32) -> std::borrow::Cow<'_, [egui::Pos2]> {
    let n = pts.len();
    let cols = (plot_width * 0.5).clamp(64.0, 600.0) as usize;
    if n <= cols * 2 + 2 {
        return std::borrow::Cow::Borrowed(pts);
    }
    let x0 = pts[0].x;
    let x1 = pts[n - 1].x;
    let span = (x1 - x0).max(1.0);
    let mut out = Vec::with_capacity(cols * 2 + 2);
    out.push(pts[0]);

    let mut idx = 1usize;
    let last_inner = n - 1;
    while idx < last_inner {
        let col = (((pts[idx].x - x0) / span) * cols as f32).floor() as i32;
        let mut min_i = idx;
        let mut max_i = idx;
        idx += 1;
        while idx < last_inner {
            let c2 = (((pts[idx].x - x0) / span) * cols as f32).floor() as i32;
            if c2 != col {
                break;
            }
            if pts[idx].y < pts[min_i].y {
                min_i = idx;
            }
            if pts[idx].y > pts[max_i].y {
                max_i = idx;
            }
            idx += 1;
        }
        if min_i == max_i {
            out.push(pts[min_i]);
        } else if min_i < max_i {
            out.push(pts[min_i]);
            out.push(pts[max_i]);
        } else {
            out.push(pts[max_i]);
            out.push(pts[min_i]);
        }
    }
    out.push(pts[n - 1]);
    std::borrow::Cow::Owned(out)
}

/// Binary-search closest index by X coordinate on monotonically increasing `screen_pts`.
#[inline]
pub(super) fn nearest_x_point_index(pts: &[egui::Pos2], target_x: f32) -> Option<usize> {
    if pts.is_empty() {
        return None;
    }
    let pos = pts.partition_point(|p| p.x < target_x);
    if pos == 0 {
        Some(0)
    } else if pos >= pts.len() {
        Some(pts.len() - 1)
    } else if (pts[pos].x - target_x).abs() < (target_x - pts[pos - 1].x).abs() {
        Some(pos)
    } else {
        Some(pos - 1)
    }
}

pub(super) fn render_net_worth_chart(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    history: &[NetWorthPoint],
    use_div: bool,
    chart_h: f32,
) -> Option<usize> {
    render_net_worth_chart_styled(
        ui,
        lang,
        history,
        use_div,
        "c",
        ACCENT_GOLD,
        ACCENT_GOLD_DIM,
        chart_h,
    )
}

struct TimeSeriesChartConfig<'a> {
    right_pad: f32,
    top_pad: f32,
    x_inset: f32,
    y_label_gap: f32,
    mid_label_min_w: f32,
    min_w: f32,
    min_h: f32,
    unit_sfx: &'a str,
    use_div: bool,
    accent: Color32,
    accent_dim: Color32,
    clickable_dots: bool,
    dot_r_dense: f32,
    dot_r_sparse: f32,
    dot_dense_threshold: usize,
    draw_single_point_line: bool,
    tip_w: f32,
    tip_h: f32,
    tip_offset_x: f32,
    tip_pad_x: f32,
}

struct TimeSeriesTooltip {
    top_left: String,
    top_right: Option<(String, Color32)>,
    line2: String,
    line2_color: Color32,
    line2_font_sz: f32,
    line3: Option<(String, Color32)>,
    border_color: Color32,
}

/// Shared time-series chart engine for Net Worth history (PoE 1 & PoE 2) and Goal price history.
#[allow(clippy::too_many_arguments)]
fn render_time_series_chart<T>(
    ui: &mut egui::Ui,
    points: &[T],
    values: &[f64],
    timestamps_ms: &[f64],
    chart_h: f32,
    cfg: &TimeSeriesChartConfig<'_>,
    format_x_label: impl Fn(&T) -> String,
    build_tooltip: impl Fn(usize, bool) -> TimeSeriesTooltip,
) -> Option<usize> {
    let w = ui.available_width().max(cfg.min_w);
    let h = chart_h.max(cfg.min_h);
    let sense = if cfg.clickable_dots {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (outer, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    let painter = ui.painter_at(outer);

    let mut min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
    let mut max_v = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max_v - min_v;
    let pad = if span < 0.05 {
        (max_v.abs() * 0.12).max(1.0)
    } else {
        span * 0.14
    };
    min_v = (min_v - pad).max(0.0);
    max_v += pad;
    let y_span = (max_v - min_v).max(0.1);

    let ticks = 3usize;
    let y_font = PoeWealthApp::font_mono(10.0);
    let mut y_labels: Vec<(f32, String)> = Vec::with_capacity(ticks + 1);
    let mut max_y_label_w = 0.0_f32;
    for i in 0..=ticks {
        let frac = i as f32 / ticks as f32;
        let val = min_v + y_span * frac as f64;
        let label = if cfg.use_div {
            if val >= 100.0 {
                format!("{val:.0}{}", cfg.unit_sfx)
            } else {
                format!("{val:.1}{}", cfg.unit_sfx)
            }
        } else if val >= 1000.0 {
            format!("{:.1}k{}", val / 1000.0, cfg.unit_sfx)
        } else {
            format!("{val:.0}{}", cfg.unit_sfx)
        };
        let lw = painter
            .layout_no_wrap(label.clone(), y_font.clone(), TEXT_MUTED)
            .size()
            .x
            .ceil();
        max_y_label_w = max_y_label_w.max(lw);
        y_labels.push((frac, label));
    }

    let left_pad = (max_y_label_w + cfg.y_label_gap + 2.0).max(32.0);
    let bottom_pad = 18.0;
    let plot_rect = egui::Rect::from_min_max(
        egui::pos2(outer.min.x + left_pad, outer.min.y + cfg.top_pad),
        egui::pos2(
            (outer.max.x - cfg.right_pad).max(outer.min.x + left_pad + 40.0),
            (outer.max.y - bottom_pad).max(outer.min.y + cfg.top_pad + 40.0),
        ),
    );

    // Subtle inset plot background
    painter.rect_filled(plot_rect, CornerRadius::same(4), BG_CARD_ALT);
    painter.rect_stroke(
        plot_rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    // 4 clean horizontal gridlines + crisp right-aligned Y-axis labels
    for (i, (frac, label)) in y_labels.into_iter().enumerate() {
        let y = egui::lerp(plot_rect.bottom()..=plot_rect.top(), frac);
        if i > 0 && i < ticks {
            painter.line_segment(
                [
                    egui::pos2(plot_rect.left() + 1.0, y),
                    egui::pos2(plot_rect.right() - 1.0, y),
                ],
                Stroke::new(1.0_f32, Color32::from_rgb(28, 33, 44)),
            );
        }
        painter.text(
            egui::pos2(plot_rect.left() - cfg.y_label_gap, y),
            egui::Align2::RIGHT_CENTER,
            label,
            y_font.clone(),
            TEXT_MUTED,
        );
    }

    let n = points.len();
    let x_left = plot_rect.left() + cfg.x_inset;
    let x_right = (plot_rect.right() - cfg.x_inset).max(x_left + 1.0);
    let t_first = timestamps_ms[0];
    let t_last = timestamps_ms[n - 1];
    let t_span = (t_last - t_first).max(0.0);

    let screen_pts: Vec<egui::Pos2> = (0..n)
        .map(|idx| {
            let x_frac = if n == 1 {
                0.5
            } else if t_span > 0.0 {
                ((timestamps_ms[idx] - t_first) / t_span) as f32
            } else {
                idx as f32 / (n - 1) as f32
            };
            let y_frac = ((values[idx] - min_v) / y_span).clamp(0.0, 1.0) as f32;
            egui::pos2(
                egui::lerp(x_left..=x_right, x_frac),
                egui::lerp(plot_rect.bottom() - 4.0..=plot_rect.top() + 4.0, y_frac),
            )
        })
        .collect();

    // X-axis timestamp labels (first, middle, last)
    let axis_y = plot_rect.bottom() + 10.0;
    if n == 1 {
        painter.text(
            egui::pos2(screen_pts[0].x, axis_y),
            egui::Align2::CENTER_CENTER,
            format_x_label(&points[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    } else {
        painter.text(
            egui::pos2(plot_rect.left() + 2.0, axis_y),
            egui::Align2::LEFT_CENTER,
            format_x_label(&points[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        if plot_rect.width() >= cfg.mid_label_min_w && n >= 3 {
            let mid = n / 2;
            painter.text(
                egui::pos2(screen_pts[mid].x, axis_y),
                egui::Align2::CENTER_CENTER,
                format_x_label(&points[mid]),
                PoeWealthApp::font_mono(10.0),
                TEXT_MUTED,
            );
        }
        painter.text(
            egui::pos2(plot_rect.right() - 2.0, axis_y),
            egui::Align2::RIGHT_CENTER,
            format_x_label(&points[n - 1]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    }

    // Solidified uniform integral area fill + crisp polyline
    if screen_pts.len() >= 2 {
        let base_y = plot_rect.bottom() - 1.0;
        let draw_pts = downsample_chart_polyline(&screen_pts, plot_rect.width());
        paint_uniform_integral_area(&painter, &draw_pts, base_y, cfg.accent, 30);
        painter.add(egui::Shape::line(
            draw_pts.into_owned(),
            Stroke::new(2.0_f32, cfg.accent),
        ));
    } else if screen_pts.len() == 1 && cfg.draw_single_point_line {
        let p = screen_pts[0];
        painter.line_segment(
            [
                egui::pos2(plot_rect.left() + 2.0, p.y),
                egui::pos2(plot_rect.right() - 2.0, p.y),
            ],
            Stroke::new(1.2_f32, cfg.accent_dim),
        );
    }

    const DOT_HIT_RADIUS: f32 = 8.0;
    let find_direct_dot = |pos: egui::Pos2| -> Option<usize> {
        if !outer.contains(pos) || screen_pts.is_empty() {
            return None;
        }
        let lo = screen_pts.partition_point(|p| p.x < pos.x - DOT_HIT_RADIUS);
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in screen_pts.iter().enumerate().skip(lo) {
            if p.x > pos.x + DOT_HIT_RADIUS {
                break;
            }
            let d = p.distance(pos);
            if d <= DOT_HIT_RADIUS && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    };

    let direct_hover_dot = if cfg.clickable_dots {
        let hit = resp.hover_pos().and_then(find_direct_dot);
        if hit.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        hit
    } else {
        None
    };
    let clicked_dot = if cfg.clickable_dots && resp.clicked() {
        resp.interact_pointer_pos()
            .or_else(|| resp.hover_pos())
            .and_then(find_direct_dot)
    } else {
        None
    };

    let snapped_idx = direct_hover_dot.or_else(|| {
        resp.hover_pos().and_then(|hover| {
            if !outer.contains(hover) {
                return None;
            }
            nearest_x_point_index(&screen_pts, hover.x)
        })
    });

    // Anchor dots (endpoints only on dense >120-point histories to keep tessellation light)
    let dot_r = if n > cfg.dot_dense_threshold {
        cfg.dot_r_dense
    } else {
        cfg.dot_r_sparse
    };
    let paint_dot = |p: egui::Pos2| {
        painter.circle_filled(p, dot_r, cfg.accent);
        painter.circle_stroke(p, dot_r + 0.45, Stroke::new(0.9_f32, BG_CARD_ALT));
    };
    if n <= 120 {
        for (idx, &p) in screen_pts.iter().enumerate() {
            if snapped_idx != Some(idx) {
                paint_dot(p);
            }
        }
    } else {
        for idx in [0usize, n - 1] {
            if snapped_idx != Some(idx) {
                paint_dot(screen_pts[idx]);
            }
        }
    }

    if let Some(idx) = snapped_idx {
        let p = screen_pts[idx];
        let is_direct_dot = direct_hover_dot == Some(idx);

        painter.line_segment(
            [
                egui::pos2(p.x, plot_rect.top() + 2.0),
                egui::pos2(p.x, plot_rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );

        let halo_r = if cfg.clickable_dots {
            if is_direct_dot { 8.8 } else { 8.0 }
        } else {
            7.5
        };
        let halo_alpha = if is_direct_dot { 80 } else { 55 };
        painter.circle_filled(
            p,
            halo_r,
            Color32::from_rgba_unmultiplied(cfg.accent.r(), cfg.accent.g(), cfg.accent.b(), halo_alpha),
        );
        if is_direct_dot {
            painter.circle_stroke(p, 7.2, Stroke::new(1.2_f32, cfg.accent));
        }
        let core_r = if cfg.clickable_dots { 4.6 } else { 4.2 };
        let inner_r = if cfg.clickable_dots { 1.8 } else { 1.6 };
        painter.circle_filled(p, core_r, cfg.accent);
        painter.circle_filled(p, inner_r, TEXT_PRIMARY);

        let tip = build_tooltip(idx, is_direct_dot);
        let mut tip_x = p.x + cfg.tip_offset_x;
        if tip_x + cfg.tip_w > plot_rect.right() - 4.0 {
            tip_x = (p.x - cfg.tip_offset_x - cfg.tip_w).max(plot_rect.left() + 4.0);
        }
        let tip_y = (p.y - cfg.tip_h * 0.5).clamp(
            plot_rect.top() + 4.0,
            (plot_rect.bottom() - cfg.tip_h - 4.0).max(plot_rect.top() + 4.0),
        );
        let tip_rect =
            egui::Rect::from_min_size(egui::pos2(tip_x, tip_y), Vec2::new(cfg.tip_w, cfg.tip_h));

        painter.rect_filled(tip_rect, CornerRadius::same(3), BG_CANVAS);
        painter.rect_stroke(
            tip_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, tip.border_color),
            egui::StrokeKind::Inside,
        );
        painter.text(
            egui::pos2(tip_rect.min.x + cfg.tip_pad_x, tip_rect.min.y + 13.0),
            egui::Align2::LEFT_CENTER,
            tip.top_left,
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        if let Some((tr, col)) = tip.top_right {
            painter.text(
                egui::pos2(tip_rect.max.x - cfg.tip_pad_x, tip_rect.min.y + 13.0),
                egui::Align2::RIGHT_CENTER,
                tr,
                PoeWealthApp::font_mono_bold(10.0),
                col,
            );
        }
        painter.text(
            egui::pos2(tip_rect.min.x + cfg.tip_pad_x, tip_rect.min.y + 29.0),
            egui::Align2::LEFT_CENTER,
            tip.line2,
            PoeWealthApp::font_mono_bold(tip.line2_font_sz),
            tip.line2_color,
        );
        if let Some((l3, col)) = tip.line3 {
            painter.text(
                egui::pos2(tip_rect.min.x + cfg.tip_pad_x, tip_rect.min.y + 44.0),
                egui::Align2::LEFT_CENTER,
                l3,
                PoeWealthApp::font_mono(10.0),
                col,
            );
        }
    }

    clicked_dot
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_net_worth_chart_styled(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    history: &[NetWorthPoint],
    use_div: bool,
    base_unit_sfx: &str,
    accent: Color32,
    accent_dim: Color32,
    chart_h: f32,
) -> Option<usize> {
    let min_div = if base_unit_sfx == "c" { 20.0 } else { 1.0 };
    let values: Vec<f64> = history
        .iter()
        .map(|pt| {
            if use_div {
                pt.total_chaos / pt.divine_chaos.max(min_div)
            } else {
                pt.total_chaos
            }
        })
        .collect();
    let timestamps_ms: Vec<f64> = history
        .iter()
        .map(|pt| pt.timestamp.timestamp_millis() as f64)
        .collect();
    let multi_day = history[0].timestamp.with_timezone(&Local).date_naive()
        != history[history.len() - 1]
            .timestamp
            .with_timezone(&Local)
            .date_naive();

    let cfg = TimeSeriesChartConfig {
        right_pad: 0.0,
        top_pad: 4.0,
        x_inset: 4.0,
        y_label_gap: 7.0,
        mid_label_min_w: 280.0,
        min_w: 180.0,
        min_h: 140.0,
        unit_sfx: if use_div { "d" } else { base_unit_sfx },
        use_div,
        accent,
        accent_dim,
        clickable_dots: true,
        dot_r_dense: 2.3,
        dot_r_sparse: 3.1,
        dot_dense_threshold: 40,
        draw_single_point_line: true,
        tip_w: 196.0,
        tip_h: 56.0,
        tip_offset_x: 12.0,
        tip_pad_x: 9.0,
    };

    render_time_series_chart(
        ui,
        history,
        &values,
        &timestamps_ms,
        chart_h,
        &cfg,
        |pt| {
            let lt = pt.timestamp.with_timezone(&Local);
            if multi_day {
                lt.format("%b %d %H:%M").to_string()
            } else {
                lt.format("%H:%M").to_string()
            }
        },
        |idx, is_direct_dot| {
            let pt = &history[idx];
            let ts_str = pt
                .timestamp
                .with_timezone(&Local)
                .format("%b %d, %H:%M")
                .to_string();
            let div_v = pt.total_chaos / pt.divine_chaos.max(min_div);
            let val_line = format!("{div_v:.2} div  |  {:.0} {base_unit_sfx}", pt.total_chaos);
            let cnt_s = pt.item_count.to_string();
            let split_line = if is_direct_dot {
                tf(lang, "overview.chart_click_dot", &[("count", &cnt_s)])
            } else {
                tf(lang, "overview.valued_stacks", &[("count", &cnt_s)])
            };
            let top_right = if idx > 0 {
                let d = values[idx] - values[idx - 1];
                if d.abs() >= 0.05 {
                    let sfx = if use_div { "d" } else { base_unit_sfx };
                    let col = if d > 0.0 { ACCENT_GREEN } else { ACCENT_RED };
                    let sign = if d > 0.0 { "+" } else { "" };
                    Some((format!("{sign}{d:.1}{sfx}"), col))
                } else {
                    Some(("0.0".to_string(), TEXT_MUTED))
                }
            } else {
                None
            };
            TimeSeriesTooltip {
                top_left: ts_str,
                top_right,
                line2: val_line,
                line2_color: accent,
                line2_font_sz: 11.5,
                line3: Some((
                    split_line,
                    if is_direct_dot {
                        ACCENT_GOLD
                    } else {
                        TEXT_SECONDARY
                    },
                )),
                border_color: if is_direct_dot { accent } else { accent_dim },
            }
        },
    )
}


/// Renders a crisp 7-day trend mini-chart box inside the `GOAL TRACKING` card
/// using Catmull-Rom curve smoothing, subtle translucent area fill, 0% reference hairline,
/// and interactive hover readout.
pub(super) fn render_goal_7d_mini_chart(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    width: f32,
    height: f32,
    points: &[f32],
    change_7d: Option<f64>,
) {
    let box_h = height.max(62.0);
    egui::Frame::new()
        .fill(BG_CARD_ALT)
        .corner_radius(CornerRadius::same(3))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let inner_w = (width - 22.0).max(100.0);
            let inner_h = (box_h - 16.0).max(46.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            // Header strip: `7-DAY PRICE TREND` + right-aligned percentage delta
            let pct_val = change_7d.or_else(|| points.last().map(|&v| v as f64));
            let (pct_str, accent_col) = match pct_val {
                Some(p) if p > 0.5 => (format!("+{p:.1}%"), ACCENT_GREEN),
                Some(p) if p < -0.5 => (format!("{p:.1}%"), ACCENT_RED),
                Some(_) => ("0.0%".to_string(), TEXT_MUTED),
                None => ("--".to_string(), TEXT_MUTED),
            };
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 15.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(t(lang, "goals.trend_7d"))
                            .font(PoeWealthApp::font_semibold(9.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(&pct_str)
                                .font(PoeWealthApp::font_mono_bold(10.5))
                                .color(accent_col),
                        );
                    });
                },
            );
            ui.add_space(5.0);

            let plot_h = (inner_h - 20.0).max(26.0);
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(inner_w, plot_h), egui::Sense::hover());
            let painter = ui.painter_at(rect);

            let mut min_v = points.iter().copied().fold(f32::INFINITY, f32::min);
            let mut max_v = points.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let span = max_v - min_v;
            if span < 0.2 {
                min_v -= 1.0;
                max_v += 1.0;
            } else {
                let pad = span * 0.14;
                min_v -= pad;
                max_v += pad;
            }
            let y_span = (max_v - min_v).max(0.1);

            // Subtle 0% baseline when 0 falls inside the visible band
            if min_v < 0.0 && max_v > 0.0 {
                let zf = ((0.0 - min_v) / y_span).clamp(0.0, 1.0);
                let zy = egui::lerp(rect.bottom() - 3.0..=rect.top() + 3.0, zf);
                painter.line_segment(
                    [egui::pos2(rect.left(), zy), egui::pos2(rect.right(), zy)],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(96, 107, 128, 70)),
                );
            }

            let raw_pts: Vec<egui::Pos2> = points
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let xf = i as f32 / (points.len() - 1).max(1) as f32;
                    let yf = ((v - min_v) / y_span).clamp(0.0, 1.0);
                    egui::pos2(
                        egui::lerp(rect.left() + 3.0..=rect.right() - 3.0, xf),
                        egui::lerp(rect.bottom() - 3.0..=rect.top() + 3.0, yf),
                    )
                })
                .collect();

            let curve = subdivide_catmull_rom_curve(
                &raw_pts,
                5,
                egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 2.0, rect.top() + 2.0),
                    egui::pos2(rect.right() - 2.0, rect.bottom() - 2.0),
                ),
            );
            let stroke_col = if pct_val.unwrap_or(0.0) < -0.5 {
                ACCENT_RED
            } else {
                Color32::from_rgb(46, 196, 146)
            };
            paint_sparkline_fill_and_stroke(
                &painter,
                curve,
                rect.bottom() - 1.0,
                stroke_col,
                44,
                4,
                1.7,
            );

            if let Some(&end_pt) = raw_pts.last() {
                painter.circle_filled(end_pt, 3.0, stroke_col);
            }

            // Crisp hover dot + relative delta readout
            if let Some(hover) = resp.hover_pos() {
                if rect.contains(hover) {
                    if let Some((idx, &p)) = raw_pts.iter().enumerate().min_by(|(_, a), (_, b)| {
                        (a.x - hover.x).abs().total_cmp(&(b.x - hover.x).abs())
                    }) {
                        painter.line_segment(
                            [egui::pos2(p.x, rect.top()), egui::pos2(p.x, rect.bottom())],
                            Stroke::new(1.0_f32, BORDER_STRONG),
                        );
                        painter.circle_filled(p, 4.0, stroke_col);
                        painter.circle_filled(p, 1.6, TEXT_PRIMARY);
                        let v = points[idx];
                        let s = if v > 0.05 { "+" } else { "" };
                        let days_ago = raw_pts.len().saturating_sub(1 + idx);
                        let day_lbl = if days_ago == 0 {
                            t(lang, "common.today").to_string()
                        } else {
                            format!("-{days_ago}d")
                        };
                        let pill_txt = format!("{day_lbl}: {s}{v:.1}%");
                        let align = if p.x > rect.center().x {
                            egui::Align2::RIGHT_TOP
                        } else {
                            egui::Align2::LEFT_TOP
                        };
                        let tx = if p.x > rect.center().x {
                            p.x - 6.0
                        } else {
                            p.x + 6.0
                        };
                        painter.text(
                            egui::pos2(tx, rect.top() + 2.0),
                            align,
                            pill_txt,
                            PoeWealthApp::font_mono_bold(10.0),
                            TEXT_PRIMARY,
                        );
                    }
                }
            }
        });
}

pub(super) fn format_goal_currency(val: f64, div_rate: f64, is_poe2: bool) -> String {
    if !is_poe2 {
        return format_chaos_or_div(val, div_rate);
    }
    let div = div_rate.max(1.0);
    if val.abs() >= div * 0.95 {
        let d = val / div;
        if d.abs() >= 100.0 {
            format!("{d:.0} div")
        } else {
            format!("{d:.2} div")
        }
    } else if val.abs() >= 10.0 {
        format!("{val:.0} ex")
    } else {
        format!("{val:.1} ex")
    }
}

pub(super) fn render_goal_price_chart(
    ui: &mut egui::Ui,
    history: &[GoalHistoryPoint],
    div_rate: f64,
    use_div: bool,
    chart_h: f32,
    is_poe2: bool,
) {
    let values: Vec<f64> = history
        .iter()
        .map(|pt| {
            if use_div {
                pt.chaos_value / div_rate.max(1.0)
            } else {
                pt.chaos_value
            }
        })
        .collect();
    let timestamps_ms: Vec<f64> = history
        .iter()
        .map(|pt| pt.timestamp.timestamp_millis() as f64)
        .collect();
    let theme = if is_poe2 {
        ModeTheme::poe2()
    } else {
        ModeTheme::poe1()
    };
    let unit_sfx = if use_div {
        "d"
    } else if is_poe2 {
        " ex"
    } else {
        "c"
    };
    let cfg = TimeSeriesChartConfig {
        right_pad: 0.0,
        top_pad: 4.0,
        x_inset: 7.0,
        y_label_gap: 6.0,
        mid_label_min_w: 220.0,
        min_w: 160.0,
        min_h: 80.0,
        unit_sfx,
        use_div,
        accent: ACCENT_GREEN,
        accent_dim: ACCENT_GREEN,
        clickable_dots: false,
        dot_r_dense: 2.0,
        dot_r_sparse: 3.0,
        dot_dense_threshold: 45,
        draw_single_point_line: false,
        tip_w: 186.0,
        tip_h: 44.0,
        tip_offset_x: 10.0,
        tip_pad_x: 8.0,
    };

    let base_sfx = if is_poe2 { "ex" } else { "c" };
    let _ = render_time_series_chart(
        ui,
        history,
        &values,
        &timestamps_ms,
        chart_h,
        &cfg,
        |pt| {
            pt.timestamp
                .with_timezone(&Local)
                .format("%b %d")
                .to_string()
        },
        |idx, _| {
            let pt = &history[idx];
            TimeSeriesTooltip {
                top_left: pt
                    .timestamp
                    .with_timezone(&Local)
                    .format("%b %d, %Y")
                    .to_string(),
                top_right: None,
                line2: format!(
                    "{}  |  {:.0} {base_sfx}",
                    format_goal_currency(pt.chaos_value, div_rate, is_poe2),
                    pt.chaos_value
                ),
                line2_color: theme.accent,
                line2_font_sz: 11.0,
                line3: None,
                border_color: theme.accent_dim,
            }
        },
    );
}


pub(super) fn subdivide_catmull_rom_curve(
    raw_pts: &[egui::Pos2],
    steps: usize,
    clamp_rect: egui::Rect,
) -> Vec<egui::Pos2> {
    let n = raw_pts.len();
    if n == 0 {
        return Vec::new();
    }
    let mut curve = Vec::with_capacity(n * steps + 1);
    for i in 0..n.saturating_sub(1) {
        let p0 = raw_pts[i.saturating_sub(1)];
        let p1 = raw_pts[i];
        let p2 = raw_pts[i + 1];
        let p3 = raw_pts[(i + 2).min(n - 1)];
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * ((2.0 * p1.x)
                    + (-p0.x + p2.x) * t
                    + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2
                    + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3);
            let y = 0.5
                * ((2.0 * p1.y)
                    + (-p0.y + p2.y) * t
                    + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
                    + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
            curve.push(egui::pos2(
                x.clamp(clamp_rect.left(), clamp_rect.right()),
                y.clamp(clamp_rect.top(), clamp_rect.bottom()),
            ));
        }
    }
    if let Some(&last) = raw_pts.last() {
        curve.push(last);
    }
    curve
}

pub(super) fn paint_sparkline_fill_and_stroke(
    painter: &egui::Painter,
    curve: Vec<egui::Pos2>,
    base_y: f32,
    stroke_col: Color32,
    top_alpha: u8,
    bot_alpha: u8,
    stroke_w: f32,
) {
    let n = curve.len();
    if n < 2 {
        return;
    }
    let fill_top =
        Color32::from_rgba_unmultiplied(stroke_col.r(), stroke_col.g(), stroke_col.b(), top_alpha);
    let fill_bot =
        Color32::from_rgba_unmultiplied(stroke_col.r(), stroke_col.g(), stroke_col.b(), bot_alpha);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(n * 2);
    mesh.indices.reserve((n - 1) * 6);
    for &p in &curve {
        mesh.colored_vertex(p, fill_top);
        mesh.colored_vertex(egui::pos2(p.x, base_y), fill_bot);
    }
    for i in 0..(n - 1) {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 2, base + 3);
        mesh.add_triangle(base, base + 3, base + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.add(egui::Shape::line(curve, Stroke::new(stroke_w, stroke_col)));
}

/// Renders the 7-day verification mini-graph for the Suspicious Growth check-gate:
/// plots all 7 day slots (`D-6 .. Today`) alongside the local historic reference line,
/// highlighting untraded `null` days as hollow circles (`○`) and active trade days as a curve (`●`).
pub(super) fn render_spike_verification_graph(
    ui: &mut egui::Ui,
    lang: AppLanguage,
    spike: &crate::tracker::PendingPriceSpike,
    div_rate: f64,
) {
    let mut slots: [Option<f32>; 7] = [None; 7];
    if !spike.graph_slots.is_empty() {
        let n = spike.graph_slots.len().min(7);
        let offset = 7 - n;
        for i in 0..n {
            slots[offset + i] = spike.graph_slots[spike.graph_slots.len() - n + i];
        }
    }

    let last_pct = slots.iter().rev().flatten().copied().next().unwrap_or(0.0) as f64;
    let base_7d_c = (spike.spiked_unit_chaos / (1.0 + last_pct / 100.0).max(0.05)).max(0.01);

    let mut min_c = spike.historic_unit_chaos.max(0.0);
    let mut max_c = spike.spiked_unit_chaos.max(min_c + 0.01);
    let mut day_chaos: [Option<f64>; 7] = [None; 7];
    for (i, sl) in slots.iter().enumerate() {
        if let Some(pct) = sl {
            let c = (base_7d_c * (1.0 + (*pct as f64) / 100.0)).max(0.0);
            min_c = min_c.min(c);
            max_c = max_c.max(c);
            day_chaos[i] = Some(c);
        }
    }
    let span = (max_c - min_c).max(0.01);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        // 2-line 7d summary next to graph (in right_to_left outer layout, allocate summary then graph or horizontal inside exact box)
        let (box_r, box_resp) =
            ui.allocate_exact_size(Vec2::new(178.0, 32.0), egui::Sense::hover());
        let chart_r = egui::Rect::from_min_size(box_r.min, Vec2::new(112.0, 32.0));
        let meta_r = egui::Rect::from_min_max(
            egui::pos2(chart_r.right() + 6.0, box_r.top()),
            box_r.max,
        );

        let p = ui.painter_at(box_r);
        p.rect(
            chart_r,
            CornerRadius::same(3),
            Color32::from_rgb(13, 16, 23),
            Stroke::new(1.0_f32, BORDER_SUBTLE),
            egui::StrokeKind::Inside,
        );

        let map_y = |c: f64| -> f32 {
            let yf = ((c - min_c) / span).clamp(0.0, 1.0) as f32;
            egui::lerp(chart_r.bottom() - 4.0..=chart_r.top() + 4.0, yf)
        };
        let map_x = |i: usize| -> f32 {
            let xf = i as f32 / 6.0;
            egui::lerp(chart_r.left() + 6.0..=chart_r.right() - 6.0, xf)
        };

        // Dashed historic safe reference line
        let hist_y = map_y(spike.historic_unit_chaos.max(0.0));
        let mut x_dash = chart_r.left() + 4.0;
        while x_dash < chart_r.right() - 4.0 {
            let x_end = (x_dash + 4.0).min(chart_r.right() - 4.0);
            p.line_segment(
                [egui::pos2(x_dash, hist_y), egui::pos2(x_end, hist_y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(148, 160, 180, 90)),
            );
            x_dash += 7.5;
        }

        let curve_col = if spike.active_trade_days >= 5 {
            Color32::from_rgb(46, 196, 146)
        } else {
            ACCENT_GOLD
        };

        // Smooth curve across contiguous active trade days
        let active_pts: Vec<egui::Pos2> = day_chaos
            .iter()
            .enumerate()
            .filter_map(|(i, opt)| opt.map(|c| egui::pos2(map_x(i), map_y(c))))
            .collect();
        if active_pts.len() >= 2 {
            let curve = subdivide_catmull_rom_curve(
                &active_pts,
                4,
                chart_r.shrink2(Vec2::new(1.0, 2.0)),
            );
            paint_sparkline_fill_and_stroke(
                &p,
                curve,
                chart_r.bottom() - 2.0,
                curve_col,
                38,
                6,
                1.4,
            );
        }

        // Per-day markers: hollow muted circle for `null` (0 trades), solid dot for active trade day
        for (i, opt_c) in day_chaos.iter().enumerate() {
            let cx = map_x(i);
            match opt_c {
                Some(c) => {
                    p.circle_filled(egui::pos2(cx, map_y(*c)), 2.3, curve_col);
                }
                None => {
                    p.circle_stroke(
                        egui::pos2(cx, hist_y),
                        2.1,
                        Stroke::new(1.0_f32, TEXT_MUTED),
                    );
                }
            }
        }

        // Right 2-line readout: 7d % change + active trade days (`7/7d` vs `1/7d`)
        let pct_txt = match spike.change_7d_pct {
            Some(v) if v.abs() >= 0.5 => {
                let s = if v > 0.0 { "+" } else { "" };
                format!("{s}{v:.0}%")
            }
            Some(_) => "0% 7d".to_string(),
            None => "-- 7d".to_string(),
        };
        let days_col = if spike.active_trade_days <= 2 {
            ACCENT_RED
        } else if spike.active_trade_days <= 4 {
            ACCENT_GOLD
        } else {
            ACCENT_GREEN
        };
        p.text(
            egui::pos2(meta_r.left(), meta_r.top() + 8.0),
            egui::Align2::LEFT_CENTER,
            pct_txt,
            PoeWealthApp::font_mono_bold(10.5),
            TEXT_PRIMARY,
        );
        let days_s = spike.active_trade_days.to_string();
        p.text(
            egui::pos2(meta_r.left(), meta_r.bottom() - 8.0),
            egui::Align2::LEFT_CENTER,
            tf(lang, "charts.spike_days", &[("days", &days_s)]),
            PoeWealthApp::font_mono(10.0),
            days_col,
        );

        let hist_s = format_chaos_or_div(spike.historic_unit_chaos, div_rate);
        let spk_s = format_chaos_or_div(spike.spiked_unit_chaos, div_rate);
        box_resp.on_hover_text(tf(
            lang,
            "charts.spike_verify_tip",
            &[("days", &days_s), ("hist", &hist_s), ("spiked", &spk_s)],
        ));
    });
}

/// Renders a smooth `poe.ninja`-style 7-day trend sparkline (Catmull-Rom curve + translucent
/// teal fill) right next to the crisp colored percentage change.
pub(super) fn render_trend_7d(ui: &mut egui::Ui, sparkline: &[f32], pct: Option<f64>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // Smooth mini sparkline (56x18px)
        let (rect, _) = ui.allocate_exact_size(Vec2::new(56.0, 18.0), egui::Sense::hover());
        if sparkline.len() >= 2 {
            let min_v = sparkline.iter().copied().fold(f32::INFINITY, f32::min);
            let max_v = sparkline.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let span = max_v - min_v;
            let inv_n = 1.0 / (sparkline.len() - 1) as f32;
            let clamp_r = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + 1.0),
                egui::pos2(rect.right(), rect.bottom() - 1.0),
            );

            let curve = if sparkline.len() <= 32 {
                let mut raw_buf = [egui::Pos2::ZERO; 32];
                for (i, &v) in sparkline.iter().enumerate() {
                    let xf = i as f32 * inv_n;
                    let yf = if span.abs() < 0.01 {
                        0.5
                    } else {
                        ((v - min_v) / span).clamp(0.0, 1.0)
                    };
                    raw_buf[i] = egui::pos2(
                        egui::lerp(rect.left() + 1.0..=rect.right() - 1.0, xf),
                        egui::lerp(rect.bottom() - 2.0..=rect.top() + 2.0, yf),
                    );
                }
                subdivide_catmull_rom_curve(&raw_buf[..sparkline.len()], 4, clamp_r)
            } else {
                let raw_pts: Vec<egui::Pos2> = sparkline
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let xf = i as f32 * inv_n;
                        let yf = if span.abs() < 0.01 {
                            0.5
                        } else {
                            ((v - min_v) / span).clamp(0.0, 1.0)
                        };
                        egui::pos2(
                            egui::lerp(rect.left() + 1.0..=rect.right() - 1.0, xf),
                            egui::lerp(rect.bottom() - 2.0..=rect.top() + 2.0, yf),
                        )
                    })
                    .collect();
                subdivide_catmull_rom_curve(&raw_pts, 4, clamp_r)
            };
            let painter = ui.painter_at(rect);
            paint_sparkline_fill_and_stroke(
                &painter,
                curve,
                rect.bottom() - 1.0,
                Color32::from_rgb(46, 196, 146),
                44,
                8,
                1.5,
            );
        }

        // Right-aligned crisp percentage readout
        match pct {
            Some(v) if v.abs() >= 0.5 => {
                let col = if v > 0.0 { ACCENT_GREEN } else { ACCENT_RED };
                let sign = if v > 0.0 { "+" } else { "" };
                ui.label(
                    RichText::new(format!("{sign}{:.0}%", v))
                        .font(PoeWealthApp::font_mono(11.0))
                        .color(col),
                );
            }
            Some(_) => {
                ui.label(
                    RichText::new("0%")
                        .font(PoeWealthApp::font_mono(11.0))
                        .color(TEXT_MUTED),
                );
            }
            None => {
                ui.label(
                    RichText::new("--")
                        .font(PoeWealthApp::font_mono(11.0))
                        .color(TEXT_MUTED),
                );
            }
        }
    });
}

