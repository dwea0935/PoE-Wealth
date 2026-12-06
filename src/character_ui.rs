use super::*;
use crate::poe_api::{CharacterGearSnapshot, CharacterItem, ItemSocket};

/// Stable selection identifier for any inspectable item on the Character tab
/// (equipped slot, flask, passive jewel, or socketed gem/Abyssal Jewel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CharItemRef {
    Slot(String),
    Flask(u16),
    PassiveJewel(usize),
    Socketed { slot: String, index: usize },
}

#[derive(Debug, Clone, Default)]
pub(super) struct CharacterTabUiState {
    pub weapon_set_two: bool,
    pub pinned_item: Option<CharItemRef>,
    pub hovered_item: Option<CharItemRef>,
    pub hovered_gem: Option<CharItemRef>,
    pub show_all_gems: bool,
    /// Tracks which character name we already auto-requested once so failed syncs don't loop.
    pub auto_requested_char: Option<String>,
}

fn slot_display_label(inventory_id: &str) -> &'static str {
    match inventory_id {
        "Weapon" => "Main Hand",
        "Offhand" => "Off Hand",
        "Weapon2" => "Swap Main Hand",
        "Offhand2" => "Swap Off Hand",
        "Helm" => "Helmet",
        "BodyArmour" => "Body Armour",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Belt" => "Belt",
        "Amulet" => "Amulet",
        "Ring" => "Left Ring",
        "Ring2" => "Right Ring",
        "Trinket" => "Trinket",
        "Flask" => "Flask",
        "PassiveJewels" => "Passive Jewel",
        _ => "Gear",
    }
}

fn socket_color_rgb(colour: &str) -> Color32 {
    match colour.trim().to_ascii_uppercase().as_str() {
        "R" | "S" => Color32::from_rgb(214, 72, 68),
        "G" | "D" => Color32::from_rgb(76, 194, 108),
        "B" | "I" => Color32::from_rgb(82, 146, 232),
        "W" => Color32::from_rgb(232, 234, 240),
        "A" => Color32::from_rgb(54, 60, 72),
        "DV" => Color32::from_rgb(196, 168, 92),
        _ => Color32::from_rgb(180, 186, 198),
    }
}

fn influence_display_name(raw: &str) -> &'static str {
    match raw.to_ascii_lowercase().as_str() {
        "shaper" => "Shaper",
        "elder" => "Elder",
        "crusader" => "Crusader",
        "redeemer" => "Redeemer",
        "hunter" => "Hunter",
        "warlord" => "Warlord",
        _ => "Influenced",
    }
}

/// Computes deterministic pixel rectangles for the authentic Path of Exile paper-doll
/// equipment layout (5 columns, top-aligned `Weapon / Helm / Offhand`, bottom-aligned
/// `Gloves / Belt / Boots`, total width `8u + 4g`, total height `6u + 2g`).
pub(super) fn paper_doll_slot_rects(
    origin: egui::Pos2,
    u: f32,
    g: f32,
    weapon_set_two: bool,
) -> [(&'static str, egui::Rect); 11] {
    let col0 = origin.x;
    let col1 = col0 + 2.0 * u + g;
    let col2 = col1 + u + g;
    let col3 = col2 + 2.0 * u + g;
    let col4 = col3 + u + g;
    let y0 = origin.y;

    let weapon_id = if weapon_set_two { "Weapon2" } else { "Weapon" };
    let offhand_id = if weapon_set_two { "Offhand2" } else { "Offhand" };

    [
        (
            weapon_id,
            egui::Rect::from_min_size(egui::pos2(col0, y0), Vec2::new(2.0 * u, 4.0 * u)),
        ),
        (
            "Gloves",
            egui::Rect::from_min_size(
                egui::pos2(col0, y0 + 4.0 * u + 2.0 * g),
                Vec2::new(2.0 * u, 2.0 * u),
            ),
        ),
        (
            "Trinket",
            egui::Rect::from_min_size(egui::pos2(col1, y0 + 2.0 * u + g), Vec2::new(u, u)),
        ),
        (
            "Ring",
            egui::Rect::from_min_size(egui::pos2(col1, y0 + 4.0 * u + g), Vec2::new(u, u)),
        ),
        (
            "Helm",
            egui::Rect::from_min_size(egui::pos2(col2, y0), Vec2::new(2.0 * u, 2.0 * u)),
        ),
        (
            "BodyArmour",
            egui::Rect::from_min_size(
                egui::pos2(col2, y0 + 2.0 * u + g),
                Vec2::new(2.0 * u, 3.0 * u),
            ),
        ),
        (
            "Belt",
            egui::Rect::from_min_size(
                egui::pos2(col2, y0 + 5.0 * u + 2.0 * g),
                Vec2::new(2.0 * u, u),
            ),
        ),
        (
            "Amulet",
            egui::Rect::from_min_size(egui::pos2(col3, y0 + 2.0 * u + g), Vec2::new(u, u)),
        ),
        (
            "Ring2",
            egui::Rect::from_min_size(egui::pos2(col3, y0 + 4.0 * u + g), Vec2::new(u, u)),
        ),
        (
            offhand_id,
            egui::Rect::from_min_size(egui::pos2(col4, y0), Vec2::new(2.0 * u, 4.0 * u)),
        ),
        (
            "Boots",
            egui::Rect::from_min_size(
                egui::pos2(col4, y0 + 4.0 * u + 2.0 * g),
                Vec2::new(2.0 * u, 2.0 * u),
            ),
        ),
    ]
}

fn resolve_char_item<'a>(
    snap: &'a CharacterGearSnapshot,
    item_ref: &CharItemRef,
) -> Option<(&'a CharacterItem, String)> {
    match item_ref {
        CharItemRef::Slot(slot) => snap
            .item_in_slot(slot)
            .map(|i| (i, slot_display_label(slot).to_string())),
        CharItemRef::Flask(idx) => snap
            .flask_in_slot(*idx)
            .map(|i| (i, format!("Flask {}", idx + 1))),
        CharItemRef::PassiveJewel(idx) => snap
            .passive_jewels
            .get(*idx)
            .map(|i| (i, "Passive Tree Jewel".to_string())),
        CharItemRef::Socketed { slot, index } => {
            let parent = snap.item_in_slot(slot)?;
            let child = parent.socketed_items.get(*index)?;
            let kind = if child.is_abyss_jewel {
                "Abyssal Jewel"
            } else {
                "Socketed Gem"
            };
            Some((child, format!("{kind} · {}", slot_display_label(slot))))
        }
    }
}

fn default_selected_item(
    snap: &CharacterGearSnapshot,
    weapon_set_two: bool,
) -> Option<CharItemRef> {
    let preferred = if weapon_set_two {
        [
            "BodyArmour",
            "Weapon2",
            "Offhand2",
            "Helm",
            "Gloves",
            "Boots",
            "Belt",
            "Amulet",
            "Ring",
            "Ring2",
            "Trinket",
        ]
    } else {
        [
            "BodyArmour",
            "Weapon",
            "Offhand",
            "Helm",
            "Gloves",
            "Boots",
            "Belt",
            "Amulet",
            "Ring",
            "Ring2",
            "Trinket",
        ]
    };
    for slot in preferred {
        if snap.item_in_slot(slot).is_some() {
            return Some(CharItemRef::Slot(slot.to_string()));
        }
    }
    for i in 0..5 {
        if snap.flask_in_slot(i).is_some() {
            return Some(CharItemRef::Flask(i));
        }
    }
    if !snap.passive_jewels.is_empty() {
        return Some(CharItemRef::PassiveJewel(0));
    }
    None
}

