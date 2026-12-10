//! Reusable painted chrome widgets, search inputs, card frames, and folder tab caps.

use super::*;

/// Builds the whole-card background & ornate Path of Exile notched gold border shapes for an
/// active Goal row (beveled corner L-brackets, 45-degree corner chamfer notches, and subtle
/// top/bottom gilded crest pips).
pub(super) fn build_poe_goal_frame_shapes(
    rect: egui::Rect,
    is_selected: bool,
    is_hovered: bool,
    sel_blend: f32,
    theme: ModeTheme,
) -> egui::Shape {
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(22);

    let fill = if is_selected {
        lerp_color(BG_HOVER_BLUE, theme.accent_fill, sel_blend)
    } else if is_hovered {
        BG_HOVER_BLUE
    } else {
        lerp_color(BG_CARD_ALT, theme.accent_fill, 0.45)
    };
    let border_col = if is_selected {
        lerp_color(ACCENT_HOVER_BLUE, theme.accent, sel_blend)
    } else if is_hovered {
        ACCENT_HOVER_BLUE
    } else {
        theme.accent_dim
    };
    let bright_notch = brighten_color(theme.accent, 22);
    let notch_col = if is_selected {
        lerp_color(bright_notch, brighten_color(theme.accent, 34), sel_blend)
    } else if is_hovered {
        bright_notch
    } else {
        theme.accent
    };

    // Base card fill + main border
    shapes.push(egui::Shape::rect_filled(rect, CornerRadius::same(3), fill));
    shapes.push(egui::Shape::rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(if is_selected { 1.25_f32 } else { 1.0_f32 }, border_col),
        egui::StrokeKind::Inside,
    ));

    // Stylized PoE corner L-brackets + 45-degree inner chamfer notches
    let r = rect.shrink(0.75);
    let arm = 7.5_f32;
    let bevel = 3.5_f32;
    let notch_stroke = Stroke::new(1.5_f32, notch_col);
    let bevel_stroke = Stroke::new(1.1_f32, notch_col);

    // Top-left corner bracket & chamfer notch
    shapes.push(egui::Shape::line_segment(
        [r.left_top(), egui::pos2(r.left() + arm, r.top())],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [r.left_top(), egui::pos2(r.left(), r.top() + arm)],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [
            egui::pos2(r.left() + bevel, r.top() + 0.5),
            egui::pos2(r.left() + 0.5, r.top() + bevel),
        ],
        bevel_stroke,
    ));

    // Top-right corner bracket & chamfer notch
    shapes.push(egui::Shape::line_segment(
        [r.right_top(), egui::pos2(r.right() - arm, r.top())],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [r.right_top(), egui::pos2(r.right(), r.top() + arm)],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [
            egui::pos2(r.right() - bevel, r.top() + 0.5),
            egui::pos2(r.right() - 0.5, r.top() + bevel),
        ],
        bevel_stroke,
    ));

    // Bottom-left corner bracket & chamfer notch
    shapes.push(egui::Shape::line_segment(
        [r.left_bottom(), egui::pos2(r.left() + arm, r.bottom())],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [r.left_bottom(), egui::pos2(r.left(), r.bottom() - arm)],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [
            egui::pos2(r.left() + bevel, r.bottom() - 0.5),
            egui::pos2(r.left() + 0.5, r.bottom() - bevel),
        ],
        bevel_stroke,
    ));

    // Bottom-right corner bracket & chamfer notch
    shapes.push(egui::Shape::line_segment(
        [r.right_bottom(), egui::pos2(r.right() - arm, r.bottom())],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [r.right_bottom(), egui::pos2(r.right(), r.bottom() - arm)],
        notch_stroke,
    ));
    shapes.push(egui::Shape::line_segment(
        [
            egui::pos2(r.right() - bevel, r.bottom() - 0.5),
            egui::pos2(r.right() - 0.5, r.bottom() - bevel),
        ],
        bevel_stroke,
    ));

    // Subtle PoE gilded top & bottom center crest diamonds + flanking ticks
    let cx = r.center().x;
    for (edge_y, inward) in [(r.top() + 0.5, 1.0_f32), (r.bottom() - 0.5, -1.0_f32)] {
        shapes.push(egui::Shape::convex_polygon(
            vec![
                egui::pos2(cx, edge_y - 0.5 * inward),
                egui::pos2(cx + 3.2, edge_y + 1.4 * inward),
                egui::pos2(cx, edge_y + 3.2 * inward),
                egui::pos2(cx - 3.2, edge_y + 1.4 * inward),
            ],
            notch_col,
            Stroke::NONE,
        ));
        shapes.push(egui::Shape::line_segment(
            [
                egui::pos2(cx - 12.0, edge_y + 0.5 * inward),
                egui::pos2(cx - 4.5, edge_y + 0.5 * inward),
            ],
            Stroke::new(1.0_f32, notch_col),
        ));
        shapes.push(egui::Shape::line_segment(
            [
                egui::pos2(cx + 4.5, edge_y + 0.5 * inward),
                egui::pos2(cx + 12.0, edge_y + 0.5 * inward),
            ],
            Stroke::new(1.0_f32, notch_col),
        ));
    }

    egui::Shape::Vec(shapes)
}

