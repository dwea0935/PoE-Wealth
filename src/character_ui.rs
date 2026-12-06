use super::*;
use crate::poe_api::{CharacterGearSnapshot, CharacterItem, ItemSocket};

/// Stable identifier for any hoverable/inspectable item on the Character Inventory card
/// (equipped slot, flask, passive-tree jewel, or individual socketed gem / Abyssal Jewel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CharItemRef {
    Slot(String),
    Flask(u16),
    PassiveJewel(usize),
    Socketed { slot: String, index: usize },
}

/// Maximum number of passive-tree jewel slots placed on a single centered row
/// beneath the 5-Flask tray (`10 * 0.86u + 9 * 0.09u = 9.41u <= 9.52u` inventory width).
pub(super) const JEWELS_PER_ROW: usize = 10;

/// Partitions `total` passive-tree jewels into harmonious, balanced rows (max `max_per_row`
/// per row) so a new row is NEVER left orphaned with only 1-2 jewels:
/// - `0` -> `[0]` (single centered empty placeholder slot)
/// - `1..=10` -> `[total]` (single centered row)
/// - `11..=20` -> 2 balanced top-heavy rows (e.g. `11 -> [6, 5]`, `12 -> [6, 6]`, `13 -> [7, 6]`, `19 -> [10, 9]`)
/// - `21..=30` -> 3 balanced top-heavy rows (e.g. `21 -> [7, 7, 7]`, `22 -> [8, 7, 7]`)
pub(super) fn partition_jewel_rows(total: usize, max_per_row: usize) -> Vec<usize> {
    if total == 0 {
        return vec![0];
    }
    let cap = max_per_row.max(1);
    let rows = total.div_ceil(cap).max(1);
    let base = total / rows;
    let rem = total % rows;
    (0..rows).map(|r| base + usize::from(r < rem)).collect()
}

#[derive(Debug, Clone, Default)]
pub(super) struct CharacterTabUiState {
    pub weapon_set_two: bool,
    /// Tracks which character name we already auto-requested once so failed syncs don't loop.
    pub auto_requested_char: Option<String>,
    /// Tracks which hovered item `hover_tooltip_size` was measured for so switching between
    /// short and tall items never uses a stale height estimate.
    pub hover_tooltip_key: Option<CharItemRef>,
    /// Last measured floating tooltip size for vertical confinement without flicker.
    pub hover_tooltip_size: Vec2,
    /// Optional forced preview item used by headless UI tests.
    #[cfg(test)]
    pub test_hover_override: Option<(CharItemRef, egui::Rect)>,
}