/// Paints authentic miniature Path of Exile socket circles and gold-bronze link bars
/// over an equipment slot in PoE's serpentine 2-column order (`0->1, 1v2, 2<-3, 3v4, 4->5`)
/// or single vertical column for 1-wide weapons / narrow slots.
fn paint_item_sockets_overlay(painter: &egui::Painter, rect: egui::Rect, item: &CharacterItem) {
    if item.sockets.is_empty() {
        return;
    }
    let n = item.sockets.len().min(6);
    let single_col = item.w <= 1 || rect.width() < 64.0 || n == 1;
    let cols = if single_col { 1 } else { 2 };
    let rows = n.div_ceil(cols);

    let radius = if rect.width() < 56.0 || rect.height() < 70.0 {
        5.5_f32
    } else {
        6.5_f32
    };
    let step_x = radius * 2.0 + 7.5;
    let step_y = radius * 2.0 + 7.5;
    let grid_w = (cols as f32 - 1.0) * step_x;
    let grid_h = (rows as f32 - 1.0) * step_y;
    let start_x = rect.center().x - grid_w * 0.5;
    let start_y = rect.center().y - grid_h * 0.5;

    let mut centers = Vec::with_capacity(n);
    for idx in 0..n {
        let row = idx / cols;
        let col = if cols == 1 {
            0
        } else if row % 2 == 0 {
            idx % 2
        } else {
            1 - (idx % 2)
        };
        centers.push(egui::pos2(
            start_x + col as f32 * step_x,
            start_y + row as f32 * step_y,
        ));
    }

    // Subtle dark backing halo behind socket cluster so sockets stay legible over bright art
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for c in &centers {
        min_x = min_x.min(c.x - radius - 3.0);
        min_y = min_y.min(c.y - radius - 3.0);
        max_x = max_x.max(c.x + radius + 3.0);
        max_y = max_y.max(c.y + radius + 3.0);
    }
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(min_x, min_y), egui::pos2(max_x, max_y)),
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(6, 8, 12, 145),
    );

    // Draw link connectors first so socket bezels sit crisply on top
    for i in 0..n.saturating_sub(1) {
        if item.sockets[i].group == item.sockets[i + 1].group {
            painter.line_segment(
                [centers[i], centers[i + 1]],
                Stroke::new(3.5_f32, Color32::from_rgb(20, 17, 12)),
            );
            painter.line_segment(
                [centers[i], centers[i + 1]],
                Stroke::new(2.0_f32, Color32::from_rgb(208, 174, 114)),
            );
        }
    }

    // Draw sockets with recessed core & coloured ring (filled dot if a gem/jewel occupies it)
    for (idx, center) in centers.iter().enumerate() {
        let sock = &item.sockets[idx];
        let col = socket_color_rgb(&sock.colour);
        let occupied = item
            .socketed_items
            .iter()
            .any(|s| s.socket_index == Some(idx as u8));

        painter.circle_filled(*center, radius + 1.0, Color32::from_rgb(10, 11, 15));
        if sock.colour.eq_ignore_ascii_case("A") {
            // Abyssal socket: crisp diamond/octagon feel with slate-gold rim
            painter.circle_filled(
                *center,
                radius - 0.5,
                if occupied {
                    Color32::from_rgb(56, 130, 118)
                } else {
                    Color32::from_rgb(22, 25, 32)
                },
            );
            painter.circle_stroke(
                *center,
                radius,
                Stroke::new(1.5_f32, Color32::from_rgb(174, 146, 92)),
            );
        } else {
            painter.circle_filled(
                *center,
                radius - 1.2,
                if occupied {
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 215)
                } else {
                    Color32::from_rgb(18, 20, 26)
                },
            );
            painter.circle_stroke(*center, radius, Stroke::new(1.6_f32, col));
            if occupied {
                painter.circle_filled(
                    egui::pos2(center.x - radius * 0.25, center.y - radius * 0.25),
                    (radius * 0.26).max(1.2),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 165),
                );
            }
        }
    }
}

fn format_socket_summary(sockets: &[ItemSocket], links: u8) -> String {
    if sockets.is_empty() {
        return String::new();
    }
    let mut seq = String::new();
    for (idx, sock) in sockets.iter().enumerate() {
        if idx > 0 {
            if sockets[idx - 1].group == sock.group {
                seq.push('-');
            } else {
                seq.push(' ');
            }
        }
        seq.push_str(&sock.colour);
    }
    if links >= 2 {
        format!("Sockets: {} ({}-Link)  [{}]", sockets.len(), links, seq)
    } else {
        format!("Sockets: {}  [{}]", sockets.len(), seq)
    }
}