/// Builds a clean whole-card frame for regular list rows:
/// sleek gold border when selected (smoothly melting from bright blue on click),
/// crisp bright blue border on hover, subtle border at rest.
pub(super) fn build_list_card_frame_shapes(
    rect: egui::Rect,
    is_selected: bool,
    is_hovered: bool,
    sel_blend: f32,
    accent: Color32,
) -> egui::Shape {
    let fill = if is_selected {
        lerp_color(BG_HOVER_BLUE, BG_HOVER, sel_blend)
    } else if is_hovered {
        BG_HOVER_BLUE
    } else {
        BG_CARD_ALT
    };
    let (stroke_w, border) = if is_selected {
        (1.25_f32, lerp_color(ACCENT_HOVER_BLUE, accent, sel_blend))
    } else if is_hovered {
        (1.25_f32, ACCENT_HOVER_BLUE)
    } else {
        (1.0_f32, BORDER_SUBTLE)
    };
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(rect, CornerRadius::same(3), fill),
        egui::Shape::rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(stroke_w, border),
            egui::StrokeKind::Inside,
        ),
    ])
}


/// Allocates an exact-width card whose inner content ALWAYS uses a `top_down` vertical layout,
/// regardless of whether the parent container is `horizontal`, `horizontal_top`, or `bottom_up`.
pub(super) fn column_card(
    ui: &mut egui::Ui,
    outer_width: f32,
    min_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let w = outer_width.max(120.0);
    // Margin::same(14) = 28px + 1px stroke on each side = 30px chrome total.
    let chrome = 30.0;
    let inner_w = (w - chrome).max(80.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, min_height),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            ui.set_min_width(w);
            ui.set_max_width(w);
            egui::Frame::new()
                .fill(BG_CARD)
                .corner_radius(CornerRadius::same(3))
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    if min_height > chrome {
                        ui.set_min_height(min_height - chrome);
                    }
                    ui.vertical(add_contents);
                });
        },
    );
}

/// Fixed-width right-aligned tabular slot so adjacent columns never jitter with value width.
pub(super) fn right_aligned_slot(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            add_contents(ui);
        },
    );
}

/// Shared toolbar control height across PoE 1 and PoE 2 action/filter strips.
pub(super) const TOOLBAR_ROW_H: f32 = 28.0;

/// Renders a fixed-height, strictly vertically centered horizontal toolbar row so labels,
/// search inputs, combo boxes, action buttons, and right-aligned toggles all share one exact
/// horizontal centerline (eliminating `horizontal_wrapped` top-edge drift).
pub(super) fn toolbar_row(
    ui: &mut egui::Ui,
    height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width().max(80.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(w);
            ui.set_max_width(w);
            ui.set_min_height(height);
            ui.set_max_height(height);
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.spacing_mut().interact_size.y = height;
            add_contents(ui);
        },
    );
}

/// Fixed-height segmented toggle pill styled for the active game mode (`ModeTheme`),
/// matching `TOOLBAR_ROW_H` cleanly alongside search inputs, combo boxes, and buttons.
pub(super) fn toolbar_toggle_pill(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    height: f32,
    theme: ModeTheme,
) -> bool {
    let fill = if selected {
        theme.selection_bg
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, theme.accent)
    } else {
        Stroke::new(1.0_f32, Color32::TRANSPARENT)
    };
    let text_col = if selected {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .font(PoeWealthApp::font_mono(11.0))
                .color(text_col),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(3))
        .min_size(Vec2::new(0.0, height)),
    )
    .clicked()
}