fn clean_tooltip_line(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.contains('[') || raw.contains('<') || raw.contains('{') {
        std::borrow::Cow::Owned(crate::poe_api::strip_poe_markup(raw))
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Fast pre-layout height estimate used on the first frame of hovering a new item so
/// tooltips never jump vertically on frame 2.
fn estimate_tooltip_height(
    item: &CharacterItem,
    gem_bonuses: Option<&crate::poe_api::GemBonusBreakdown>,
    scale: f32,
) -> f32 {
    let tt = &item.tooltip;
    let has_sub = tt.display_title_override.is_empty() && !item.subtitle_line().is_empty();
    let header_h = if has_sub { 60.0 } else { 42.0 };
    let bonus_lines = gem_bonuses
        .map(|b| {
            let lv_extra = if b.total_level_bonus() != 0 {
                1 + usize::from(b.item_levels != 0)
                    + usize::from(b.support_levels != 0)
                    + usize::from(b.global_levels != 0)
            } else {
                0
            };
            let q_extra = usize::from(b.item_quality != 0)
                + usize::from(b.support_quality != 0)
                + usize::from(b.global_quality != 0)
                + usize::from(b.socket_colour_quality != 0);
            lv_extra + q_extra
        })
        .unwrap_or(0);
    let prop_len = tt.styled_properties.len().max(tt.properties.len());
    let req_len = tt.styled_requirements.len().max(tt.requirements.len())
        + usize::from(item.ilvl > 0 && !matches!(item.effective_item_class(), 4..=6));
    let line_count = prop_len
        + bonus_lines
        + req_len
        + usize::from(!tt.sec_descr_text.is_empty()) * 2
        + tt.enchant_mods.len()
        + tt.implicit_mods.len()
        + tt.fractured_mods.len()
        + tt.explicit_mods.len()
        + tt.crafted_mods.len()
        + tt.veiled_mods.len()
        + tt.crucible_mods.len()
        + usize::from(!tt.hybrid_title.is_empty()) * 3
        + tt.styled_hybrid_properties.len().max(tt.hybrid_properties.len())
        + usize::from(!tt.hybrid_sec_descr.is_empty()) * 2
        + tt.hybrid_explicit_mods.len()
        + tt.flavour_text.len()
        + usize::from(!tt.descr_text.is_empty()) * 2
        + usize::from(!item.sockets.is_empty())
        + 4; // section separators & flags
    (header_h + 26.0 + line_count as f32 * 21.5) * scale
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
        "Flask" => "Flask",
        _ => "Gear",
    }
}

fn resolve_gem_sprite_colour<'a>(gem: &'a CharacterItem, fallback_socket_colour: &'a str) -> &'a str {
    let raw = gem.gem_colour.trim();
    if !raw.is_empty() {
        return raw;
    }
    let req_str = gem.tooltip.requirements.join(" ");
    let parse_attr = |tag: &str| -> u32 {
        req_str
            .split(|c: char| !c.is_ascii_alphanumeric())
            .collect::<Vec<_>>()
            .windows(2)
            .find_map(|w| {
                if w[1].eq_ignore_ascii_case(tag) {
                    w[0].parse::<u32>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0)
    };
    let s = parse_attr("Str");
    let d = parse_attr("Dex");
    let i = parse_attr("Int");
    if s > 0 || d > 0 || i > 0 {
        if s >= d && s >= i {
            return "S";
        } else if d >= s && d >= i {
            return "D";
        } else {
            return "I";
        }
    }
    fallback_socket_colour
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

fn is_two_handed_weapon(item: &CharacterItem) -> bool {
    let check = |s: &str| {
        let l = s.to_ascii_lowercase();
        l.contains("two handed")
            || l.contains("two hand")
            || l.contains("staff")
            || l.contains("warstaff")
            || l.contains("bow")
    };
    item.tooltip.properties.iter().any(|p| check(p))
        || check(&item.base_type)
        || check(&item.type_line)
}

/// Complete geometric layout of the authentic in-game Path of Exile Inventory card
/// including dynamically sized, center-aligned Passive Tree Jewel rows beneath the 5-Flask tray.
pub(super) struct PoeInventoryLayout {
    pub slots: [(&'static str, egui::Rect); 10],
    pub weapon_swap_tabs: (egui::Rect, egui::Rect),
    pub offhand_swap_tabs: (egui::Rect, egui::Rect),
    pub flask_tray_rect: egui::Rect,
    pub flask_rects: [egui::Rect; 5],
    /// Centered `1u x 1u` passive-tree jewel slot rects growing symmetrically outward from `cx`
    /// (1 row for `0..=8` jewels, 2 rows for `9..=16`, 3+ rows when more are equipped).
    pub jewel_rects: Vec<egui::Rect>,
    #[cfg(test)]
    pub jewel_row_count: usize,
    pub jewel_divider_y: f32,
    pub total_bounds: egui::Rect,
}

/// Computes pixel-accurate rectangles matching the authentic Path of Exile Inventory screen:
/// - Center column (`2u` wide): `Helm (2x2)` -> `BodyArmour (2x3)` -> `Belt (2x1)`
/// - Inner-left / Inner-right (`1u` wide): `Amulet` beside top of Body, `Ring` & `Ring2` mirrored below
/// - `Gloves (2x2)` right-aligned under `Ring`, bottom flush with `Belt`; `Boots (2x2)` left-aligned under `Ring2`, bottom flush with `Belt`
/// - `Weapon (2x4)` & `Offhand (2x4)` on the outer flanks with `I | II` swap tabs mounted flush above each
/// - Unified 5-Flask tray spanning cleanly from `Ring.left` to `Ring2.right` directly below `Belt`
/// - Dynamic centered Passive Tree Jewel rows directly beneath the 5-Flask tray (1 row default, adding 2nd/3rd rows as needed)
pub(super) fn compute_poe_inventory_layout(
    origin: egui::Pos2,
    u: f32,
    weapon_set_two: bool,
    jewel_count: usize,
) -> PoeInventoryLayout {
    let g = (u * 0.17).round().max(6.0); // standard vertical gap between Helm/Body/Belt & Ring/Gloves
    let g_side = (u * 0.36).round().max(12.0); // horizontal gap between Center column and Rings/Gloves/Boots
    let g_weap = (u * 0.40).round().max(14.0); // horizontal gap between Weapon/Offhand and Rings

    let total_w = 8.0 * u + 2.0 * g_side + 2.0 * g_weap;
    let cx = origin.x + total_w * 0.5;
    let y0 = origin.y;

    // Center column (`2u` wide): Helm -> BodyArmour -> Belt
    let center_x = (cx - u).round();
    let helm_rect = egui::Rect::from_min_size(egui::pos2(center_x, y0), Vec2::new(2.0 * u, 2.0 * u));
    let body_rect = egui::Rect::from_min_size(
        egui::pos2(center_x, helm_rect.bottom() + g),
        Vec2::new(2.0 * u, 3.0 * u),
    );
    let belt_rect = egui::Rect::from_min_size(
        egui::pos2(center_x, body_rect.bottom() + g),
        Vec2::new(2.0 * u, u),
    );
    let gear_bottom = belt_rect.bottom();

    // Gloves (left, bottom flush with Belt, right edge = center_x - g_side)
    let gloves_right = center_x - g_side;
    let gloves_rect = egui::Rect::from_min_size(
        egui::pos2(gloves_right - 2.0 * u, gear_bottom - 2.0 * u),
        Vec2::new(2.0 * u, 2.0 * u),
    );

    // Boots (right, exact mirror of Gloves: left edge = center_x + 2u + g_side)
    let boots_left = center_x + 2.0 * u + g_side;
    let boots_rect = egui::Rect::from_min_size(
        egui::pos2(boots_left, gear_bottom - 2.0 * u),
        Vec2::new(2.0 * u, 2.0 * u),
    );

    // Left Ring (directly above right half of Gloves) & Right Ring (directly above left half of Boots)
    let ring_bottom = gloves_rect.top() - g;
    let ring_l_rect = egui::Rect::from_min_size(
        egui::pos2(gloves_right - u, ring_bottom - u),
        Vec2::new(u, u),
    );
    let ring_r_rect = egui::Rect::from_min_size(
        egui::pos2(boots_left, ring_bottom - u),
        Vec2::new(u, u),
    );

    // Amulet (directly above Right Ring, aligned beside top of Body Armour)
    let amulet_rect = egui::Rect::from_min_size(
        egui::pos2(boots_left, ring_r_rect.top() - g - u),
        Vec2::new(u, u),
    );

    // Weapon (far left, 2u x 4u, bottom strictly `g` above Gloves top; `I | II` tabs mounted flush on top!)
    let weapon_right = ring_l_rect.left() - g_weap;
    let weapon_x = weapon_right - 2.0 * u;
    let tab_h = (u * 0.34).round().clamp(18.0, 24.0);
    let weapon_y = gloves_rect.top() - g - 4.0 * u;
    let weapon_rect =
        egui::Rect::from_min_size(egui::pos2(weapon_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));

    // Offhand (far right, exact mirror of Weapon)
    let offhand_x = ring_r_rect.right() + g_weap;
    let offhand_rect =
        egui::Rect::from_min_size(egui::pos2(offhand_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));

    // `I | II` swap tab pairs mounted flush on top of Weapon and Offhand slots
    let pair_tab_w = (u * 0.44).round().clamp(22.0, 32.0);
    let make_swap_pair = |slot_r: egui::Rect| {
        let pair_x = (slot_r.center().x - pair_tab_w).round();
        let pair_y = slot_r.top() - tab_h;
        let t1 = egui::Rect::from_min_size(egui::pos2(pair_x, pair_y), Vec2::new(pair_tab_w, tab_h));
        let t2 = egui::Rect::from_min_size(
            egui::pos2(pair_x + pair_tab_w, pair_y),
            Vec2::new(pair_tab_w, tab_h),
        );
        (t1, t2)
    };
    let weapon_swap_tabs = make_swap_pair(weapon_rect);
    let offhand_swap_tabs = make_swap_pair(offhand_rect);

    // Unified 5-Flask Tray directly beneath Belt, spanning cleanly from Left Ring left -> Right Ring right
    let tray_top = gear_bottom + (g * 1.25).round();
    let tray_pad = 4.0_f32;
    let tray_x = ring_l_rect.left();
    let tray_w = ring_r_rect.right() - ring_l_rect.left();
    let flask_h = (u * 1.78).round();
    let tray_h = flask_h + tray_pad * 2.0;
    let flask_tray_rect =
        egui::Rect::from_min_size(egui::pos2(tray_x, tray_top), Vec2::new(tray_w, tray_h));

    let inner_tray_w = tray_w - tray_pad * 2.0;
    let cell_w = inner_tray_w / 5.0;
    let flask_rects = std::array::from_fn(|i| {
        let fx = tray_x + tray_pad + i as f32 * cell_w;
        egui::Rect::from_min_size(
            egui::pos2(fx, tray_top + tray_pad),
            Vec2::new(cell_w, flask_h),
        )
    });

    // Dynamic centered Passive Tree Jewel rows beneath the 5-Flask tray:
    // - Sized to `0.86u` so jewel icons visually match Ring & Amulet artwork proportions and
    //   up to 10 jewels fit cleanly on ONE centered row within `Weapon.left .. Offhand.right`.
    // - Uses `partition_jewel_rows` so wrapping never orphans 1-2 jewels onto a new row!
    let row_counts = partition_jewel_rows(jewel_count, JEWELS_PER_ROW);
    #[cfg(test)]
    let jewel_row_count = row_counts.len();
    let j_sz = (u * 0.86).round();
    let j_gap = (u * 0.09).round().max(3.0);
    let j_section_gap = (u * 0.32).round().max(12.0);
    let jewel_divider_y = (flask_tray_rect.bottom() + j_section_gap * 0.5).round();
    let j_top = flask_tray_rect.bottom() + j_section_gap;

    let mut jewel_rects = Vec::with_capacity(jewel_count.max(1));
    if jewel_count == 0 {
        // Reserve a single centered empty jewel slot so 1 row is always cleanly visible
        let jx = (cx - j_sz * 0.5).round();
        jewel_rects.push(egui::Rect::from_min_size(
            egui::pos2(jx, j_top),
            Vec2::new(j_sz, j_sz),
        ));
    } else {
        for (row, &count_in_row) in row_counts.iter().enumerate() {
            let row_w =
                count_in_row as f32 * j_sz + (count_in_row.saturating_sub(1) as f32) * j_gap;
            let row_x0 = (cx - row_w * 0.5).round();
            let row_y = j_top + row as f32 * (j_sz + j_gap);
            for col in 0..count_in_row {
                let jx = row_x0 + col as f32 * (j_sz + j_gap);
                jewel_rects.push(egui::Rect::from_min_size(
                    egui::pos2(jx, row_y),
                    Vec2::new(j_sz, j_sz),
                ));
            }
        }
    }
    let jewel_bottom = jewel_rects
        .last()
        .map(|r| r.bottom())
        .unwrap_or(j_top + j_sz);

    let weapon_id = if weapon_set_two { "Weapon2" } else { "Weapon" };
    let offhand_id = if weapon_set_two { "Offhand2" } else { "Offhand" };

    let total_bounds = egui::Rect::from_min_max(
        egui::pos2(weapon_rect.left(), y0.min(weapon_swap_tabs.0.top())),
        egui::pos2(offhand_rect.right(), jewel_bottom),
    );

    PoeInventoryLayout {
        slots: [
            (weapon_id, weapon_rect),
            ("Helm", helm_rect),
            ("BodyArmour", body_rect),
            ("Amulet", amulet_rect),
            ("Ring", ring_l_rect),
            ("Ring2", ring_r_rect),
            ("Gloves", gloves_rect),
            ("Belt", belt_rect),
            ("Boots", boots_rect),
            (offhand_id, offhand_rect),
        ],
        weapon_swap_tabs,
        offhand_swap_tabs,
        flask_tray_rect,
        flask_rects,
        jewel_rects,
        #[cfg(test)]
        jewel_row_count,
        jewel_divider_y,
        total_bounds,
    }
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
            .map(|i| (i, format!("Passive Jewel {}", idx + 1))),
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

/// Computes authentic Path of Exile socket centers and exact GGG sprite dimensions (`35 / 47.4645`
/// cell ratio from GGG's official `socket.png` layout CSS) in serpentine 2-column order
/// (`0->1, 1v2, 2<-3, 3v4, 4->5`) or vertical single-column order for 1-wide items.
fn compute_socket_centers(rect: egui::Rect, item: &CharacterItem, u: f32) -> (Vec<egui::Pos2>, f32) {
    let n = item.sockets.len().min(6);
    if n == 0 {
        return (Vec::new(), 0.0);
    }
    let single_col = item.w <= 1 || rect.width() < u * 1.45 || n == 1;
    let cols = if single_col { 1 } else { 2 };
    let rows = n.div_ceil(cols);

    // Match GGG's exact official website/in-game proportions:
    // cell step = `47.4645px`, socket tile = `35px` (`35 / 47.4645 = 0.7374 * cell_step`).
    let max_step_w = (rect.width() - 4.0) / cols as f32;
    let max_step_h = (rect.height() - 4.0) / rows as f32;
    let cell_step = (u * 0.96).min(max_step_w).min(max_step_h).max(20.0);
    let socket_size = (cell_step * (35.0 / 47.4645)).clamp(15.0, 52.0);

    let step_x = if cols == 2 { cell_step } else { 0.0 };
    let step_y = if rows > 1 { cell_step } else { 0.0 };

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
            (start_x + col as f32 * step_x).round(),
            (start_y + row as f32 * step_y).round(),
        ));
    }

    (centers, socket_size)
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
        let tab_bounds = ui.max_rect();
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
            self.handle.send(TrackerCommand::FetchCharacterGear);
        }

        if state.character_gear_loading {
            ui.ctx().request_repaint();
        }

        // Full CentralPanel height (no redundant character header card — character name,
        // level, ascendancy, and Sync Char live cleanly in the unified top command bar!)
        let body_h = (ui.max_rect().bottom() - ui.cursor().top() - 2.0).max(260.0);

        // Unbound / loading / unloaded states
        if !state.is_account_bound() || state.config.character_name.trim().is_empty() {
            self.render_character_empty_card(
                ui,
                avail_w,
                body_h,
                "Sign In & Select a Character",
                "Connect your Path of Exile account and pick an active character in Settings to view your character equipment.",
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
                        "Fetching equipped gear, flasks, and passive jewels for {} from pathofexile.com.",
                        state.config.character_name
                    ),
                    false,
                );
            } else {
                let err_msg = state
                    .character_gear_error
                    .as_deref()
                    .unwrap_or("Click Sync Char in the top bar to load equipped gear, flasks, and jewels.");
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

        // Pre-warm / verify official GGG `socket.png` sprite atlas (cached permanently on disk)
        let sockets_ready = self.icons.ensure_poe_socket_sheet();

        // Main 2-Column Split (authentic Path of Exile orientation):
        //   Left  = clean empty space (reserved for future character stats / valuation; tooltips open here!)
        //   Right = Authentic Path of Exile Inventory card, dynamically sized to hold 1..3 centered jewel rows
        let jewel_count = snap.passive_jewels.len();
        let jewel_rows = jewel_count.div_ceil(JEWELS_PER_ROW).max(1);

        let col_gap = 16.0_f32;
        let max_inv_card_w = (avail_w * 0.58).clamp(580.0, 760.0).min(avail_w);
        let title_h = 26.0_f32;
        let frame_pad_w = 34.0_f32;
        let frame_pad_h = 26.0_f32;
        let max_canvas_w = (max_inv_card_w - frame_pad_w).max(460.0);
        let max_canvas_h = (body_h - frame_pad_h - title_h - 8.0).max(220.0);

        // Width units: `8u + 2*(0.36u) + 2*(0.40u) = 9.52u`
        // Height units: top swap tabs + 6u gear + 3.25g + 1.78u flasks + 0.32u jewel gap + jewel_rows * 0.95u
        let h_units = 8.65 + 0.32 + jewel_rows as f32 * 0.95;
        let u_w = (max_canvas_w - 16.0) / 9.56;
        let u_h = (max_canvas_h - 18.0) / h_units;
        let u = u_w.min(u_h).clamp(36.0, 70.0).floor();

        let probe = compute_poe_inventory_layout(
            egui::Pos2::ZERO,
            u,
            self.char_ui.weapon_set_two,
            jewel_count,
        );

        // Resize the Inventory frame snugly around the live gear + flasks + dynamic 1/2/3 jewel rows
        let inner_w = (probe.total_bounds.width() + 26.0)
            .clamp(480.0, max_canvas_w)
            .round();
        let canvas_h = (probe.total_bounds.height() + 20.0)
            .min(max_canvas_h)
            .round();
        let inner_h = (title_h + 6.0 + canvas_h).round();
        let inv_card_w = (inner_w + frame_pad_w).min(avail_w).round();
        let inv_card_h = (inner_h + frame_pad_h).min(body_h).round();
        let left_space_w = (avail_w - inv_card_w - col_gap).max(0.0);
        let top_offset = ((body_h - inv_card_h) * 0.25).clamp(0.0, 28.0).round();

        let mut hovered_tooltip: Option<(CharItemRef, egui::Rect)> = None;

        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, body_h),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = col_gap;

                // --- LEFT SIDE: Clean empty reserved space (future character stats / valuation) ---
                if left_space_w > 1.0 {
                    ui.allocate_exact_size(Vec2::new(left_space_w, body_h), egui::Sense::hover());
                }

                // --- RIGHT SIDE: Authentic Path of Exile Inventory Card (auto-resizes for 1/2/3 jewel rows) ---
                ui.allocate_ui_with_layout(
                    Vec2::new(inv_card_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        if top_offset > 0.5 {
                            ui.add_space(top_offset);
                        }
                        egui::Frame::new()
                            .fill(Color32::from_rgb(15, 18, 23))
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(inner_w, inner_h));
                                ui.set_max_size(Vec2::new(inner_w, inner_h));

                                // Subtle centered ornate title bar matching PoE's INVENTORY header
                                let (title_r, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, title_h),
                                    egui::Sense::hover(),
                                );
                                let tp = ui.painter();
                                let plaque_w = 188.0_f32.min(inner_w * 0.5);
                                let plaque = egui::Rect::from_center_size(
                                    title_r.center(),
                                    Vec2::new(plaque_w, 24.0),
                                );
                                tp.line_segment(
                                    [
                                        egui::pos2(title_r.left() + 8.0, title_r.center().y),
                                        egui::pos2(plaque.left() - 10.0, title_r.center().y),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(128, 104, 62, 130),
                                    ),
                                );
                                tp.line_segment(
                                    [
                                        egui::pos2(plaque.right() + 10.0, title_r.center().y),
                                        egui::pos2(title_r.right() - 8.0, title_r.center().y),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(128, 104, 62, 130),
                                    ),
                                );
                                tp.rect_filled(
                                    plaque,
                                    CornerRadius::same(3),
                                    Color32::from_rgb(24, 21, 16),
                                );
                                tp.rect_stroke(
                                    plaque,
                                    CornerRadius::same(3),
                                    Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
                                    egui::StrokeKind::Inside,
                                );
                                tp.text(
                                    plaque.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "INVENTORY",
                                    Self::font_poe_smallcaps(14.0),
                                    ACCENT_GOLD,
                                );

                                ui.add_space(6.0);

                                let (canvas_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, canvas_h),
                                    egui::Sense::hover(),
                                );

                                let origin = egui::pos2(
                                    (canvas_rect.center().x - probe.total_bounds.center().x)
                                        .round(),
                                    (canvas_rect.center().y - probe.total_bounds.center().y)
                                        .round(),
                                );
                                let layout = compute_poe_inventory_layout(
                                    origin,
                                    u,
                                    self.char_ui.weapon_set_two,
                                    jewel_count,
                                );

                                // Subtle dark recessed stone-slate atmosphere behind the paper-doll & jewels
                                let well_rect = layout.total_bounds.expand2(Vec2::new(12.0, 8.0));
                                ui.painter().rect_filled(
                                    well_rect.intersect(canvas_rect),
                                    CornerRadius::same(6),
                                    Color32::from_rgba_unmultiplied(10, 12, 16, 155),
                                );

                                // Paint `I | II` weapon-swap tabs mounted flush above BOTH Weapon & Offhand slots
                                let has_swap = snap.has_weapon_swap();
                                for (pair_idx, (t1, t2)) in
                                    [layout.weapon_swap_tabs, layout.offhand_swap_tabs]
                                        .into_iter()
                                        .enumerate()
                                {
                                    for (is_two, trect, label) in
                                        [(false, t1, "I"), (true, t2, "II")]
                                    {
                                        let active = self.char_ui.weapon_set_two == is_two;
                                        let resp = ui.interact(
                                            trect,
                                            ui.id()
                                                .with("char_wswap")
                                                .with(pair_idx)
                                                .with(is_two),
                                            egui::Sense::click(),
                                        );
                                        let p = ui.painter();
                                        p.rect_filled(
                                            trect,
                                            CornerRadius {
                                                nw: 3,
                                                ne: 3,
                                                sw: 0,
                                                se: 0,
                                            },
                                            if active {
                                                Color32::from_rgb(30, 26, 18)
                                            } else if resp.hovered() {
                                                Color32::from_rgb(22, 25, 32)
                                            } else {
                                                Color32::from_rgb(13, 15, 20)
                                            },
                                        );
                                        p.rect_stroke(
                                            trect,
                                            CornerRadius {
                                                nw: 3,
                                                ne: 3,
                                                sw: 0,
                                                se: 0,
                                            },
                                            Stroke::new(
                                                1.0_f32,
                                                if active {
                                                    ACCENT_GOLD_DIM
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        let text_col = if active {
                                            ACCENT_GOLD
                                        } else if is_two && has_swap {
                                            Color32::from_rgb(176, 152, 102)
                                        } else {
                                            TEXT_MUTED
                                        };
                                        p.text(
                                            trect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            label,
                                            Self::font_poe_bold(12.0),
                                            text_col,
                                        );
                                        if resp.clicked() {
                                            self.char_ui.weapon_set_two = is_two;
                                        }
                                    }
                                }

                                // Determine if active Weapon is a 2H weapon with empty Offhand (ghost silhouette!)
                                let active_weapon_id = if self.char_ui.weapon_set_two {
                                    "Weapon2"
                                } else {
                                    "Weapon"
                                };
                                let active_offhand_id = if self.char_ui.weapon_set_two {
                                    "Offhand2"
                                } else {
                                    "Offhand"
                                };
                                let two_hand_ghost: Option<&CharacterItem> = snap
                                    .item_in_slot(active_weapon_id)
                                    .filter(|w| {
                                        snap.item_in_slot(active_offhand_id).is_none()
                                            && is_two_handed_weapon(w)
                                    });

                                // Paint all 10 authentic PoE paper-doll gear slots + official GGG socket/gem/link sprites
                                for (slot_id, rect) in layout.slots {
                                    let item = snap.item_in_slot(slot_id);
                                    let ghost_item = if slot_id == active_offhand_id {
                                        two_hand_ghost
                                    } else {
                                        None
                                    };
                                    if let Some(hit) = self.paint_poe_gear_slot(
                                        ui,
                                        rect,
                                        slot_id,
                                        item,
                                        ghost_item,
                                        u,
                                        sockets_ready,
                                    ) {
                                        hovered_tooltip = Some(hit);
                                    }
                                }

                                // Paint unified 5-Flask tray directly beneath Belt
                                let tray = layout.flask_tray_rect;
                                let p = ui.painter();
                                p.rect_filled(
                                    tray,
                                    CornerRadius::same(4),
                                    Color32::from_rgb(8, 10, 14),
                                );
                                p.rect_stroke(
                                    tray,
                                    CornerRadius::same(4),
                                    Stroke::new(1.2_f32, Color32::from_rgb(66, 62, 52)),
                                    egui::StrokeKind::Inside,
                                );
                                p.rect_stroke(
                                    tray.shrink(2.0),
                                    CornerRadius::same(3),
                                    Stroke::new(1.0_f32, Color32::from_rgb(32, 36, 46)),
                                    egui::StrokeKind::Inside,
                                );

                                for (idx, frect) in layout.flask_rects.iter().enumerate() {
                                    if idx > 0 {
                                        ui.painter().line_segment(
                                            [
                                                egui::pos2(frect.left(), tray.top() + 5.0),
                                                egui::pos2(frect.left(), tray.bottom() - 5.0),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(46, 50, 62, 165),
                                            ),
                                        );
                                    }
                                    let flask = snap.flask_in_slot(idx as u16);
                                    let resp = ui.interact(
                                        *frect,
                                        ui.id().with("char_flask").with(idx),
                                        egui::Sense::hover(),
                                    );
                                    let hovered = resp.hovered();
                                    let fp = ui.painter();
                                    if let Some(fl) = flask {
                                        let item_class = fl.effective_item_class();
                                        let (_tc, border_col, header_bg) =
                                            poe_rarity_palette(item_class);
                                        let cell_inner = frect.shrink(2.0);
                                        if hovered {
                                            fp.rect_filled(
                                                cell_inner,
                                                CornerRadius::same(2),
                                                Color32::from_rgba_unmultiplied(
                                                    header_bg.r().saturating_add(16),
                                                    header_bg.g().saturating_add(16),
                                                    header_bg.b().saturating_add(20),
                                                    185,
                                                ),
                                            );
                                            fp.rect_stroke(
                                                cell_inner,
                                                CornerRadius::same(2),
                                                Stroke::new(1.2_f32, border_col),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let art_r = frect.shrink2(Vec2::new(4.0, 6.0));
                                        if !fl.icon.is_empty() {
                                            self.icons.paint_icon_in_rect(fp, art_r, &fl.icon);
                                        } else {
                                            let short = if fl.base_type.len() > 10 {
                                                format!("{}...", &fl.base_type[..8])
                                            } else {
                                                fl.base_type.clone()
                                            };
                                            fp.with_clip_rect(art_r).text(
                                                art_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                short,
                                                Self::font_poe_smallcaps(9.5),
                                                poe_rarity_palette(item_class).0,
                                            );
                                        }
                                        if hovered {
                                            hovered_tooltip =
                                                Some((CharItemRef::Flask(idx as u16), *frect));
                                        }
                                    } else {
                                        fp.text(
                                            frect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            format!("{}", idx + 1),
                                            Self::font_mono(10.0),
                                            Color32::from_rgba_unmultiplied(96, 107, 128, 95),
                                        );
                                    }
                                }

                                // Subtle tapered separator between the 5-Flask tray and the centered Passive Jewel row(s)
                                let div_half = (layout.total_bounds.width() * 0.44).max(80.0);
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(
                                            layout.total_bounds.center().x - div_half,
                                            layout.jewel_divider_y,
                                        ),
                                        egui::pos2(
                                            layout.total_bounds.center().x + div_half,
                                            layout.jewel_divider_y,
                                        ),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(128, 104, 62, 85),
                                    ),
                                );

                                // Paint dynamic centered Passive Tree Jewel rows (1 row default, growing outward from center!)
                                for (idx, jrect) in layout.jewel_rects.iter().enumerate() {
                                    let jewel = snap.passive_jewels.get(idx);
                                    if let Some(hit) =
                                        self.paint_poe_jewel_slot(ui, *jrect, idx, jewel)
                                    {
                                        hovered_tooltip = Some(hit);
                                    }
                                }
                            });
                    },
                );
            },
        );

        #[cfg(test)]
        if hovered_tooltip.is_none() {
            if let Some(ref forced) = self.char_ui.test_hover_override {
                hovered_tooltip = Some(forced.clone());
            }
        }

        // 3. Crisp floating authentic Path of Exile hover tooltip strictly confined within the
        //    Character tab workspace bounds (`tab_bounds`) so it never covers the top tabs bar!
        if let Some((item_ref, anchor_rect)) = hovered_tooltip {
            if let Some((item, _slot_lbl)) = resolve_char_item(snap, &item_ref) {
                let gem_bonuses = match &item_ref {
                    CharItemRef::Socketed { slot, .. } => snap.item_in_slot(slot).map(|host| {
                        crate::poe_api::compute_socketed_gem_bonuses(
                            snap,
                            host,
                            item,
                            self.char_ui.weapon_set_two,
                        )
                    }),
                    _ => None,
                };
                self.render_character_floating_tooltip(
                    ui.ctx(),
                    item,
                    gem_bonuses.as_ref(),
                    &item_ref,
                    anchor_rect,
                    tab_bounds,
                );
            }
        } else {
            self.char_ui.hover_tooltip_key = None;
        }
    }

    /// Paints a single authentic double-framed PoE equipment slot with item artwork,
    /// subtle rarity/corrupted atmospheric backing, and official GGG `socket.png` socket/gem/link
    /// sprites. Returns hovered `(CharItemRef, anchor_rect)` prioritizing individual occupied
    /// sockets over the parent gear slot.
    #[allow(clippy::too_many_arguments)]
    fn paint_poe_gear_slot(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        slot_id: &str,
        item: Option<&CharacterItem>,
        ghost_item: Option<&CharacterItem>,
        u: f32,
        sockets_ready: bool,
    ) -> Option<(CharItemRef, egui::Rect)> {
        let resp = ui.interact(
            rect,
            ui.id().with("poe_gear_slot").with(slot_id),
            egui::Sense::hover(),
        );
        let slot_hovered = resp.hovered();
        let ptr_pos = ui.ctx().input(|i| i.pointer.hover_pos());

        // Compute socket positions up front so we can check socket-level hover BEFORE painting
        let (sock_centers, sock_sz) = item
            .map(|it| compute_socket_centers(rect, it, u))
            .unwrap_or_default();
        let sock_r = sock_sz * 0.5;

        let mut hovered_socket_idx: Option<usize> = None;
        if sockets_ready {
            if let (Some(it), Some(pos)) = (item, ptr_pos) {
                if rect.contains(pos) {
                    let mut best_dist = sock_r + 1.5;
                    for (idx, c) in sock_centers.iter().enumerate() {
                        let d = pos.distance(*c);
                        if d <= best_dist
                            && it
                                .socketed_items
                                .iter()
                                .any(|s| s.socket_index == Some(idx as u8))
                        {
                            best_dist = d;
                            hovered_socket_idx = Some(idx);
                        }
                    }
                }
            }
        }

        let p = ui.painter();

        // Outer beveled PoE slot frame (recessed obsidian well + double hairline border)
        p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(8, 10, 14));

        if let Some(it) = item {
            let item_class = it.effective_item_class();
            let (_title_col, border_col, header_bg) = poe_rarity_palette(item_class);

            // Subtle atmospheric rarity / corruption inner glow
            let inner_well = rect.shrink(2.0);
            let glow_col = if it.corrupted {
                Color32::from_rgba_unmultiplied(110, 22, 24, if slot_hovered { 95 } else { 62 })
            } else {
                Color32::from_rgba_unmultiplied(
                    header_bg.r().saturating_add(14),
                    header_bg.g().saturating_add(14),
                    header_bg.b().saturating_add(18),
                    if slot_hovered { 155 } else { 105 },
                )
            };
            p.rect_filled(inner_well, CornerRadius::same(3), glow_col);

            // Double border: outer bronze/rarity rim + inner crisp dark bevel
            let outer_col = if slot_hovered && hovered_socket_idx.is_none() {
                ACCENT_GOLD
            } else {
                Color32::from_rgba_unmultiplied(
                    border_col.r().saturating_add(18),
                    border_col.g().saturating_add(18),
                    border_col.b().saturating_add(12),
                    205,
                )
            };
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(if slot_hovered { 1.4_f32 } else { 1.1_f32 }, outer_col),
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                inner_well,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(28, 30, 38, 180)),
                egui::StrokeKind::Inside,
            );

            // Item artwork centered at authentic PoE `w x h` grid proportions (so 1x3 Wands / 2x3 Shields
            // render at true in-game scale inside 2x4 Weapon/Offhand slots rather than over-scaling!)
            let inner_bounds = rect.shrink(4.0);
            let grid_sz = Vec2::new(
                (it.w.max(1) as f32 * u).min(inner_bounds.width()),
                (it.h.max(1) as f32 * u).min(inner_bounds.height()),
            );
            let art_rect = egui::Rect::from_center_size(inner_bounds.center(), grid_sz);
            if !it.icon.is_empty() {
                self.icons.paint_icon_in_rect(p, art_rect, &it.icon);
            } else {
                let short = if it.name.len() > 14 {
                    format!("{}...", &it.name[..11])
                } else {
                    it.name.clone()
                };
                p.with_clip_rect(inner_bounds).text(
                    inner_bounds.center(),
                    egui::Align2::CENTER_CENTER,
                    short,
                    Self::font_poe_smallcaps(10.0),
                    poe_rarity_palette(item_class).0,
                );
            }

            // Paint official GGG `socket.png` sockets, active/support/abyssal gem sprites,
            // and forged-gold link bars ON TOP (exact GGG `z-index: 1` stacking order!)
            if sockets_ready && !sock_centers.is_empty() {
                for (idx, center) in sock_centers.iter().enumerate() {
                    let sock = &it.sockets[idx];
                    self.icons
                        .paint_poe_socket_sprite(p, *center, sock_sz, &sock.colour);
                    if let Some(gem) = it
                        .socketed_items
                        .iter()
                        .find(|s| s.socket_index == Some(idx as u8))
                    {
                        let gem_col = resolve_gem_sprite_colour(gem, &sock.colour);
                        self.icons.paint_poe_gem_sprite(
                            p,
                            *center,
                            sock_sz,
                            gem_col,
                            gem.is_support,
                            gem.is_abyss_jewel,
                        );
                        if hovered_socket_idx == Some(idx) {
                            p.circle_stroke(
                                *center,
                                sock_r + 1.5,
                                Stroke::new(1.6_f32, Color32::from_rgba_unmultiplied(255, 240, 196, 225)),
                            );
                        }
                    }
                }
                for i in 0..sock_centers.len().saturating_sub(1) {
                    if it.sockets[i].group == it.sockets[i + 1].group {
                        self.icons.paint_poe_link_sprite(
                            p,
                            sock_centers[i],
                            sock_centers[i + 1],
                            sock_sz,
                        );
                    }
                }
            }

            // Return socketed gem hover if cursor is directly over an occupied socket; otherwise gear slot
            if let Some(sidx) = hovered_socket_idx {
                if let Some(vec_idx) = it
                    .socketed_items
                    .iter()
                    .position(|s| s.socket_index == Some(sidx as u8))
                {
                    let c = sock_centers[sidx];
                    let srect = egui::Rect::from_center_size(c, Vec2::splat(sock_r * 2.0));
                    return Some((
                        CharItemRef::Socketed {
                            slot: slot_id.to_string(),
                            index: vec_idx,
                        },
                        srect,
                    ));
                }
            }
            if slot_hovered {
                return Some((CharItemRef::Slot(slot_id.to_string()), rect));
            }
        } else {
            // Empty slot (or dimmed 2H weapon ghost silhouette in Offhand)
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, Color32::from_rgb(52, 50, 46)),
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                rect.shrink(2.0),
                CornerRadius::same(3),
                Stroke::new(1.0_f32, Color32::from_rgb(24, 27, 35)),
                egui::StrokeKind::Inside,
            );
            if let Some(ghost) = ghost_item {
                let inner_bounds = rect.shrink(4.0);
                let grid_sz = Vec2::new(
                    (ghost.w.max(1) as f32 * u).min(inner_bounds.width()),
                    (ghost.h.max(1) as f32 * u).min(inner_bounds.height()),
                );
                let art_rect = egui::Rect::from_center_size(inner_bounds.center(), grid_sz);
                if !ghost.icon.is_empty() {
                    let start_idx = next_shape_idx(ui.ctx(), ui.layer_id());
                    self.icons.paint_icon_in_rect(p, art_rect, &ghost.icon);
                    let layer_id = ui.layer_id();
                    ui.ctx().graphics_mut(|g| {
                        if let Some(pl) = g.get_mut(layer_id) {
                            let end_idx = pl.next_idx().0;
                            for idx in start_idx.0..end_idx {
                                pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                                    multiply_shape_opacity(&mut cs.shape, 0.24);
                                });
                            }
                        }
                    });
                }
            } else {
                let short = match slot_id {
                    "Weapon" | "Weapon2" => "Weapon",
                    "Offhand" | "Offhand2" => "Offhand",
                    "BodyArmour" => "Body",
                    "Ring" | "Ring2" => "Ring",
                    other => other,
                };
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    short,
                    Self::font_mono(9.5),
                    Color32::from_rgba_unmultiplied(96, 107, 128, 105),
                );
            }
        }

        None
    }

    /// Paints a single centered `1u x 1u` Passive Tree Jewel slot directly below the 5-Flask tray.
    fn paint_poe_jewel_slot(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        idx: usize,
        jewel: Option<&CharacterItem>,
    ) -> Option<(CharItemRef, egui::Rect)> {
        let resp = ui.interact(
            rect,
            ui.id().with("poe_passive_jewel_slot").with(idx),
            egui::Sense::hover(),
        );
        let hovered = resp.hovered();
        let p = ui.painter();

        p.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(8, 10, 14));

        if let Some(jw) = jewel {
            let item_class = jw.effective_item_class();
            let (_title_col, border_col, header_bg) = poe_rarity_palette(item_class);
            let inner_well = rect.shrink(2.0);
            let glow_col = if jw.corrupted {
                Color32::from_rgba_unmultiplied(110, 22, 24, if hovered { 95 } else { 62 })
            } else {
                Color32::from_rgba_unmultiplied(
                    header_bg.r().saturating_add(14),
                    header_bg.g().saturating_add(14),
                    header_bg.b().saturating_add(18),
                    if hovered { 160 } else { 105 },
                )
            };
            p.rect_filled(inner_well, CornerRadius::same(3), glow_col);
            let outer_col = if hovered {
                ACCENT_GOLD
            } else {
                Color32::from_rgba_unmultiplied(
                    border_col.r().saturating_add(18),
                    border_col.g().saturating_add(18),
                    border_col.b().saturating_add(12),
                    205,
                )
            };
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(if hovered { 1.4_f32 } else { 1.1_f32 }, outer_col),
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                inner_well,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(28, 30, 38, 180)),
                egui::StrokeKind::Inside,
            );

            let art_rect = rect.shrink(5.0);
            if !jw.icon.is_empty() {
                self.icons.paint_icon_in_rect(p, art_rect, &jw.icon);
            } else {
                let short = if jw.name.len() > 8 {
                    format!("{}..", &jw.name[..6])
                } else {
                    jw.name.clone()
                };
                p.with_clip_rect(art_rect).text(
                    art_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    short,
                    Self::font_poe_smallcaps(9.0),
                    poe_rarity_palette(item_class).0,
                );
            }
            if hovered {
                return Some((CharItemRef::PassiveJewel(idx), rect));
            }
        } else {
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, Color32::from_rgb(52, 50, 46)),
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                rect.shrink(2.0),
                CornerRadius::same(3),
                Stroke::new(1.0_f32, Color32::from_rgb(24, 27, 35)),
                egui::StrokeKind::Inside,
            );
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Jewel",
                Self::font_mono(9.0),
                Color32::from_rgba_unmultiplied(96, 107, 128, 95),
            );
        }

        None
    }

    fn render_character_floating_tooltip(
        &mut self,
        ctx: &egui::Context,
        item: &CharacterItem,
        gem_bonuses: Option<&crate::poe_api::GemBonusBreakdown>,
        item_ref: &CharItemRef,
        anchor_rect: egui::Rect,
        tab_bounds: egui::Rect,
    ) {
        // Strictly confine floating tooltips inside the Character tab workspace so they NEVER
        // overlap the top command header or folder tabs bar (`Overview / Stash / ... / Settings`).
        let bounds = tab_bounds.shrink2(Vec2::new(4.0, 4.0));
        let max_h = bounds.height().max(200.0);
        let plate_w = 436.0_f32.min((bounds.width() - 16.0).max(280.0));

        let same_item = self.char_ui.hover_tooltip_key.as_ref() == Some(item_ref);
        let natural_est_h = estimate_tooltip_height(item, gem_bonuses, 1.0);
        let measured_h = if same_item && self.char_ui.hover_tooltip_size.y > 40.0 {
            self.char_ui.hover_tooltip_size.y
        } else {
            natural_est_h
        };
        // If an unusually long tooltip (e.g. Vaal Hybrid Gem on an 860px window) would exceed
        // the Character tab's available height, smoothly tighten font scale so it still fits 100% inside.
        let font_scale = if measured_h > max_h - 4.0 {
            ((max_h - 8.0) / measured_h.max(1.0)).clamp(0.76, 0.96)
        } else {
            1.0
        };
        let est_h = (if same_item && self.char_ui.hover_tooltip_size.y > 40.0 {
            self.char_ui.hover_tooltip_size.y
        } else {
            estimate_tooltip_height(item, gem_bonuses, font_scale)
        })
        .clamp(120.0, max_h);

        // Prefer opening cleanly to the LEFT of the hovered item (into the clean open left side!)
        let mut x = anchor_rect.left() - plate_w - 14.0;
        if x < bounds.left() {
            let right_x = anchor_rect.right() + 14.0;
            if right_x + plate_w <= bounds.right() {
                x = right_x;
            } else {
                x = bounds.left();
            }
        }
        x = x.clamp(bounds.left(), (bounds.right() - plate_w).max(bounds.left()));

        let max_y = (bounds.bottom() - est_h).max(bounds.top());
        let y = (anchor_rect.center().y - est_h * 0.5).clamp(bounds.top(), max_y);

        let area_resp = egui::Area::new(egui::Id::new("char_gear_hover_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x.round(), y.round()))
            .constrain_to(bounds)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);
                ui.set_max_height(max_h);
                self.render_character_item_tooltip_plate(
                    ui,
                    item,
                    gem_bonuses,
                    plate_w,
                    font_scale,
                );
            });
        let measured = area_resp.response.rect.size();
        self.char_ui.hover_tooltip_key = Some(item_ref.clone());
        if measured.x > 60.0 && measured.y > 40.0 {
            // Store normalized (1.0-scale) height estimate when scaled down, or exact height at 1.0
            self.char_ui.hover_tooltip_size = if font_scale < 0.99 {
                Vec2::new(measured.x, (measured.y / font_scale).min(max_h * 1.4))
            } else {
                measured
            };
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

    /// Renders an authentic in-game Path of Exile item tooltip plate for any equipped item,
    /// flask, passive jewel, or socketed gem (zero pricing footer).
    fn render_character_item_tooltip_plate(
        &mut self,
        ui: &mut egui::Ui,
        item: &CharacterItem,
        gem_bonuses: Option<&crate::poe_api::GemBonusBreakdown>,
        plate_w: f32,
        font_scale: f32,
    ) {
        let fs = |base: f32| (base * font_scale).max(10.0);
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
        let poe_corrupt_col = Color32::from_rgb(210, 48, 48);
        let poe_mirror_col = Color32::from_rgb(154, 210, 236);
        let poe_bg = Color32::from_rgb(6, 7, 10);

        let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
            ui.add_space((3.5 * font_scale).max(2.0));
            let w = ui.available_width().max(60.0);
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(w, (10.0 * font_scale).max(7.0)), egui::Sense::hover());
            icons.paint_poe_separator(ui.painter(), r, item_class, border_col);
            ui.add_space((3.5 * font_scale).max(2.0));
        };

        egui::Frame::new()
            .fill(poe_bg)
            .corner_radius(CornerRadius::same(2))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(border_col.r(), border_col.g(), border_col.b(), 215),
            ))
            .shadow(egui::Shadow {
                offset: [0, 8],
                blur: 22,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 195),
            })
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);

                // Official 3-piece GGG rarity header
                let header_title = if !item.tooltip.display_title_override.is_empty() {
                    item.tooltip.display_title_override.as_str()
                } else {
                    item.name.as_str()
                };
                let sub_base = if !item.tooltip.display_title_override.is_empty() {
                    ""
                } else {
                    item.subtitle_line()
                };
                let has_sub = !sub_base.is_empty();
                let endcap_pad = (if has_sub { 50.0_f32 } else { 34.0_f32 }).min(plate_w * 0.24);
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
                    &clean_tooltip_line(header_title),
                    Self::font_poe_smallcaps(fs(18.5)),
                    title_col,
                );
                let sub_g = has_sub.then(|| {
                    layout_centered(
                        ui,
                        &clean_tooltip_line(sub_base),
                        Self::font_poe_smallcaps(fs(15.0)),
                        title_col,
                    )
                });
                let text_block_h =
                    name_g.size().y + sub_g.as_ref().map(|g| 2.0 + g.size().y).unwrap_or(0.0);
                let header_h = (text_block_h + 16.0)
                    .max((if has_sub { 58.0 } else { 40.0 }) * font_scale);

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
                    .inner_margin(Margin::symmetric(16, (10.0 * font_scale).round() as i8))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 32.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = (2.2 * font_scale).max(1.2);

                            let mut has_section = false;
                            let tt = &item.tooltip;

                            // Section 1: Properties (styled with authentic GGG white / augmented-blue / elemental highlights
                            // and live gem Level/Quality bonus breakdowns for socketed gems!)
                            let mut prop_lines: Vec<crate::poe_api::StyledTooltipLine> =
                                if !tt.styled_properties.is_empty() {
                                    tt.styled_properties.clone()
                                } else {
                                    tt.properties
                                        .iter()
                                        .map(|p| crate::poe_api::style_plain_property_line(p))
                                        .filter(|l| !l.is_empty())
                                        .collect()
                                };
                            let legacy_ilvl = extract_ilvl_from_styled_props(&mut prop_lines);
                            if let Some(bonuses) = gem_bonuses {
                                prop_lines = crate::poe_api::apply_gem_bonuses_to_styled_properties(
                                    prop_lines, bonuses,
                                );
                            }
                            if !prop_lines.is_empty() {
                                for prop in &prop_lines {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            prop,
                                            Self::font_poe_smallcaps(fs(14.5)),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            // Section 2: Item Level & Requirements (strictly separated from Properties
                            // by an ornate horizontal divider, matching in-game Path of Exile!)
                            let ilvl_line: Option<crate::poe_api::StyledTooltipLine> =
                                if item.ilvl > 0 && !matches!(item_class, 4..=6) {
                                    Some(crate::poe_api::style_plain_property_line(&format!(
                                        "Item Level: {}",
                                        item.ilvl
                                    )))
                                } else {
                                    legacy_ilvl
                                };
                            let req_lines: Vec<crate::poe_api::StyledTooltipLine> =
                                if !tt.styled_requirements.is_empty() {
                                    tt.styled_requirements.clone()
                                } else {
                                    tt.requirements
                                        .iter()
                                        .map(|r| crate::poe_api::style_plain_requirement_line(r))
                                        .filter(|l| !l.is_empty())
                                        .collect()
                                };
                            if ilvl_line.is_some() || !req_lines.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if let Some(ref ilvl) = ilvl_line {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            ilvl,
                                            Self::font_poe_smallcaps(fs(14.5)),
                                        ))
                                        .wrap(),
                                    );
                                }
                                for req in &req_lines {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            req,
                                            Self::font_poe_smallcaps(fs(14.5)),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !tt.sec_descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(clean_tooltip_line(&tt.sec_descr_text).as_ref())
                                            .font(Self::font_poe_smallcaps(fs(14.0)))
                                            .color(poe_gem_desc_col),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            if !tt.enchant_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &tt.enchant_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_enchant_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !tt.implicit_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &tt.implicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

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
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_fractured_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.explicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.crafted_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_crafted_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.veiled_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_veiled_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in &tt.crucible_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(m).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(15.0)))
                                                .color(poe_crucible_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !tt.hybrid_title.is_empty()
                                && (!tt.styled_hybrid_properties.is_empty()
                                    || !tt.hybrid_properties.is_empty()
                                    || !tt.hybrid_sec_descr.is_empty()
                                    || !tt.hybrid_explicit_mods.is_empty())
                            {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(clean_tooltip_line(&tt.hybrid_title).as_ref())
                                        .font(Self::font_poe_smallcaps(fs(16.0)))
                                        .color(title_col),
                                );
                                let h_props: Vec<crate::poe_api::StyledTooltipLine> =
                                    if !tt.styled_hybrid_properties.is_empty() {
                                        tt.styled_hybrid_properties.clone()
                                    } else {
                                        tt.hybrid_properties
                                            .iter()
                                            .map(|p| crate::poe_api::style_plain_property_line(p))
                                            .filter(|l| !l.is_empty())
                                            .collect()
                                    };
                                if !h_props.is_empty() {
                                    paint_sep(ui, &mut self.icons);
                                    for hp in &h_props {
                                        ui.add(
                                            egui::Label::new(styled_tooltip_layout_job(
                                                hp,
                                                Self::font_poe_smallcaps(fs(14.0)),
                                            ))
                                            .wrap(),
                                        );
                                    }
                                }
                                if !tt.hybrid_sec_descr.is_empty() {
                                    paint_sep(ui, &mut self.icons);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(&tt.hybrid_sec_descr).as_ref())
                                                .font(Self::font_poe_smallcaps(fs(14.0)))
                                                .color(poe_gem_desc_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                if !tt.hybrid_explicit_mods.is_empty() {
                                    paint_sep(ui, &mut self.icons);
                                    for hm in &tt.hybrid_explicit_mods {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(clean_tooltip_line(hm).as_ref())
                                                    .font(Self::font_poe_smallcaps(fs(15.0)))
                                                    .color(poe_mod_blue),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }
                                has_section = true;
                            }

                            let mut flag_lines: Vec<(String, Color32)> = Vec::new();
                            if !item.identified {
                                flag_lines.push(("Unidentified".to_string(), poe_corrupt_col));
                            }
                            if item.twice_corrupted {
                                flag_lines.push(("Twice Corrupted".to_string(), poe_corrupt_col));
                            } else if item.corrupted {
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
                                            .font(Self::font_poe_smallcaps(fs(15.0)))
                                            .color(col),
                                    );
                                }
                                has_section = true;
                            }

                            if !tt.flavour_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for fl in &tt.flavour_text {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_tooltip_line(fl).as_ref())
                                                .font(Self::font_poe_italic(fs(14.0)))
                                                .color(poe_flavour_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !tt.descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(clean_tooltip_line(&tt.descr_text).as_ref())
                                            .font(Self::font_poe_italic(fs(13.5)))
                                            .color(Color32::from_rgb(154, 154, 162)),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            let sock_summary = format_socket_summary(&item.sockets, item.links);
                            if !sock_summary.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(sock_summary)
                                        .font(Self::font_mono(fs(12.0)))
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
    fn jewel_row_partitioner_balances_rows_without_orphan_jewels() {
        assert_eq!(partition_jewel_rows(0, JEWELS_PER_ROW), vec![0]);
        for n in 1..=10 {
            assert_eq!(
                partition_jewel_rows(n, JEWELS_PER_ROW),
                vec![n],
                "1..=10 jewels must stay on a single centered row"
            );
        }
        // Never orphan 1-2 jewels on a second/third row; balance cleanly across rows!
        assert_eq!(partition_jewel_rows(11, JEWELS_PER_ROW), vec![6, 5]);
        assert_eq!(partition_jewel_rows(12, JEWELS_PER_ROW), vec![6, 6]);
        assert_eq!(partition_jewel_rows(13, JEWELS_PER_ROW), vec![7, 6]);
        assert_eq!(partition_jewel_rows(19, JEWELS_PER_ROW), vec![10, 9]);
        assert_eq!(partition_jewel_rows(20, JEWELS_PER_ROW), vec![10, 10]);
        assert_eq!(partition_jewel_rows(21, JEWELS_PER_ROW), vec![7, 7, 7]);
        assert_eq!(partition_jewel_rows(22, JEWELS_PER_ROW), vec![8, 7, 7]);
    }

    #[test]
    fn poe_inventory_slot_rects_never_overlap_and_preserve_mirror_symmetry() {
        for set_two in [false, true] {
            for u in [36.0_f32, 44.0, 60.0, 70.0] {
                for jewel_count in [0_usize, 1, 5, 9, 10, 11, 12, 16, 20, 21, 22] {
                    let origin = egui::pos2(80.0, 60.0);
                    let layout = compute_poe_inventory_layout(origin, u, set_two, jewel_count);
                    assert_eq!(layout.slots.len(), 10);

                    let expected_counts = partition_jewel_rows(jewel_count, JEWELS_PER_ROW);
                    let expected_rows = expected_counts.len();
                    assert_eq!(layout.jewel_row_count, expected_rows);
                    assert_eq!(layout.jewel_rects.len(), jewel_count.max(1));

                    // Every gear slot must stay strictly inside total_bounds and never overlap another slot or the flask tray
                    for (name, r) in &layout.slots {
                        assert!(
                            r.left() >= layout.total_bounds.left() - 0.01
                                && r.top() >= layout.total_bounds.top() - 0.01
                                && r.right() <= layout.total_bounds.right() + 0.01
                                && r.bottom() <= layout.flask_tray_rect.top() + 0.01,
                            "Slot {name} out of bounds: {r:?}"
                        );
                    }
                    for i in 0..layout.slots.len() {
                        for j in (i + 1)..layout.slots.len() {
                            let inter = layout.slots[i].1.intersect(layout.slots[j].1);
                            assert!(
                                inter.width() <= 0.01 || inter.height() <= 0.01,
                                "Slots {} and {} overlapped: {:?} vs {:?}",
                                layout.slots[i].0,
                                layout.slots[j].0,
                                layout.slots[i].1,
                                layout.slots[j].1
                            );
                        }
                    }

                    // Authentic PoE alignment invariants:
                    let gloves = layout.slots.iter().find(|(k, _)| *k == "Gloves").unwrap().1;
                    let belt = layout.slots.iter().find(|(k, _)| *k == "Belt").unwrap().1;
                    let boots = layout.slots.iter().find(|(k, _)| *k == "Boots").unwrap().1;
                    assert!((gloves.bottom() - belt.bottom()).abs() < 0.01);
                    assert!((boots.bottom() - belt.bottom()).abs() < 0.01);

                    let ring_l = layout.slots.iter().find(|(k, _)| *k == "Ring").unwrap().1;
                    let ring_r = layout.slots.iter().find(|(k, _)| *k == "Ring2").unwrap().1;
                    let amulet = layout.slots.iter().find(|(k, _)| *k == "Amulet").unwrap().1;
                    assert!((ring_l.right() - gloves.right()).abs() < 0.01);
                    assert!((ring_r.left() - boots.left()).abs() < 0.01);
                    assert!((amulet.left() - boots.left()).abs() < 0.01);

                    assert!((layout.flask_tray_rect.left() - ring_l.left()).abs() < 0.01);
                    assert!((layout.flask_tray_rect.right() - ring_r.right()).abs() < 0.01);

                    // Dynamic Passive Tree Jewel rows: centered around inventory cx, strictly within
                    // Weapon.left..Offhand.right, balanced row counts, zero overlaps
                    let inv_cx = layout.total_bounds.center().x;
                    for (idx, jr) in layout.jewel_rects.iter().enumerate() {
                        assert!(
                            jr.top() > layout.flask_tray_rect.bottom()
                                && jr.left() >= layout.total_bounds.left() - 0.5
                                && jr.right() <= layout.total_bounds.right() + 0.5
                                && jr.bottom() <= layout.total_bounds.bottom() + 0.5,
                            "Jewel {idx} out of bounds at u={u}, count={jewel_count}: {jr:?} vs {:?}",
                            layout.total_bounds
                        );
                    }
                    let mut offset = 0usize;
                    for (row, &cnt) in expected_counts.iter().enumerate() {
                        let span = cnt.max(1);
                        let row_left = layout.jewel_rects[offset].left();
                        let row_right = layout.jewel_rects[offset + span - 1].right();
                        let row_cx = (row_left + row_right) * 0.5;
                        assert!(
                            (row_cx - inv_cx).abs() <= 1.5,
                            "Jewel row {row} not centered (jewel_count={jewel_count}): row_cx={row_cx}, inv_cx={inv_cx}"
                        );
                        offset += span;
                    }
                }
            }
        }
    }

    #[test]
    fn character_tab_populated_renders_inventory_sockets_and_floating_tooltips_with_zero_overflow() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = crate::ui::tests::make_test_app();
        app.icons
            .insert_test_texture(&ctx, crate::icons::POE_SOCKET_SPRITE_URL, 213, 175);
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
            assert!(joined.contains("StormBrandExile"), "Missing character name in top bar");
            assert!(joined.contains("Lv. 97, Elementalist"), "Missing level & ascendancy in top bar");
            assert!(joined.contains("Sync Char"), "Missing Sync Char button in top bar");
            assert!(joined.contains("INVENTORY"), "Missing INVENTORY plaque");
            assert!(
                !joined.contains("ITEM INSPECTOR")
                    && !joined.contains("EQUIPPED SKILL GEMS")
                    && !joined.contains("Sync Character"),
                "Redundant Character header card & docked cards should stay removed"
            );
        }

        // Verify floating hover tooltip renders cleanly for gear, socketed gem, and passive jewel
        // with ZERO pricing footer!
        fn collect_shape_text(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_shape_text(s, out);
                    }
                }
                _ => {}
            }
        }

        // Hover a tall item anchored near the VERY TOP of the Character tab (like Weapon/Helm)
        // with the full top header + folder tabs rendered, and assert the tooltip stays STRICTLY
        // inside the Character tab workspace (`y >= tab_rect.top()` and `y <= tab_rect.bottom()`),
        // never covering the folder tabs bar!
        let top_anchor = egui::Rect::from_min_size(egui::pos2(900.0, 120.0), Vec2::new(120.0, 240.0));
        app.char_ui.test_hover_override = Some((CharItemRef::Slot("BodyArmour".to_string()), top_anchor));
        let mut tip_txt = String::new();
        let mut tip_tab_rect = egui::Rect::NOTHING;
        let mut last_tip_shapes = Vec::new();
        for _ in 0..3 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(
                            crate::config::MIN_WINDOW_WIDTH,
                            crate::config::MIN_WINDOW_HEIGHT,
                        ),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(BG_CANVAS)
                                .inner_margin(Margin::symmetric(20, 16)),
                        )
                        .show(ctx, |ui| {
                            tip_tab_rect = ui.max_rect();
                            app.render_character(ui, &state);
                        });
                },
            );
            tip_txt.clear();
            for cs in &out.shapes {
                collect_shape_text(&cs.shape, &mut tip_txt);
            }
            last_tip_shapes = out.shapes;
        }
        assert!(tip_txt.contains("Bramble Shroud"), "BodyArmour floating tooltip missing");
        assert!(tip_txt.contains("Vaal Regalia"), "BodyArmour base type missing in floating tooltip");
        assert!(tip_txt.contains("Item Level: 86"), "Item Level missing in BodyArmour tooltip");
        assert!(tip_txt.contains("Requires Level 68, 194 Int"), "Requirements missing in BodyArmour tooltip");
        assert!(tip_txt.contains("Sockets: 6 (6-Link)"), "Sockets summary missing");
        assert!(
            !tip_txt.contains("Unit ") && !tip_txt.contains("Total ("),
            "Floating tooltip must have zero pricing lines"
        );
        // Verify horizontal separator exists cleanly between `Energy Shield: 712` and `Item Level: 86`
        // AND verify `Quality: +20%` highlights `+20%` in PoE Augmented Blue (`#8888FF`)!
        let mut es_bottom = None;
        let mut ilvl_top = None;
        let mut has_blue_quality_span = false;
        let mut sep_y_positions: Vec<f32> = Vec::new();
        fn inspect_tooltip_shapes(
            shape: &egui::Shape,
            es_bottom: &mut Option<f32>,
            ilvl_top: &mut Option<f32>,
            has_blue_quality_span: &mut bool,
            sep_y_positions: &mut Vec<f32>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    let txt = t.galley.text();
                    let r = shape.visual_bounding_rect();
                    if txt.contains("Energy Shield: 712") {
                        *es_bottom = Some(r.bottom());
                    }
                    if txt.contains("Item Level: 86") {
                        *ilvl_top = Some(r.top());
                    }
                    if txt.contains("Quality: +20%") {
                        for sec in &t.galley.job.sections {
                            let seg = &t.galley.job.text[sec.byte_range.clone()];
                            if seg.contains("+20%")
                                && sec.format.color == Color32::from_rgb(136, 136, 255)
                            {
                                *has_blue_quality_span = true;
                            }
                        }
                    }
                }
                egui::Shape::LineSegment { points, .. }
                    if (points[0].y - points[1].y).abs() < 0.5
                        && (points[1].x - points[0].x).abs() > 60.0 =>
                {
                    sep_y_positions.push(points[0].y);
                }
                egui::Shape::Mesh(m) => {
                    let r = m.calc_bounds();
                    if r.width() > 60.0 && r.height() <= 12.0 {
                        sep_y_positions.push(r.center().y);
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        inspect_tooltip_shapes(
                            s,
                            es_bottom,
                            ilvl_top,
                            has_blue_quality_span,
                            sep_y_positions,
                        );
                    }
                }
                _ => {}
            }
        }
        for cs in &last_tip_shapes {
            inspect_tooltip_shapes(
                &cs.shape,
                &mut es_bottom,
                &mut ilvl_top,
                &mut has_blue_quality_span,
                &mut sep_y_positions,
            );
        }
        assert!(
            has_blue_quality_span,
            "Quality value `+20%` must render in PoE Augmented Blue (#8888FF)"
        );
        let es_b = es_bottom.expect("Energy Shield line found");
        let il_t = ilvl_top.expect("Item Level line found");
        assert!(
            sep_y_positions.iter().any(|&y| y > es_b - 1.0 && y < il_t + 1.0),
            "Expected horizontal separator between Energy Shield ({es_b}) and Item Level ({il_t}); seps={sep_y_positions:?}"
        );
        // Verify tooltip top/bottom stay strictly confined within the Character tab (`tip_tab_rect`)
        for needle in ["Vaal Regalia", "Sockets: 6 (6-Link)"] {
            let r = last_tip_shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(cs.shape.visual_bounding_rect())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Expected tooltip text '{needle}'"));
            assert!(
                r.top() >= tip_tab_rect.top() - 1.0 && r.bottom() <= tip_tab_rect.bottom() + 1.0,
                "Tooltip text '{needle}' escaped Character tab bounds: {:?} vs tab {:?}",
                r,
                tip_tab_rect
            );
        }

        let anchor = egui::Rect::from_min_size(egui::pos2(900.0, 260.0), Vec2::new(120.0, 180.0));

        // Verify socketed gem floating tooltip (including Empower + Wand Global Modifiers + Socket Colour Quality!)
        app.char_ui.test_hover_override = Some((
            CharItemRef::Socketed {
                slot: "BodyArmour".to_string(),
                index: 0,
            },
            anchor,
        ));
        let mut gem_txt = String::new();
        for _ in 0..2 {
            let gem_out = ctx.run(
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
            gem_txt.clear();
            for cs in &gem_out.shapes {
                collect_shape_text(&cs.shape, &mut gem_txt);
            }
        }
        assert!(
            gem_txt.contains("Penance Brand of Dissipation"),
            "Socketed gem floating tooltip missing"
        );
        assert!(
            gem_txt.contains("Level: 26")
                && gem_txt.contains("21 Levels from Gem (Max)")
                && gem_txt.contains("+3 Levels from Support Gems")
                && gem_txt.contains("+2 Levels from Global Modifiers")
                && gem_txt.contains("+10% Quality from Socket Colour"),
            "Expected live gem level & quality breakdown in tooltip; got:\n{gem_txt}"
        );

        // Verify passive jewel floating tooltip
        app.char_ui.test_hover_override = Some((CharItemRef::PassiveJewel(0), anchor));
        let mut jewel_txt = String::new();
        for _ in 0..2 {
            let jewel_out = ctx.run(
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
            jewel_txt.clear();
            for cs in &jewel_out.shapes {
                collect_shape_text(&cs.shape, &mut jewel_txt);
            }
        }
        assert!(
            jewel_txt.contains("Watcher's Eye"),
            "Passive jewel floating tooltip missing"
        );
    }
}