impl PoeWealthApp {
    pub(super) fn render_character(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let avail_w = (ui.available_width() - 2.0).max(320.0);

        // Auto-load gear once when entering the Character tab for a bound character
        let active_char = state.config.character_name.trim().to_string();
        if state.is_account_bound()
            && !active_char.is_empty()
            && !state.character_gear_loading
            && state
                .character_gear
                .as_ref()
                .is_none_or(|g| !g.character_name.eq_ignore_ascii_case(&active_char))
            && self.char_ui.auto_requested_char.as_deref() != Some(active_char.as_str())
        {
            self.char_ui.auto_requested_char = Some(active_char.clone());
            self.char_ui.pinned_item = None;
            self.char_ui.hovered_item = None;
            self.handle.send(TrackerCommand::FetchCharacterGear);
        }

        // Keep requesting smooth repaint while loading character gear
        if state.character_gear_loading {
            ui.ctx().request_repaint();
        }

        // Clear frame hover state at the start of every frame; re-populated by slot/flask/jewel/gem tiles
        let mut frame_hovered: Option<CharItemRef> = None;
        let mut frame_hovered_gem: Option<CharItemRef> = None;

        // 1. Compact Character Header Bar (exact `46px` height)
        let header_inner_h = 30.0_f32;
        egui::Frame::new()
            .fill(BG_CARD)
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                let inner_w = (avail_w - 30.0).max(200.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, header_inner_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                    let char_meta = state.characters.iter().find(|c| {
                        c.name
                            .eq_ignore_ascii_case(&state.config.character_name)
                    });
                    let title_name = state
                        .character_gear
                        .as_ref()
                        .map(|g| g.character_name.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            (!state.config.character_name.trim().is_empty())
                                .then_some(state.config.character_name.as_str())
                        })
                        .unwrap_or("No Character Selected");

                    ui.label(
                        RichText::new(title_name)
                            .font(Self::font_poe_bold(16.0))
                            .color(TEXT_PRIMARY),
                    );

                    let class_str = state
                        .character_gear
                        .as_ref()
                        .map(|g| g.class.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| char_meta.map(|c| c.class.as_str()))
                        .unwrap_or("");
                    let level_num = state
                        .character_gear
                        .as_ref()
                        .map(|g| g.level)
                        .filter(|&l| l > 0)
                        .or_else(|| char_meta.map(|c| c.level))
                        .unwrap_or(0);
                    let league_str = state
                        .character_gear
                        .as_ref()
                        .map(|g| g.league.as_str())
                        .filter(|s| !s.is_empty())
                        .or_else(|| char_meta.map(|c| c.league.as_str()))
                        .unwrap_or(state.config.league.as_str());

                    if level_num > 0 || !class_str.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("Lv. {level_num} {class_str}"))
                                .font(Self::font_mono(11.5))
                                .color(ACCENT_GOLD),
                        );
                    }
                    if !league_str.is_empty() {
                        ui.label(
                            RichText::new(format!("·  {league_str}"))
                                .font(Self::font_mono(11.0))
                                .color(TEXT_SECONDARY),
                        );
                    }

                    if let Some(ref snap) = state.character_gear {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(format!(
                                "{} Gear  ·  {} Flasks  ·  {} Jewels  ·  {} Gems",
                                snap.gear_count(),
                                snap.flask_count(),
                                snap.total_jewels(),
                                snap.total_socketed_gems()
                            ))
                            .font(Self::font_mono(10.5))
                            .color(TEXT_MUTED),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Sync Character button
                        let can_sync = state.is_account_bound()
                            && !state.config.character_name.trim().is_empty()
                            && !state.character_gear_loading;
                        let btn_label = if state.character_gear_loading {
                            "Syncing..."
                        } else {
                            "Sync Character"
                        };
                        let sync_btn = ui.add_enabled(
                            can_sync,
                            egui::Button::new(
                                RichText::new(btn_label)
                                    .font(FontId::proportional(11.5))
                                    .color(if can_sync {
                                        Color32::from_rgb(16, 18, 24)
                                    } else {
                                        TEXT_MUTED
                                    }),
                            )
                            .fill(if can_sync { ACCENT_GOLD } else { BG_CARD_ALT })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if can_sync { ACCENT_GOLD } else { BORDER_SUBTLE },
                            ))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(Vec2::new(104.0, 26.0)),
                        );
                        if sync_btn.clicked() {
                            self.char_ui.auto_requested_char =
                                Some(state.config.character_name.clone());
                            self.handle.send(TrackerCommand::FetchCharacterGear);
                        }

                        ui.add_space(6.0);

                        // Weapon Set I / II compact toggle
                        let has_swap = state
                            .character_gear
                            .as_ref()
                            .is_some_and(|g| g.has_weapon_swap());
                        for (is_two, label) in [(true, "Set II"), (false, "Set I")] {
                            let active = self.char_ui.weapon_set_two == is_two;
                            let suffix = if is_two && has_swap { " *" } else { "" };
                            let b = ui.add(
                                egui::Button::new(
                                    RichText::new(format!("{label}{suffix}"))
                                        .font(Self::font_mono(10.5))
                                        .color(if active {
                                            ACCENT_GOLD
                                        } else {
                                            TEXT_SECONDARY
                                        }),
                                )
                                .fill(if active { BG_HOVER } else { BG_CARD_ALT })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if active { ACCENT_GOLD_DIM } else { BORDER_SUBTLE },
                                ))
                                .corner_radius(CornerRadius::same(4))
                                .min_size(Vec2::new(56.0, 26.0)),
                            );
                            if b.clicked() {
                                self.char_ui.weapon_set_two = is_two;
                                // Keep weapon/offhand pin aligned cleanly across swap sets
                                if let Some(CharItemRef::Slot(ref s)) = self.char_ui.pinned_item {
                                    let mapped = match (s.as_str(), is_two) {
                                        ("Weapon", true) => Some("Weapon2"),
                                        ("Offhand", true) => Some("Offhand2"),
                                        ("Weapon2", false) => Some("Weapon"),
                                        ("Offhand2", false) => Some("Offhand"),
                                        _ => None,
                                    };
                                    if let Some(next_slot) = mapped {
                                        self.char_ui.pinned_item =
                                            Some(CharItemRef::Slot(next_slot.to_string()));
                                    }
                                }
                            }
                        }

                        if let Some(ref snap) = state.character_gear {
                            ui.add_space(6.0);
                            let ago = (Utc::now() - snap.fetched_at).num_seconds().max(0);
                            let ago_txt = if ago < 60 {
                                "Synced just now".to_string()
                            } else if ago < 3600 {
                                format!("Synced {}m ago", ago / 60)
                            } else {
                                format!("Synced {}h ago", ago / 3600)
                            };
                            ui.label(
                                RichText::new(ago_txt)
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                },
                );
            });

        ui.add_space(10.0);

        let body_h = (ui.max_rect().bottom() - ui.cursor().top() - 2.0).max(260.0);

        // Unbound / empty states
        if !state.is_account_bound() || state.config.character_name.trim().is_empty() {
            self.render_character_empty_card(
                ui,
                avail_w,
                body_h,
                "Sign In & Select a Character",
                "Connect your Path of Exile account and pick an active character in Settings to inspect equipped gear, flasks, jewels, and skill gems.",
                true,
            );
            return;
        }

        let Some(snap_arc) = state.character_gear.clone() else {
            if state.character_gear_loading {
                self.render_character_empty_card(
                    ui,
                    avail_w,
                    body_h,
                    "Loading Character Equipment...",
                    &format!(
                        "Fetching equipped gear, flasks, and passive-tree jewels for {} from pathofexile.com.",
                        state.config.character_name
                    ),
                    false,
                );
            } else {
                let err_msg = state
                    .character_gear_error
                    .as_deref()
                    .unwrap_or("Click Sync Character to load equipped items and passive jewels.");
                self.render_character_empty_card(
                    ui,
                    avail_w,
                    body_h,
                    "Character Gear Not Loaded",
                    err_msg,
                    false,
                );
            }
            return;
        };
        let snap = snap_arc.as_ref();

        // 2. Main 2-Column Split (authentic Path of Exile orientation):
        //    Left = Character Item Inspector + Socketed Gems, Right = Paper-Doll Equipment + Flasks + Jewels
        let col_gap = 14.0_f32;
        let info_w = (avail_w * 0.365).clamp(396.0, 468.0).min(avail_w * 0.48);
        let doll_panel_w = (avail_w - info_w - col_gap).max(460.0);

        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, body_h),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = col_gap;

                // --- LEFT PANEL: Live Authentic PoE Tooltip Inspector + Socketed Gems ---
                ui.allocate_ui_with_layout(
                    Vec2::new(info_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(info_w);
                            ui.set_max_width(info_w);
                            ui.spacing_mut().item_spacing.y = 10.0;

                            // Determine active item to inspect:
                            // 1) Hovering a gem row in the bottom card always previews that gem live
                            // 2) Otherwise pinned item (if user clicked a slot to lock it)
                            // 3) Otherwise hovered item from the right paper-doll / flasks / jewels
                            // 4) Otherwise default Body/Weapon slot
                            let active_ref = self
                                .char_ui
                                .hovered_gem
                                .clone()
                                .or_else(|| self.char_ui.pinned_item.clone())
                                .or_else(|| self.char_ui.hovered_item.clone())
                                .or_else(|| default_selected_item(snap, self.char_ui.weapon_set_two));

                            let gems_card_h = (body_h * 0.34).clamp(190.0, 260.0);
                            let inspector_card_h = (body_h - gems_card_h - 10.0).max(240.0);

                            // Top Left Card: Authentic PoE Item Tooltip Inspector
                            ui.allocate_ui(Vec2::new(info_w, inspector_card_h), |ui| {
                                egui::Frame::new()
                                    .fill(BG_CARD)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .inner_margin(Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        let inner_w = (info_w - 26.0).max(260.0);
                                        let inner_h = (inspector_card_h - 22.0).max(180.0);
                                        ui.set_min_size(Vec2::new(inner_w, inner_h));
                                        ui.set_max_size(Vec2::new(inner_w, inner_h));

                                        let resolved = active_ref
                                            .as_ref()
                                            .and_then(|r| resolve_char_item(snap, r));
                                        let slot_badge = resolved
                                            .as_ref()
                                            .map(|(_, lbl)| lbl.as_str())
                                            .unwrap_or("No Item");

                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("ITEM INSPECTOR")
                                                    .font(Self::font_mono(10.5))
                                                    .color(ACCENT_GOLD),
                                            );
                                            ui.label(
                                                RichText::new(format!("·  {slot_badge}"))
                                                    .font(Self::font_mono(10.0))
                                                    .color(TEXT_SECONDARY),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if self.char_ui.pinned_item.is_some() {
                                                        let unpin = ui.add(
                                                            egui::Button::new(
                                                                RichText::new("Pinned ×")
                                                                    .font(Self::font_mono(9.5))
                                                                    .color(ACCENT_GOLD),
                                                            )
                                                            .fill(BG_HOVER)
                                                            .stroke(Stroke::new(
                                                                1.0_f32,
                                                                ACCENT_GOLD_DIM,
                                                            ))
                                                            .corner_radius(CornerRadius::same(3))
                                                            .min_size(Vec2::new(62.0, 20.0)),
                                                        );
                                                        if unpin.clicked() {
                                                            self.char_ui.pinned_item = None;
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);

                                        let scroll_max_h = (inner_h - 28.0).max(140.0);
                                        let plate_w = (inner_w - 14.0).max(240.0);
                                        let override_off = self
                                            .scroll_feels
                                            .entry("char_item_inspector")
                                            .or_default()
                                            .begin(ui.ctx(), ui.layer_id());
                                        let mut sa = egui::ScrollArea::vertical()
                                            .id_salt("char_item_inspector_scroll")
                                            .max_height(scroll_max_h)
                                            .auto_shrink([false, false]);
                                        if let Some(off) = override_off {
                                            sa = sa.vertical_scroll_offset(off);
                                        }
                                        let out = sa.show(ui, |ui| {
                                            if let Some((item, _)) = resolved {
                                                self.render_character_item_tooltip_plate(
                                                    ui, item, plate_w,
                                                );
                                            } else {
                                                ui.add_space(24.0);
                                                ui.vertical_centered(|ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            "Hover or click any gear slot, flask, jewel, or gem to inspect its tooltip.",
                                                        )
                                                        .font(FontId::proportional(11.5))
                                                        .color(TEXT_MUTED),
                                                    );
                                                });
                                            }
                                        });
                                        self.scroll_feels
                                            .entry("char_item_inspector")
                                            .or_default()
                                            .end(ui.ctx(), &out, ui.painter());
                                    });
                            });

                            // Bottom Left Card: Socketed Gems & Links (for pinned/focused gear or all equipped gems)
                            ui.allocate_ui(Vec2::new(info_w, gems_card_h), |ui| {
                                egui::Frame::new()
                                    .fill(BG_CARD)
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .inner_margin(Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        let inner_w = (info_w - 26.0).max(260.0);
                                        let inner_h = (gems_card_h - 22.0).max(140.0);
                                        ui.set_min_size(Vec2::new(inner_w, inner_h));
                                        ui.set_max_size(Vec2::new(inner_w, inner_h));

                                        // Resolve focused parent slot if pinned/selected slot has socketed items
                                        let focused_slot_name: Option<String> =
                                            if self.char_ui.show_all_gems {
                                                None
                                            } else {
                                                match &self.char_ui.pinned_item {
                                                    Some(CharItemRef::Slot(s))
                                                    | Some(CharItemRef::Socketed {
                                                        slot: s,
                                                        ..
                                                    }) => snap
                                                        .item_in_slot(s)
                                                        .filter(|i| !i.socketed_items.is_empty())
                                                        .map(|_| s.clone()),
                                                    _ => None,
                                                }
                                            };

                                        ui.horizontal(|ui| {
                                            let heading = if let Some(ref s) = focused_slot_name {
                                                format!(
                                                    "SOCKETED IN {}",
                                                    slot_display_label(s).to_ascii_uppercase()
                                                )
                                            } else {
                                                format!(
                                                    "EQUIPPED SKILL GEMS ({})",
                                                    snap.total_socketed_gems()
                                                )
                                            };
                                            ui.label(
                                                RichText::new(heading)
                                                    .font(Self::font_mono(10.5))
                                                    .color(ACCENT_GOLD),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if self.char_ui.pinned_item.is_some() {
                                                        let lbl = if self.char_ui.show_all_gems {
                                                            "Selected Slot"
                                                        } else {
                                                            "All Gems"
                                                        };
                                                        let toggle = ui.add(
                                                            egui::Button::new(
                                                                RichText::new(lbl)
                                                                    .font(Self::font_mono(9.5))
                                                                    .color(TEXT_SECONDARY),
                                                            )
                                                            .fill(BG_CARD_ALT)
                                                            .stroke(Stroke::new(
                                                                1.0_f32,
                                                                BORDER_SUBTLE,
                                                            ))
                                                            .corner_radius(CornerRadius::same(3))
                                                            .min_size(Vec2::new(66.0, 20.0)),
                                                        );
                                                        if toggle.clicked() {
                                                            self.char_ui.show_all_gems =
                                                                !self.char_ui.show_all_gems;
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);

                                        // Build ordered list of gear pieces with socketed items
                                        let slot_order = [
                                            "BodyArmour",
                                            if self.char_ui.weapon_set_two {
                                                "Weapon2"
                                            } else {
                                                "Weapon"
                                            },
                                            if self.char_ui.weapon_set_two {
                                                "Offhand2"
                                            } else {
                                                "Offhand"
                                            },
                                            "Helm",
                                            "Gloves",
                                            "Boots",
                                            "Belt",
                                            "Amulet",
                                            "Ring",
                                            "Ring2",
                                        ];
                                        let parent_items: Vec<&CharacterItem> =
                                            if let Some(ref s) = focused_slot_name {
                                                snap.item_in_slot(s).into_iter().collect()
                                            } else {
                                                slot_order
                                                    .iter()
                                                    .filter_map(|s| snap.item_in_slot(s))
                                                    .filter(|i| !i.socketed_items.is_empty())
                                                    .collect()
                                            };

                                        let gems_scroll_h = (inner_h - 28.0).max(100.0);
                                        let row_w = (inner_w - 14.0).max(220.0);
                                        let override_off = self
                                            .scroll_feels
                                            .entry("char_gems_list")
                                            .or_default()
                                            .begin(ui.ctx(), ui.layer_id());
                                        let mut sa = egui::ScrollArea::vertical()
                                            .id_salt("char_gems_list_scroll")
                                            .max_height(gems_scroll_h)
                                            .auto_shrink([false, false]);
                                        if let Some(off) = override_off {
                                            sa = sa.vertical_scroll_offset(off);
                                        }
                                        let out = sa.show(ui, |ui| {
                                            if parent_items.is_empty() {
                                                ui.add_space(12.0);
                                                ui.label(
                                                    RichText::new(
                                                        "No socketed gems in active gear set.",
                                                    )
                                                    .font(FontId::proportional(11.5))
                                                    .color(TEXT_MUTED),
                                                );
                                                return;
                                            }

                                            for parent in parent_items {
                                                if focused_slot_name.is_none() {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(slot_display_label(
                                                                &parent.inventory_id,
                                                            ))
                                                            .font(Self::font_mono(10.0))
                                                            .color(TEXT_SECONDARY),
                                                        );
                                                        if parent.links >= 2 {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}L",
                                                                    parent.links
                                                                ))
                                                                .font(Self::font_mono(9.5))
                                                                .color(ACCENT_GOLD),
                                                            );
                                                        }
                                                    });
                                                }

                                                for (sidx, gem) in
                                                    parent.socketed_items.iter().enumerate()
                                                {
                                                    let gref = CharItemRef::Socketed {
                                                        slot: parent.inventory_id.clone(),
                                                        index: sidx,
                                                    };
                                                    let is_active =
                                                        self.char_ui.pinned_item.as_ref()
                                                            == Some(&gref);
                                                    let sock_col = gem
                                                        .socket_index
                                                        .and_then(|si| {
                                                            parent.sockets.get(si as usize)
                                                        })
                                                        .map(|s| socket_color_rgb(&s.colour))
                                                        .unwrap_or(Color32::from_rgb(36, 178, 168));

                                                    let (r, resp) = ui.allocate_exact_size(
                                                        Vec2::new(row_w, 24.0),
                                                        egui::Sense::click(),
                                                    );
                                                    let hovered = resp.hovered();
                                                    if hovered || is_active {
                                                        ui.painter().rect_filled(
                                                            r,
                                                            CornerRadius::same(3),
                                                            if is_active {
                                                                BG_HOVER
                                                            } else {
                                                                BG_CARD_ALT
                                                            },
                                                        );
                                                    }
                                                    if is_active {
                                                        ui.painter().rect_stroke(
                                                            r,
                                                            CornerRadius::same(3),
                                                            Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
                                                            egui::StrokeKind::Inside,
                                                        );
                                                    }

                                                    // Socket colour dot
                                                    let dot_c =
                                                        egui::pos2(r.left() + 10.0, r.center().y);
                                                    ui.painter().circle_filled(dot_c, 4.0, sock_col);

                                                    // Gem icon
                                                    let icon_r = egui::Rect::from_center_size(
                                                        egui::pos2(r.left() + 26.0, r.center().y),
                                                        Vec2::new(16.0, 16.0),
                                                    );
                                                    if !gem.icon.is_empty() {
                                                        self.icons.paint_icon_in_rect(
                                                            ui.painter(),
                                                            icon_r,
                                                            &gem.icon,
                                                        );
                                                    }

                                                    // Right-aligned gem level / quality / corrupted badge
                                                    let badge = if gem.is_abyss_jewel {
                                                        "Abyss".to_string()
                                                    } else {
                                                        let lv = gem.gem_level.unwrap_or(0);
                                                        let q = gem.gem_quality.unwrap_or(0);
                                                        let c_tag =
                                                            if gem.corrupted { "c" } else { "" };
                                                        if lv > 0 && q > 0 {
                                                            format!("{lv}/{q}{c_tag}")
                                                        } else if lv > 0 {
                                                            format!("Lv{lv}{c_tag}")
                                                        } else {
                                                            String::new()
                                                        }
                                                    };
                                                    let badge_w =
                                                        if badge.is_empty() { 0.0 } else { 52.0 };
                                                    if !badge.is_empty() {
                                                        ui.painter().text(
                                                            egui::pos2(
                                                                r.right() - 6.0,
                                                                r.center().y,
                                                            ),
                                                            egui::Align2::RIGHT_CENTER,
                                                            &badge,
                                                            Self::font_mono(10.0),
                                                            if gem.corrupted {
                                                                ACCENT_RED
                                                            } else {
                                                                TEXT_MUTED
                                                            },
                                                        );
                                                    }

                                                    // Gem name clipped cleanly before badge
                                                    let name_col = if gem.is_abyss_jewel {
                                                        poe_rarity_palette(
                                                            gem.effective_item_class(),
                                                        )
                                                        .0
                                                    } else if gem.is_support {
                                                        Color32::from_rgb(122, 186, 188)
                                                    } else {
                                                        Color32::from_rgb(64, 210, 198)
                                                    };
                                                    let name_clip = egui::Rect::from_min_max(
                                                        egui::pos2(r.left() + 38.0, r.top()),
                                                        egui::pos2(
                                                            (r.right() - badge_w - 8.0)
                                                                .max(r.left() + 50.0),
                                                            r.bottom(),
                                                        ),
                                                    );
                                                    ui.painter().with_clip_rect(name_clip).text(
                                                        egui::pos2(name_clip.left(), r.center().y),
                                                        egui::Align2::LEFT_CENTER,
                                                        &gem.name,
                                                        FontId::proportional(11.5),
                                                        name_col,
                                                    );

                                                    if hovered {
                                                        frame_hovered_gem = Some(gref.clone());
                                                    }
                                                    if resp.clicked() {
                                                        if is_active {
                                                            self.char_ui.pinned_item = None;
                                                        } else {
                                                            self.char_ui.pinned_item = Some(gref);
                                                        }
                                                    }
                                                }
                                                ui.add_space(4.0);
                                            }
                                        });
                                        self.scroll_feels
                                            .entry("char_gems_list")
                                            .or_default()
                                            .end(ui.ctx(), &out, ui.painter());
                                    });
                            });
                        });
                    },
                );

                // --- RIGHT PANEL: Paper-Doll Equipment Grid + Flasks + Passive Tree Jewels ---
                ui.allocate_ui_with_layout(
                    Vec2::new(doll_panel_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        egui::Frame::new()
                            .fill(BG_CARD)
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                let inner_w = (doll_panel_w - 30.0).max(420.0);
                                let inner_h = (body_h - 26.0).max(240.0);
                                ui.set_min_size(Vec2::new(inner_w, inner_h));
                                ui.set_max_size(Vec2::new(inner_w, inner_h));

                                // Compute responsive unit cell `u` so all 3 sections fit inside `inner_h` with 0 overflow
                                let g = if inner_h >= 690.0 { 10.0_f32 } else { 8.0_f32 };
                                let jewels_shelf_h = 62.0_f32;
                                let chrome_h =
                                    20.0 + 10.0 + 22.0 + 10.0 + 22.0 + jewels_shelf_h + 12.0;
                                let u_from_h =
                                    ((inner_h - chrome_h - 2.0 * g) / 7.85).clamp(38.0, 56.0);
                                let u_from_w =
                                    ((inner_w - 4.0 * g - 12.0) / 8.0).clamp(38.0, 56.0);
                                let u = u_from_h.min(u_from_w).floor();

                                // Section A Header: Equipped Gear
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("EQUIPPED GEAR")
                                            .font(Self::font_mono(10.5))
                                            .color(ACCENT_GOLD),
                                    );
                                    if let Some(ref warn) = state.character_gear_error {
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(warn)
                                                .font(FontId::proportional(10.5))
                                                .color(ACCENT_AMBER),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new("Hover to inspect · Click to pin")
                                                    .font(Self::font_mono(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(6.0);

                                // Paper-Doll Container (exact `8u + 4g` x `6u + 2g`, centered cleanly inside `inner_w`)
                                let doll_w = 8.0 * u + 4.0 * g;
                                let doll_h = 6.0 * u + 2.0 * g;
                                let (doll_area, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, doll_h),
                                    egui::Sense::hover(),
                                );
                                let doll_origin = egui::pos2(
                                    (doll_area.center().x - doll_w * 0.5).round(),
                                    doll_area.top().round(),
                                );

                                // Subtle central silhouette backing behind the paper-doll
                                let backdrop_rect = egui::Rect::from_min_size(
                                    doll_origin - Vec2::new(10.0, 6.0),
                                    Vec2::new(doll_w + 20.0, doll_h + 12.0),
                                );
                                ui.painter().rect_filled(
                                    backdrop_rect,
                                    CornerRadius::same(6),
                                    Color32::from_rgba_unmultiplied(12, 15, 20, 140),
                                );

                                let slot_rects = paper_doll_slot_rects(
                                    doll_origin,
                                    u,
                                    g,
                                    self.char_ui.weapon_set_two,
                                );
                                for (slot_id, rect) in slot_rects {
                                    let item = snap.item_in_slot(slot_id);
                                    let item_ref = CharItemRef::Slot(slot_id.to_string());
                                    let is_pinned =
                                        self.char_ui.pinned_item.as_ref() == Some(&item_ref);
                                    let (hovered, clicked) = self.paint_equipment_slot_tile(
                                        ui,
                                        rect,
                                        slot_id,
                                        slot_display_label(slot_id),
                                        item,
                                        is_pinned,
                                        true,
                                    );
                                    if hovered && item.is_some() {
                                        frame_hovered = Some(item_ref.clone());
                                    }
                                    if clicked && item.is_some() {
                                        if is_pinned {
                                            self.char_ui.pinned_item = None;
                                        } else {
                                            self.char_ui.pinned_item = Some(item_ref);
                                        }
                                    }
                                }

                                ui.add_space(10.0);

                                // Section B: Flasks Row (5 authentic vertical slots)
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("FLASKS")
                                            .font(Self::font_mono(10.5))
                                            .color(ACCENT_GOLD),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}/5 Equipped",
                                                    snap.flask_count()
                                                ))
                                                .font(Self::font_mono(10.0))
                                                .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(4.0);

                                let flask_w = (u * 1.18).round();
                                let flask_h = (u * 1.85).round();
                                let flask_gap = 10.0_f32;
                                let flasks_total_w = 5.0 * flask_w + 4.0 * flask_gap;
                                let (flasks_area, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, flask_h),
                                    egui::Sense::hover(),
                                );
                                let flask_x0 =
                                    (flasks_area.center().x - flasks_total_w * 0.5).round();
                                for idx in 0..5_u16 {
                                    let fx = flask_x0 + idx as f32 * (flask_w + flask_gap);
                                    let frect = egui::Rect::from_min_size(
                                        egui::pos2(fx, flasks_area.top()),
                                        Vec2::new(flask_w, flask_h),
                                    );
                                    let flask = snap.flask_in_slot(idx);
                                    let fref = CharItemRef::Flask(idx);
                                    let is_pinned =
                                        self.char_ui.pinned_item.as_ref() == Some(&fref);
                                    let slot_lbl = format!("{}", idx + 1);
                                    let (hovered, clicked) = self.paint_equipment_slot_tile(
                                        ui,
                                        frect,
                                        &format!("flask_{idx}"),
                                        &slot_lbl,
                                        flask,
                                        is_pinned,
                                        false,
                                    );
                                    ui.painter().text(
                                        egui::pos2(frect.left() + 5.0, frect.top() + 3.0),
                                        egui::Align2::LEFT_TOP,
                                        format!("{}", idx + 1),
                                        Self::font_mono(9.5),
                                        TEXT_MUTED,
                                    );
                                    if hovered && flask.is_some() {
                                        frame_hovered = Some(fref.clone());
                                    }
                                    if clicked && flask.is_some() {
                                        if is_pinned {
                                            self.char_ui.pinned_item = None;
                                        } else {
                                            self.char_ui.pinned_item = Some(fref);
                                        }
                                    }
                                }

                                ui.add_space(10.0);

                                // Section C: Passive Tree & Abyssal Jewels Shelf
                                let mut shelf_jewels: Vec<(
                                    CharItemRef,
                                    &CharacterItem,
                                    Option<&str>,
                                )> = snap
                                    .passive_jewels
                                    .iter()
                                    .enumerate()
                                    .map(|(idx, j)| (CharItemRef::PassiveJewel(idx), j, None))
                                    .collect();
                                for gear in &snap.equipped {
                                    for (sidx, sub) in gear.socketed_items.iter().enumerate() {
                                        if sub.is_abyss_jewel {
                                            shelf_jewels.push((
                                                CharItemRef::Socketed {
                                                    slot: gear.inventory_id.clone(),
                                                    index: sidx,
                                                },
                                                sub,
                                                Some(slot_display_label(&gear.inventory_id)),
                                            ));
                                        }
                                    }
                                }

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "PASSIVE TREE & SOCKETED JEWELS ({})",
                                            shelf_jewels.len()
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(ACCENT_GOLD),
                                    );
                                });
                                ui.add_space(4.0);

                                let jewel_box = (jewels_shelf_h - 8.0).clamp(44.0, 54.0);
                                if shelf_jewels.is_empty() {
                                    egui::Frame::new()
                                        .fill(BG_INPUT)
                                        .corner_radius(CornerRadius::same(4))
                                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                        .inner_margin(Margin::symmetric(12, 10))
                                        .show(ui, |ui| {
                                            ui.set_min_width((inner_w - 26.0).max(160.0));
                                            ui.label(
                                                RichText::new(
                                                    "No passive-tree or abyssal jewels socketed.",
                                                )
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                } else {
                                    egui::ScrollArea::horizontal()
                                        .id_salt("char_jewels_shelf")
                                        .max_width(inner_w)
                                        .max_height(jewels_shelf_h)
                                        .auto_shrink([false, true])
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                for (jidx, (jref, jewel, parent_tag)) in
                                                    shelf_jewels.iter().enumerate()
                                                {
                                                    let is_pinned =
                                                        self.char_ui.pinned_item.as_ref()
                                                            == Some(jref);
                                                    let (jrect, _) = ui.allocate_exact_size(
                                                        Vec2::new(jewel_box, jewel_box),
                                                        egui::Sense::hover(),
                                                    );
                                                    let (hovered, clicked) =
                                                        self.paint_equipment_slot_tile(
                                                            ui,
                                                            jrect,
                                                            &format!("jewel_{jidx}"),
                                                            "Jewel",
                                                            Some(jewel),
                                                            is_pinned,
                                                            false,
                                                        );
                                                    if let Some(tag) = parent_tag {
                                                        ui.painter().text(
                                                            egui::pos2(
                                                                jrect.center().x,
                                                                jrect.bottom() - 2.0,
                                                            ),
                                                            egui::Align2::CENTER_BOTTOM,
                                                            *tag,
                                                            Self::font_mono(8.0),
                                                            ACCENT_GOLD,
                                                        );
                                                    }
                                                    if hovered {
                                                        frame_hovered = Some(jref.clone());
                                                    }
                                                    if clicked {
                                                        if is_pinned {
                                                            self.char_ui.pinned_item = None;
                                                        } else {
                                                            self.char_ui.pinned_item =
                                                                Some(jref.clone());
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                }
                            });
                    },
                );
            },
        );

        // Persist hover state & trigger immediate repaint if hover transitioned
        if frame_hovered.is_some() && self.char_ui.hovered_item != frame_hovered {
            self.char_ui.hovered_item = frame_hovered;
            ui.ctx().request_repaint();
        }
        if self.char_ui.hovered_gem != frame_hovered_gem {
            self.char_ui.hovered_gem = frame_hovered_gem;
            ui.ctx().request_repaint();
        }
    }

    fn render_character_empty_card(
        &mut self,
        ui: &mut egui::Ui,
        avail_w: f32,
        body_h: f32,
        heading: &str,
        body: &str,
        show_settings_btn: bool,
    ) {
        ui.allocate_ui(Vec2::new(avail_w, body_h), |ui| {
            egui::Frame::new()
                .fill(BG_CARD)
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(28, 28))
                .show(ui, |ui| {
                    ui.set_min_size(Vec2::new(
                        (avail_w - 58.0).max(260.0),
                        (body_h - 58.0).max(160.0),
                    ));
                    ui.set_max_size(Vec2::new(
                        (avail_w - 58.0).max(260.0),
                        (body_h - 58.0).max(160.0),
                    ));
                    ui.vertical_centered(|ui| {
                        ui.add_space(((body_h - 180.0) * 0.35).max(16.0));
                        ui.label(
                            RichText::new(heading)
                                .font(Self::font_poe_bold(18.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(body)
                                    .font(FontId::proportional(12.5))
                                    .color(TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                        if show_settings_btn {
                            ui.add_space(16.0);
                            let btn = ui.add(
                                egui::Button::new(
                                    RichText::new("Open Settings")
                                        .font(FontId::proportional(12.0))
                                        .color(Color32::from_rgb(16, 18, 24)),
                                )
                                .fill(ACCENT_GOLD)
                                .corner_radius(CornerRadius::same(4))
                                .min_size(Vec2::new(124.0, 30.0)),
                            );
                            if btn.clicked() {
                                self.switch_tab(NavTab::Settings);
                            }
                        }
                    });
                });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_equipment_slot_tile(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        id_salt: &str,
        empty_label: &str,
        item: Option<&CharacterItem>,
        is_pinned: bool,
        draw_sockets: bool,
    ) -> (bool, bool) {
        let resp = ui.interact(
            rect,
            ui.id().with("char_slot").with(id_salt),
            egui::Sense::click(),
        );
        let hovered = resp.hovered();
        let clicked = resp.clicked();
        let p = ui.painter();

        if let Some(it) = item {
            let item_class = it.effective_item_class();
            let (_title_col, border_col, header_bg) = poe_rarity_palette(item_class);
            let fill = Color32::from_rgba_unmultiplied(
                header_bg.r().saturating_add(4),
                header_bg.g().saturating_add(4),
                header_bg.b().saturating_add(6),
                if hovered || is_pinned { 220 } else { 165 },
            );
            let stroke_col = if is_pinned {
                ACCENT_GOLD
            } else if hovered {
                Color32::from_rgb(
                    border_col.r().saturating_add(55),
                    border_col.g().saturating_add(55),
                    border_col.b().saturating_add(45),
                )
            } else {
                border_col
            };
            let stroke_w = if is_pinned || hovered { 1.6_f32 } else { 1.0_f32 };

            p.rect_filled(rect, CornerRadius::same(4), fill);
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(stroke_w, stroke_col),
                egui::StrokeKind::Inside,
            );

            // Subtle corrupted crimson bottom accent bar
            if it.corrupted {
                let bar = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 3.0, rect.bottom() - 3.0),
                    egui::pos2(rect.right() - 3.0, rect.bottom() - 1.5),
                );
                p.rect_filled(bar, CornerRadius::same(1), Color32::from_rgb(205, 52, 52));
            }

            // Paint item artwork cleanly inside inset padding (leaving top/bottom corner badges clear)
            let art_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 6.0, rect.top() + 13.0),
                egui::pos2(rect.right() - 6.0, rect.bottom() - 10.0),
            );
            let art_rect = if art_rect.height() < 16.0 {
                rect.shrink(4.0)
            } else {
                art_rect
            };
            if !it.icon.is_empty() {
                self.icons.paint_icon_in_rect(p, art_rect, &it.icon);
            } else {
                // Clean text fallback when icons haven't downloaded yet (or in headless tests)
                let short_name = if it.name.len() > 14 {
                    format!("{}...", &it.name[..11])
                } else {
                    it.name.clone()
                };
                p.with_clip_rect(art_rect).text(
                    art_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    short_name,
                    Self::font_poe_smallcaps(10.0),
                    poe_rarity_palette(item_class).0,
                );
            }

            // Paint authentic PoE sockets & link bars over gear slots
            if draw_sockets && !it.sockets.is_empty() {
                paint_item_sockets_overlay(p, rect.shrink(5.0), it);
            }
        } else {
            // Empty recessed slot
            let fill = if hovered { BG_CARD_ALT } else { BG_INPUT };
            p.rect_filled(rect, CornerRadius::same(4), fill);
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(42, 49, 64, 175)),
                egui::StrokeKind::Inside,
            );
            let short = match empty_label {
                "Main Hand" | "Swap Main Hand" => "Weapon",
                "Off Hand" | "Swap Off Hand" => "Offhand",
                "Body Armour" => "Body",
                "Left Ring" | "Right Ring" => "Ring",
                other => other,
            };
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                short,
                Self::font_mono(9.5),
                Color32::from_rgba_unmultiplied(96, 107, 128, 130),
            );
        }

        (hovered, clicked)
    }

    /// Renders an authentic in-game Path of Exile item tooltip plate for any equipped item,
    /// flask, passive-tree jewel, or socketed gem (zero pricing footer).
    fn render_character_item_tooltip_plate(
        &mut self,
        ui: &mut egui::Ui,
        item: &CharacterItem,
        plate_w: f32,
    ) {
        let item_class = item.effective_item_class();
        let (title_col, border_col, header_bg) = poe_rarity_palette(item_class);
        let poe_mod_blue = Color32::from_rgb(136, 136, 255);
        let poe_gem_desc_col = Color32::from_rgb(112, 198, 190);
        let poe_enchant_col = Color32::from_rgb(180, 180, 255);
        let poe_fractured_col = Color32::from_rgb(162, 145, 98);
        let poe_crafted_col = Color32::from_rgb(184, 218, 242);
        let poe_veiled_col = Color32::from_rgb(156, 196, 172);
        let poe_crucible_col = Color32::from_rgb(228, 142, 76);
        let poe_flavour_col = Color32::from_rgb(175, 96, 37);
        let poe_prop_col = Color32::from_rgb(142, 142, 150);
        let poe_corrupt_col = Color32::from_rgb(210, 48, 48);
        let poe_mirror_col = Color32::from_rgb(154, 210, 236);
        let poe_bg = Color32::from_rgb(6, 7, 10);

        let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
            ui.add_space(3.0);
            let w = ui.available_width().max(60.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 9.0), egui::Sense::hover());
            icons.paint_poe_separator(ui.painter(), r, item_class, border_col);
            ui.add_space(3.0);
        };

        egui::Frame::new()
            .fill(poe_bg)
            .corner_radius(CornerRadius::same(2))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(border_col.r(), border_col.g(), border_col.b(), 210),
            ))
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);

                // Official 3-piece GGG rarity header
                let sub_base = item.subtitle_line();
                let has_sub = !sub_base.is_empty();
                let endcap_pad = (if has_sub { 44.0_f32 } else { 30.0_f32 }).min(plate_w * 0.24);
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
                    &item.name,
                    Self::font_poe_smallcaps(15.5),
                    title_col,
                );
                let sub_g = has_sub.then(|| {
                    layout_centered(ui, sub_base, Self::font_poe_smallcaps(12.5), title_col)
                });
                let text_block_h =
                    name_g.size().y + sub_g.as_ref().map(|g| 2.0 + g.size().y).unwrap_or(0.0);
                let header_h = (text_block_h + 14.0).max(if has_sub { 50.0 } else { 34.0 });

                let (header_rect, _) =
                    ui.allocate_exact_size(Vec2::new(plate_w, header_h), egui::Sense::hover());
                self.icons.paint_poe_header(
                    ui.painter(),
                    header_rect,
                    item_class,
                    header_bg,
                    border_col,
                );
                let mut cur_y = header_rect.center().y - text_block_h * 0.5;
                let hp = ui.painter_at(header_rect);
                hp.galley(
                    egui::pos2(header_rect.center().x, cur_y),
                    name_g.clone(),
                    title_col,
                );
                cur_y += name_g.size().y + 2.0;
                if let Some(sg) = sub_g {
                    hp.galley(egui::pos2(header_rect.center().x, cur_y), sg, title_col);
                }

                // Tooltip Body
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 24.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.5;

                            if !item.icon.is_empty() {
                                let icon_h = if item.h >= 3 { 52.0 } else { 38.0 };
                                let (art_r, _) = ui.allocate_exact_size(
                                    Vec2::new(64.0, icon_h),
                                    egui::Sense::hover(),
                                );
                                self.icons
                                    .paint_icon_in_rect(ui.painter(), art_r, &item.icon);
                                ui.add_space(3.0);
                            }

                            let mut has_section = false;
                            let tt = &item.tooltip;

                            // Properties & Requirements
                            let mut props = tt.properties.clone();
                            if props.is_empty() && item.ilvl > 0 && item_class != 4 {
                                props.push(format!("Item Level: {}", item.ilvl));
                            }
                            if !props.is_empty() || !tt.requirements.is_empty() {
                                for prop in &props {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(prop)
                                                .font(Self::font_poe_smallcaps(12.0))
                                                .color(poe_prop_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for req in &tt.requirements {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(req)
                                                .font(Self::font_poe_smallcaps(12.0))
                                                .color(poe_prop_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Skill Gem secondary description
                            if !tt.sec_descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&tt.sec_descr_text)
                                            .font(Self::font_poe_smallcaps(12.0))
                                            .color(poe_gem_desc_col),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            // Enchants
                            if !tt.enchant_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &tt.enchant_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_enchant_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Implicits (incl. Flask utility mods & Eldritch implicits)
                            if !tt.implicit_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &tt.implicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Fractured, Explicit, Crafted, Veiled & Crucible Mods
                            if !tt.fractured_mods.is_empty()
                                || !tt.explicit_mods.is_empty()
                                || !tt.crafted_mods.is_empty()
                                || !tt.veiled_mods.is_empty()
                                || !tt.crucible_mods.is_empty()
                            {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &tt.fractured_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_fractured_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.explicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.crafted_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_crafted_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.veiled_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_veiled_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.crucible_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_crucible_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Vaal / Hybrid Skill Gem secondary skill block
                            if !tt.hybrid_title.is_empty()
                                && (!tt.hybrid_properties.is_empty()
                                    || !tt.hybrid_sec_descr.is_empty()
                                    || !tt.hybrid_explicit_mods.is_empty())
                            {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(&tt.hybrid_title)
                                        .font(Self::font_poe_smallcaps(13.5))
                                        .color(title_col),
                                );
                                for hp in &tt.hybrid_properties {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(hp)
                                                .font(Self::font_poe_smallcaps(11.5))
                                                .color(poe_prop_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                if !tt.hybrid_sec_descr.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&tt.hybrid_sec_descr)
                                                .font(Self::font_poe_smallcaps(11.5))
                                                .color(poe_gem_desc_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for hm in &tt.hybrid_explicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(hm)
                                                .font(Self::font_poe_smallcaps(12.0))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Status & Influence flags (Corrupted, Mirrored, Split, Synthesised, Eldritch, Conquerors)
                            let mut flag_lines: Vec<(String, Color32)> = Vec::new();
                            if !item.identified {
                                flag_lines.push(("Unidentified".to_string(), poe_corrupt_col));
                            }
                            if item.corrupted {
                                flag_lines.push(("Corrupted".to_string(), poe_corrupt_col));
                            }
                            if item.mirrored {
                                flag_lines.push(("Mirrored".to_string(), poe_mirror_col));
                            }
                            if item.split {
                                flag_lines.push(("Split".to_string(), poe_mirror_col));
                            }
                            if item.synthesised {
                                flag_lines.push(("Synthesised Item".to_string(), poe_crafted_col));
                            }
                            if item.searing || item.tangled {
                                let mut eld = Vec::new();
                                if item.searing {
                                    eld.push("Searing Exarch");
                                }
                                if item.tangled {
                                    eld.push("Eater of Worlds");
                                }
                                flag_lines.push((
                                    format!("{} Item", eld.join(" · ")),
                                    ACCENT_GOLD,
                                ));
                            }
                            if !item.influences.is_empty() {
                                let names: Vec<&str> = item
                                    .influences
                                    .iter()
                                    .map(|i| influence_display_name(i))
                                    .collect();
                                flag_lines.push((
                                    format!("{} Item", names.join(" · ")),
                                    ACCENT_GOLD,
                                ));
                            }
                            if !flag_lines.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for (txt, col) in flag_lines {
                                    ui.label(
                                        RichText::new(txt)
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(col),
                                    );
                                }
                                has_section = true;
                            }

                            // Flavour text
                            if !tt.flavour_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for fl in &tt.flavour_text {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(fl)
                                                .font(Self::font_poe_italic(12.0))
                                                .color(poe_flavour_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Usage description text
                            if !tt.descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&tt.descr_text)
                                            .font(Self::font_poe_italic(11.5))
                                            .color(Color32::from_rgb(154, 154, 162)),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            // Sockets summary line (pure structural info — zero pricing!)
                            let sock_summary = format_socket_summary(&item.sockets, item.links);
                            if !sock_summary.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(sock_summary)
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_SECONDARY),
                                );
                            }
                        });
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_doll_slot_rects_never_overlap_and_fit_exact_bounding_box() {
        for set_two in [false, true] {
            for (u, g) in [(38.0_f32, 8.0_f32), (46.0, 8.0), (54.0, 10.0)] {
                let origin = egui::pos2(100.0, 80.0);
                let bounds = egui::Rect::from_min_size(
                    origin,
                    Vec2::new(8.0 * u + 4.0 * g, 6.0 * u + 2.0 * g),
                );
                let rects = paper_doll_slot_rects(origin, u, g, set_two);
                assert_eq!(rects.len(), 11);
                for (name, r) in &rects {
                    assert!(
                        r.left() >= bounds.left() - 0.01
                            && r.top() >= bounds.top() - 0.01
                            && r.right() <= bounds.right() + 0.01
                            && r.bottom() <= bounds.bottom() + 0.01,
                        "Slot {name} spilled outside paper-doll bounds: {r:?} vs {bounds:?}"
                    );
                }
                for i in 0..rects.len() {
                    for j in (i + 1)..rects.len() {
                        let inter = rects[i].1.intersect(rects[j].1);
                        assert!(
                            inter.width() <= 0.01 || inter.height() <= 0.01,
                            "Slots {} and {} overlapped: {:?} vs {:?}",
                            rects[i].0,
                            rects[j].0,
                            rects[i].1,
                            rects[j].1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn character_tab_populated_renders_paper_doll_tooltips_and_gems_with_zero_overflow() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = crate::ui::tests::make_test_app();
        app.active_tab = NavTab::Character;
        {
            let mut g = app.handle.state.lock();
            g.poesessid_configured = true;
            g.config.account_name = "Exile#1234".to_string();
            g.config.character_name = "StormBrandExile".to_string();
        }
        let state = app.handle.state.lock().clone();

        for size in [
            Vec2::new(
                crate::config::MIN_WINDOW_WIDTH,
                crate::config::MIN_WINDOW_HEIGHT,
            ),
            Vec2::new(
                crate::config::DEFAULT_WINDOW_WIDTH,
                crate::config::DEFAULT_WINDOW_HEIGHT,
            ),
            Vec2::new(2560.0, 1440.0),
        ] {
            let mut central_used = egui::Rect::NOTHING;
            let mut central_max = egui::Rect::NOTHING;
            let mut last_shapes = Vec::new();

            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(BG_CANVAS)
                                .inner_margin(Margin::symmetric(20, 16)),
                        )
                        .show(ctx, |ui| {
                            central_max = ui.max_rect();
                            app.render_character(ui, &state);
                            central_used = ui.min_rect();
                        });
                });
                last_shapes = out.shapes;
            }

            assert!(
                central_used.max.x <= central_max.max.x + 2.0,
                "Character tab overflowed horizontally at {size:?}: {} > {}",
                central_used.max.x,
                central_max.max.x
            );
            assert!(
                central_used.max.y <= central_max.max.y + 2.0,
                "Character tab overflowed vertically at {size:?}: {} > {}",
                central_used.max.y,
                central_max.max.y
            );

            // Collect visible text labels and verify zero overlap + authentic tooltip content
            let mut texts: Vec<(String, egui::Rect)> = Vec::new();
            for cs in &last_shapes {
                if let egui::Shape::Text(t) = &cs.shape {
                    let txt = t.galley.text().trim();
                    if txt.is_empty() {
                        continue;
                    }
                    let vis = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                    if vis.width() > 1.0 && vis.height() > 1.0 {
                        texts.push((txt.to_string(), vis));
                    }
                }
            }
            for i in 0..texts.len() {
                for j in (i + 1)..texts.len() {
                    let inter = texts[i].1.intersect(texts[j].1);
                    assert!(
                        inter.width() <= 2.0 || inter.height() <= 2.0,
                        "Overlapping text in Character tab at {size:?}: {:?} ({:?}) vs {:?} ({:?})",
                        texts[i].0,
                        texts[i].1,
                        texts[j].0,
                        texts[j].1
                    );
                }
            }

            let joined: String = texts.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join("\n");
            assert!(joined.contains("StormBrandExile"), "Missing character header");
            assert!(joined.contains("Bramble Shroud"), "Default BodyArmour tooltip not rendered");
            assert!(joined.contains("Penance Brand of Dissipation"), "Socketed gems list missing");
            assert!(joined.contains("Sockets: 6 (6-Link)"), "Sockets summary missing in tooltip");
            assert!(
                !joined.contains("Unit ") && !joined.contains("Total ("),
                "Bare-bones Character tab must not render pricing footers"
            );
        }

        // Verify pinning Passive Jewel renders Watcher's Eye tooltip & weapon swap selects Weapon2
        app.char_ui.pinned_item = Some(CharItemRef::PassiveJewel(0));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1480.0, 940.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_character(ui, &state);
                });
            },
        );
        let mut jewel_txt = String::new();
        for cs in &out.shapes {
            if let egui::Shape::Text(t) = &cs.shape {
                jewel_txt.push_str(t.galley.text());
                jewel_txt.push('\n');
            }
        }
        assert!(jewel_txt.contains("Watcher's Eye"), "Pinned passive jewel tooltip missing");
        assert!(
            jewel_txt.contains("Clarity"),
            "Watcher's Eye explicit mod missing from tooltip"
        );
    }
}