/// Paints the exact `local.poe.wealth.svg` app emblem (`viewBox="0 0 128 128"`) directly as
/// anti-aliased vectors with the active game mode's accent tint.
pub(super) fn paint_poe_wealth_logo_tinted(painter: &egui::Painter, rect: egui::Rect, accent: Color32) {
    let side = rect.width().min(rect.height());
    let origin = egui::pos2(rect.center().x - side * 0.5, rect.center().y - side * 0.5);
    let s = side / 128.0;
    let pt = |x: f32, y: f32| egui::pos2(origin.x + x * s, origin.y + y * s);

    // Rounded dark obsidian tile (`x=6..122, y=6..122, rx=24`)
    let tile = egui::Rect::from_min_max(pt(6.0, 6.0), pt(122.0, 122.0));
    let rx = (24.0 * s).round().clamp(3.0, 12.0) as u8;
    painter.rect_filled(tile, CornerRadius::same(rx), Color32::from_rgb(17, 21, 29));
    // Subtle top sheen echoing the SVG's `#171b24 -> #0b0d11` diagonal gradient
    let sheen = egui::Rect::from_min_max(tile.min, egui::pos2(tile.max.x, tile.center().y));
    painter.rect_filled(
        sheen,
        CornerRadius {
            nw: rx,
            ne: rx,
            sw: 0,
            se: 0,
        },
        Color32::from_rgba_unmultiplied(36, 44, 60, 42),
    );
    painter.rect_stroke(
        tile,
        CornerRadius::same(rx),
        Stroke::new((3.0 * s).max(1.0), Color32::from_rgb(44, 52, 69)),
        egui::StrokeKind::Inside,
    );

    // Inner translucent accent diamond (`64,42 82,64 64,86 46,64`, opacity 0.22)
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(64.0, 42.0),
            pt(82.0, 64.0),
            pt(64.0, 86.0),
            pt(46.0, 64.0),
        ],
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 56),
        Stroke::NONE,
    ));

    // Outer accent diamond (`64,24 98,64 64,104 30,64`, stroke-width 6)
    painter.add(egui::Shape::closed_line(
        vec![
            pt(64.0, 24.0),
            pt(98.0, 64.0),
            pt(64.0, 104.0),
            pt(30.0, 64.0),
        ],
        Stroke::new((6.0 * s).max(1.5), accent),
    ));

    // Crisp ascending trend polyline (`38,76 54,60 66,70 88,46`, stroke-width 5.5)
    painter.add(egui::Shape::line(
        vec![
            pt(38.0, 76.0),
            pt(54.0, 60.0),
            pt(66.0, 70.0),
            pt(88.0, 46.0),
        ],
        Stroke::new((5.5 * s).max(1.35), Color32::from_rgb(236, 239, 244)),
    ));

    // Accent peak dot (`cx=88, cy=46, r=4.5`)
    painter.circle_filled(pt(88.0, 46.0), (4.5 * s).max(1.4), accent);
}


#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(super) struct SearchInputOutput {
    pub(super) outer_rect: egui::Rect,
    pub(super) changed: bool,
    pub(super) has_focus: bool,
    pub(super) backspace_rect: egui::Rect,
    pub(super) clear_rect: egui::Rect,
}

/// Crisp vector backspace icon (tapered left-pointing silhouette with a delicate inner `x`).
pub(super) fn paint_backspace_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let pts = vec![
        egui::pos2(c.x - 6.0, c.y),
        egui::pos2(c.x - 2.1, c.y - 4.1),
        egui::pos2(c.x + 5.7, c.y - 4.1),
        egui::pos2(c.x + 5.7, c.y + 4.1),
        egui::pos2(c.x - 2.1, c.y + 4.1),
    ];
    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.3_f32, color)));
    let ix = c.x + 1.7;
    let iy = c.y;
    let r = 1.9_f32;
    let st = Stroke::new(1.25_f32, color);
    painter.line_segment([egui::pos2(ix - r, iy - r), egui::pos2(ix + r, iy + r)], st);
    painter.line_segment([egui::pos2(ix - r, iy + r), egui::pos2(ix + r, iy - r)], st);
}

/// Crisp vector clear-all `x` icon.
pub(super) fn paint_clear_x_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let c = rect.center();
    let r = 3.7_f32;
    let st = Stroke::new(1.45_f32, color);
    painter.line_segment(
        [egui::pos2(c.x - r, c.y - r), egui::pos2(c.x + r, c.y + r)],
        st,
    );
    painter.line_segment(
        [egui::pos2(c.x - r, c.y + r), egui::pos2(c.x + r, c.y - r)],
        st,
    );
}

/// Renders a low-opacity italic placeholder inside a single-line `TextEdit` rect (bypassing
/// `Visuals::override_text_color`) that smoothly fades out and disappears once focused.
pub(crate) fn paint_faded_input_hint(
    ui: &egui::Ui,
    edit_resp: &egui::Response,
    is_empty: bool,
    hint: &str,
    font_size: f32,
    left_inset: f32,
) {
    let focus_t = ui.ctx().animate_bool_with_time(
        edit_resp.id.with("hint_focus_fade"),
        edit_resp.has_focus(),
        0.13,
    );
    if !is_empty || hint.is_empty() {
        return;
    }
    let alpha = ((1.0 - focus_t) * 108.0).round().clamp(0.0, 108.0) as u8;
    if alpha <= 2 {
        return;
    }
    let col = Color32::from_rgba_unmultiplied(144, 156, 178, alpha);
    let clip_r = edit_resp.rect.shrink2(Vec2::new(1.0, 0.0));
    if clip_r.width() <= 6.0 {
        return;
    }
    let p = ui.painter_at(clip_r);
    let galley = p.layout_no_wrap(hint.to_string(), PoeWealthApp::font_italic(font_size), col);
    let pos = egui::pos2(
        edit_resp.rect.left() + left_inset,
        edit_resp.rect.center().y - galley.size().y * 0.5,
    );
    p.galley(pos, galley, col);
}

/// Unified obsidian search input box with inline, smoothly-animated vector Backspace
/// (erase one character) and Clear (`x`, erase full query) buttons.
pub(super) fn render_search_input_with_actions(
    ui: &mut egui::Ui,
    id_salt: &str,
    query: &mut String,
    hint: &str,
    total_w: f32,
    height: f32,
) -> SearchInputOutput {
    let edit_id = ui.make_persistent_id(id_salt);
    let btn_sz = Vec2::new(22.0, (height - 6.0).max(20.0));
    let left_pad = 8.0_f32;
    let right_pad = 3.0_f32;
    let divider_w = 5.0_f32;
    let btn_gap = 2.0_f32;
    let actions_w = divider_w + btn_sz.x + btn_gap + btn_sz.x;
    let text_w = (total_w - left_pad - right_pad - actions_w - 4.0).max(40.0);

    let mut changed = false;
    let mut has_focus = false;
    let mut outer_hovered = false;
    let mut backspace_rect = egui::Rect::NOTHING;
    let mut clear_rect = egui::Rect::NOTHING;

    let frame_resp = egui::Frame::new()
        .fill(BG_INPUT)
        .corner_radius(CornerRadius::same(3))
        .stroke(Stroke::NONE)
        .inner_margin(Margin {
            left: left_pad as i8,
            right: right_pad as i8,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((total_w - left_pad - right_pad).max(60.0), height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.spacing_mut().interact_size.y = height;

                    let edit_resp = ui.add(
                        egui::TextEdit::singleline(query)
                            .id(edit_id)
                            .frame(false)
                            .margin(Margin::symmetric(0, 5))
                            .desired_width(text_w)
                            .min_size(Vec2::new(text_w, height))
                            .vertical_align(egui::Align::Center),
                    );
                    paint_faded_input_hint(ui, &edit_resp, query.is_empty(), hint, 12.5, 1.0);
                    if edit_resp.changed() {
                        changed = true;
                    }
                    has_focus = edit_resp.has_focus();
                    outer_hovered |= edit_resp.hovered();

                    ui.add_space(4.0);

                    let has_text = !query.is_empty();
                    // Delicate hairline separator between input text and action buttons
                    let (div_r, _) =
                        ui.allocate_exact_size(Vec2::new(divider_w, height), egui::Sense::hover());
                    let div_alpha = if has_text { 155 } else { 70 };
                    ui.painter().line_segment(
                        [
                            egui::pos2(div_r.center().x, div_r.center().y - 7.0),
                            egui::pos2(div_r.center().x, div_r.center().y + 7.0),
                        ],
                        Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(
                                BORDER_STRONG.r(),
                                BORDER_STRONG.g(),
                                BORDER_STRONG.b(),
                                div_alpha,
                            ),
                        ),
                    );

                    // Helper to paint an inline action icon button with smooth cubic hover transition
                    let paint_action_btn =
                        |ui: &mut egui::Ui,
                         anim_key: &str,
                         enabled: bool,
                         accent: Color32,
                         tip: &str,
                         draw_icon: &dyn Fn(&egui::Painter, egui::Rect, Color32)|
                         -> (egui::Rect, bool, bool) {
                            let sense = if enabled {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            };
                            let (r, resp) = ui.allocate_exact_size(btn_sz, sense);
                            let hovered =
                                enabled && (resp.hovered() || resp.is_pointer_button_down_on());
                            let raw_t = ui.ctx().animate_bool_with_time(
                                ui.make_persistent_id((id_salt, anim_key)),
                                hovered,
                                0.15,
                            );
                            let ease = raw_t * raw_t * (3.0 - 2.0 * raw_t);
                            if ease > 0.002 {
                                let fill_a = if resp.is_pointer_button_down_on() {
                                    48.0
                                } else {
                                    26.0 * ease
                                } as u8;
                                let stroke_a = (130.0 * ease) as u8;
                                ui.painter().rect(
                                    r,
                                    CornerRadius::same(3),
                                    Color32::from_rgba_unmultiplied(
                                        accent.r(),
                                        accent.g(),
                                        accent.b(),
                                        fill_a,
                                    ),
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(
                                            accent.r(),
                                            accent.g(),
                                            accent.b(),
                                            stroke_a,
                                        ),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let icon_col = if !enabled {
                                Color32::from_rgba_unmultiplied(
                                    TEXT_MUTED.r(),
                                    TEXT_MUTED.g(),
                                    TEXT_MUTED.b(),
                                    88,
                                )
                            } else {
                                lerp_color(TEXT_SECONDARY, accent, ease)
                            };
                            draw_icon(ui.painter(), r, icon_col);
                            let resp = if enabled {
                                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(tip)
                            } else {
                                resp
                            };
                            (r, enabled && resp.clicked(), resp.hovered())
                        };

                    let mode_accent = ui.visuals().selection.stroke.color;
                    let (bs_r, bs_clicked, bs_hov) = paint_action_btn(
                        ui,
                        "backspace",
                        has_text,
                        mode_accent,
                        "Erase one character",
                        &paint_backspace_icon,
                    );
                    backspace_rect = bs_r;
                    outer_hovered |= bs_hov;

                    ui.add_space(btn_gap);

                    let (cl_r, cl_clicked, cl_hov) = paint_action_btn(
                        ui,
                        "clear",
                        has_text,
                        ACCENT_RED,
                        "Clear search query",
                        &paint_clear_x_icon,
                    );
                    clear_rect = cl_r;
                    outer_hovered |= cl_hov;

                    if bs_clicked && !query.is_empty() {
                        query.pop();
                        changed = true;
                        has_focus = true;
                        ui.ctx().memory_mut(|m| m.request_focus(edit_id));
                        let new_len = query.chars().count();
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                                egui::text::CCursor::new(new_len),
                            )));
                            st.store(ui.ctx(), edit_id);
                        }
                    } else if cl_clicked && !query.is_empty() {
                        query.clear();
                        changed = true;
                        has_focus = true;
                        ui.ctx().memory_mut(|m| m.request_focus(edit_id));
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                                egui::text::CCursor::new(0),
                            )));
                            st.store(ui.ctx(), edit_id);
                        }
                    }
                },
            );
        });

    let outer_rect = frame_resp.response.rect;
    outer_hovered |= frame_resp.response.hovered();
    let mode_accent = ui.visuals().selection.stroke.color;
    let border_col = if has_focus {
        mode_accent
    } else if outer_hovered {
        BORDER_STRONG
    } else {
        BORDER_SUBTLE
    };
    ui.painter().rect_stroke(
        outer_rect,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, border_col),
        egui::StrokeKind::Inside,
    );

    SearchInputOutput {
        outer_rect,
        changed,
        has_focus,
        backspace_rect,
        clear_rect,
    }
}

/// Crisp vector notification bell toggle button (zero emoji):
/// mode-accent filled bell + sound arcs when armed; muted outline bell + mute slash when off.
pub(super) fn paint_bell_button(
    painter: &egui::Painter,
    rect: egui::Rect,
    active: bool,
    hovered: bool,
    theme: ModeTheme,
) {
    let bg = if active {
        Color32::from_rgba_unmultiplied(theme.accent.r(), theme.accent.g(), theme.accent.b(), 28)
    } else if hovered {
        BG_HOVER
    } else {
        BG_CARD_ALT
    };
    let border = if active {
        theme.accent_dim
    } else if hovered {
        BORDER_STRONG
    } else {
        BORDER_SUBTLE
    };
    painter.rect_filled(rect, CornerRadius::same(4), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );

    let c = rect.center();
    let fg = if active {
        theme.accent
    } else if hovered {
        TEXT_SECONDARY
    } else {
        TEXT_MUTED
    };

    // Top tiny bell finial
    painter.circle_filled(egui::pos2(c.x, c.y - 5.8), 1.1, fg);

    // Bell body trapezoid + rounded top crown
    let crown_c = egui::pos2(c.x, c.y - 2.2);
    let body_pts = vec![
        egui::pos2(c.x - 3.2, c.y - 2.2),
        egui::pos2(c.x + 3.2, c.y - 2.2),
        egui::pos2(c.x + 4.8, c.y + 3.2),
        egui::pos2(c.x - 4.8, c.y + 3.2),
    ];
    if active {
        painter.circle_filled(crown_c, 3.2, fg);
        painter.add(egui::Shape::convex_polygon(body_pts, fg, Stroke::NONE));
        // Subtle sound vibration bars on both sides
        painter.line_segment(
            [
                egui::pos2(c.x - 6.6, c.y - 2.4),
                egui::pos2(c.x - 6.6, c.y + 0.8),
            ],
            Stroke::new(1.2_f32, theme.accent),
        );
        painter.line_segment(
            [
                egui::pos2(c.x + 6.6, c.y - 2.4),
                egui::pos2(c.x + 6.6, c.y + 0.8),
            ],
            Stroke::new(1.2_f32, theme.accent),
        );
    } else {
        painter.circle_stroke(crown_c, 3.1, Stroke::new(1.2_f32, fg));
        painter.line_segment(
            [
                egui::pos2(c.x - 3.1, c.y - 1.5),
                egui::pos2(c.x - 4.6, c.y + 3.1),
            ],
            Stroke::new(1.2_f32, fg),
        );
        painter.line_segment(
            [
                egui::pos2(c.x + 3.1, c.y - 1.5),
                egui::pos2(c.x + 4.6, c.y + 3.1),
            ],
            Stroke::new(1.2_f32, fg),
        );
        // Diagonal mute slash when disabled
        painter.line_segment(
            [
                egui::pos2(c.x - 5.4, c.y - 5.2),
                egui::pos2(c.x + 5.4, c.y + 5.2),
            ],
            Stroke::new(1.3_f32, BORDER_STRONG),
        );
    }

    // Bottom rim + clapper
    painter.line_segment(
        [
            egui::pos2(c.x - 5.3, c.y + 3.2),
            egui::pos2(c.x + 5.3, c.y + 3.2),
        ],
        Stroke::new(1.3_f32, fg),
    );
    painter.circle_filled(egui::pos2(c.x, c.y + 5.1), 1.3, fg);
}


/// Paints an obsidian folder-tab cap clipped flush at `shelf_y` and returns `(left, right, top)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_folder_tab_cap_accent(
    ui: &egui::Ui,
    label: &str,
    x: f32,
    w: f32,
    slot_top: f32,
    shelf_y: f32,
    active: bool,
    hovered: bool,
    is_dragged: bool,
    accent: Color32,
) -> (f32, f32, f32) {
    let rounding = CornerRadius {
        nw: 4,
        ne: 4,
        sw: 0,
        se: 0,
    };
    let font = if active {
        PoeWealthApp::font_semibold(12.5)
    } else {
        FontId::proportional(12.5)
    };
    let tab_rect = if active || is_dragged {
        egui::Rect::from_min_max(egui::pos2(x, slot_top), egui::pos2(x + w, shelf_y + 2.0))
    } else {
        egui::Rect::from_min_max(
            egui::pos2(x, slot_top + 4.0),
            egui::pos2(x + w, shelf_y - 0.5),
        )
    };
    let fill = if active || is_dragged {
        BG_CANVAS
    } else if hovered {
        BG_HOVER
    } else {
        BG_CARD_ALT
    };
    let border_col = if is_dragged {
        accent
    } else if active {
        BORDER_STRONG
    } else {
        BORDER_SUBTLE
    };
    let clip = egui::Rect::from_min_max(
        egui::pos2(tab_rect.left() - 1.0, tab_rect.top() - 1.0),
        egui::pos2(tab_rect.right() + 1.0, shelf_y),
    );
    let p_clipped = ui.painter_at(clip);
    p_clipped.rect_filled(tab_rect, rounding, fill);
    let stroke_rect =
        egui::Rect::from_min_max(tab_rect.min, egui::pos2(tab_rect.max.x, shelf_y + 6.0));
    p_clipped.rect_stroke(
        stroke_rect,
        rounding,
        Stroke::new(if is_dragged { 1.25_f32 } else { 1.0_f32 }, border_col),
        egui::StrokeKind::Inside,
    );
    let text_col = if is_dragged {
        accent
    } else if active || hovered {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    ui.painter().text(
        egui::pos2(tab_rect.center().x, (tab_rect.top() + shelf_y) * 0.5 + 1.0),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        text_col,
    );
    (tab_rect.left(), tab_rect.right(), tab_rect.top())
}

/// Paints the split shelf hairline around an active folder tab plus its animated accent top lip.
/// Returns `true` while the lip animation is in flight so the caller can request a repaint.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_folder_shelf_hairline_and_lip_accent(
    p: &egui::Painter,
    left_edge: f32,
    right_edge: f32,
    shelf_y: f32,
    active_bounds: (f32, f32, f32),
    lip_from: Option<(f32, f32)>,
    anim_start: Instant,
    pin_live: bool,
    accent: Color32,
) -> bool {
    let (al, ar, at) = active_bounds;
    if al > left_edge {
        p.line_segment(
            [
                egui::pos2(left_edge, shelf_y - 0.5),
                egui::pos2(al + 0.5, shelf_y - 0.5),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );
    }
    if right_edge > ar {
        p.line_segment(
            [
                egui::pos2(ar - 0.5, shelf_y - 0.5),
                egui::pos2(right_edge, shelf_y - 0.5),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );
    }
    let mut animating = false;
    let (gl, gr) = if pin_live {
        (al, ar)
    } else {
        let t = (anim_start.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        if lip_from.is_some() && t < 1.0 {
            animating = true;
        }
        match lip_from {
            Some((fl, fr)) if t < 1.0 => (egui::lerp(fl..=al, ease), egui::lerp(fr..=ar, ease)),
            _ => (al, ar),
        }
    };
    p.rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(gl + 3.0, at + 0.5),
            egui::pos2(gr - 3.0, at + 3.0),
        ),
        CornerRadius {
            nw: 3,
            ne: 3,
            sw: 0,
            se: 0,
        },
        accent,
    );
    animating
}

/// Shared themed subtab pill button used across Snapshots, Character, and PoE 2 views.
pub(super) fn subtab_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    height: f32,
    theme: ModeTheme,
) -> bool {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(if active {
                PoeWealthApp::font_semibold(11.0)
            } else {
                FontId::proportional(11.0)
            })
            .color(if active { theme.accent } else { TEXT_SECONDARY }),
    )
    .fill(if active { theme.accent_fill } else { BG_CARD_ALT })
    .stroke(Stroke::new(
        1.0_f32,
        if active { theme.accent_dim } else { BORDER_SUBTLE },
    ))
    .corner_radius(CornerRadius::same(3))
    .min_size(Vec2::new(0.0, height));
    ui.add(btn).clicked()
}

