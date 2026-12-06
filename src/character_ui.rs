use super::*;
use crate::poe_api::{CharacterGearSnapshot, CharacterItem, ItemSocket};

/// Stable identifier for any hoverable/inspectable item on the Character Inventory card
/// (equipped slot, flask, or individual socketed gem / Abyssal Jewel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CharItemRef {
    Slot(String),
    Flask(u16),
    Socketed { slot: String, index: usize },
}

#[derive(Debug, Clone, Default)]
pub(super) struct CharacterTabUiState {
    pub weapon_set_two: bool,
    /// Tracks which character name we already auto-requested once so failed syncs don't loop.
    pub auto_requested_char: Option<String>,
    /// Last measured floating tooltip size for vertical screen-edge clamping without flicker.
    pub hover_tooltip_size: Vec2,
    /// Optional forced preview item used by headless UI tests.
    #[cfg(test)]
    pub test_hover_override: Option<(CharItemRef, egui::Rect)>,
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

fn socket_palette(colour: &str) -> (Color32, Color32, Color32) {
    // Returns (rim_mid, rim_highlight, gem_core)
    match colour.trim().to_ascii_uppercase().as_str() {
        "R" | "S" => (
            Color32::from_rgb(176, 46, 42),
            Color32::from_rgb(236, 114, 98),
            Color32::from_rgb(220, 44, 48),
        ),
        "G" | "D" => (
            Color32::from_rgb(44, 152, 68),
            Color32::from_rgb(122, 226, 134),
            Color32::from_rgb(44, 204, 88),
        ),
        "B" | "I" => (
            Color32::from_rgb(48, 108, 206),
            Color32::from_rgb(124, 184, 250),
            Color32::from_rgb(66, 162, 248),
        ),
        "W" => (
            Color32::from_rgb(194, 198, 208),
            Color32::from_rgb(246, 248, 252),
            Color32::from_rgb(232, 236, 244),
        ),
        "A" => (
            Color32::from_rgb(76, 82, 92),
            Color32::from_rgb(168, 144, 96),
            Color32::from_rgb(62, 164, 144),
        ),
        "DV" => (
            Color32::from_rgb(178, 148, 82),
            Color32::from_rgb(236, 206, 136),
            Color32::from_rgb(218, 182, 98),
        ),
        _ => (
            Color32::from_rgb(148, 154, 166),
            Color32::from_rgb(212, 218, 228),
            Color32::from_rgb(178, 186, 198),
        ),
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
/// (derived directly from the real in-game slot proportions).
pub(super) struct PoeInventoryLayout {
    pub slots: [(&'static str, egui::Rect); 10],
    pub weapon_swap_tabs: (egui::Rect, egui::Rect),
    pub offhand_swap_tabs: (egui::Rect, egui::Rect),
    pub flask_tray_rect: egui::Rect,
    pub flask_rects: [egui::Rect; 5],
    pub total_bounds: egui::Rect,
}

/// Computes pixel-accurate rectangles matching the authentic Path of Exile Inventory screen:
/// - Center column (`2u` wide): `Helm (2x2)` -> `BodyArmour (2x3)` -> `Belt (2x1)`
/// - Inner-left / Inner-right (`1u` wide): `Amulet` beside top of Body, `Ring` & `Ring2` mirrored below
/// - `Gloves (2x2)` right-aligned under `Ring`, bottom flush with `Belt`; `Boots (2x2)` left-aligned under `Ring2`, bottom flush with `Belt`
/// - `Weapon (2x4)` & `Offhand (2x4)` on the outer flanks with `I | II` swap tabs mounted directly above each
/// - Unified 5-Flask tray spanning cleanly from `Ring.left` to `Ring2.right` directly below `Belt`
pub(super) fn compute_poe_inventory_layout(
    origin: egui::Pos2,
    u: f32,
    weapon_set_two: bool,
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

    let weapon_id = if weapon_set_two { "Weapon2" } else { "Weapon" };
    let offhand_id = if weapon_set_two { "Offhand2" } else { "Offhand" };

    let total_bounds = egui::Rect::from_min_max(
        egui::pos2(weapon_rect.left(), y0.min(weapon_swap_tabs.0.top())),
        egui::pos2(offhand_rect.right(), flask_tray_rect.bottom()),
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

/// Computes authentic Path of Exile socket centers on the item's `u`-cell grid
/// in PoE's serpentine 2-column order (`0->1, 1v2, 2<-3, 3v4, 4->5`) or vertical
/// single-column order for 1-wide items (Wands, Daggers, Belts, Unset Rings).
fn compute_socket_centers(rect: egui::Rect, item: &CharacterItem, u: f32) -> (Vec<egui::Pos2>, f32) {
    let n = item.sockets.len().min(6);
    if n == 0 {
        return (Vec::new(), 0.0);
    }
    let single_col = item.w <= 1 || rect.width() < u * 1.45 || n == 1;
    let cols = if single_col { 1 } else { 2 };
    let rows = n.div_ceil(cols);

    // Authentic bold PoE socket size (~0.33u radius -> 0.66u diameter, fitting crisply on the `1u` grid)
    let max_r_w = (rect.width() / (cols as f32 * 2.0) - 3.0).max(7.0);
    let max_r_h = (rect.height() / (rows as f32 * 2.0) - 3.0).max(7.0);
    let radius = (u * 0.33).min(max_r_w).min(max_r_h).clamp(7.5, 24.0);

    let step_x = if cols == 2 {
        (rect.width() * 0.5).min(u * 0.94).max(radius * 2.0 + 6.0)
    } else {
        0.0
    };
    let step_y = if rows > 1 {
        ((rect.height() - radius * 2.0 - 8.0) / (rows as f32 - 1.0))
            .min(u * 0.96)
            .max(radius * 2.0 + 4.0)
    } else {
        0.0
    };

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

    (centers, radius)
}

/// Paints an ornate Path of Exile tapered brass/gold diamond-center link clasp
/// connecting two linked sockets (`socket ──◇── socket`).
fn paint_poe_link_clasp(painter: &egui::Painter, c0: egui::Pos2, c1: egui::Pos2, radius: f32) {
    let delta = c1 - c0;
    let dist = delta.length();
    if dist < 4.0 {
        return;
    }
    let dir = delta / dist;
    let perp = Vec2::new(-dir.y, dir.x);

    // Anchor link tips slightly onto the socket rims just like in-game PoE
    let inset = (radius * 0.62).min(dist * 0.34);
    let p0 = c0 + dir * inset;
    let p1 = c1 - dir * inset;
    let mid = egui::pos2((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5);

    let end_half = (radius * 0.16).clamp(2.2, 3.6);
    let mid_half = (radius * 0.36).clamp(5.0, 8.2);
    let hole_half = (mid_half * 0.44).clamp(2.0, 3.6);
    let hole_len = ((p1 - p0).length() * 0.24).clamp(3.0, 7.0);

    // 1. Dark drop shadow underneath the metallic link
    let sh_off = Vec2::new(0.8, 1.4);
    let outer_pts = vec![
        p0 + perp * end_half,
        mid + perp * mid_half,
        p1 + perp * end_half,
        p1 - perp * end_half,
        mid - perp * mid_half,
        p0 - perp * end_half,
    ];
    let shadow_pts: Vec<egui::Pos2> = outer_pts.iter().map(|&pt| pt + sh_off).collect();
    painter.add(egui::Shape::convex_polygon(
        shadow_pts,
        Color32::from_rgba_unmultiplied(0, 0, 0, 195),
        Stroke::NONE,
    ));

    // 2. Dark bronze outline + warm antique gold metallic body
    painter.add(egui::Shape::convex_polygon(
        outer_pts,
        Color32::from_rgb(214, 178, 108),
        Stroke::new(1.1_f32, Color32::from_rgb(36, 26, 14)),
    ));

    // 3. Upper specular gold highlight ridge
    painter.line_segment(
        [p0 + perp * (end_half * 0.3), mid + perp * (mid_half * 0.60)],
        Stroke::new(1.2_f32, Color32::from_rgb(252, 232, 176)),
    );
    painter.line_segment(
        [mid + perp * (mid_half * 0.60), p1 + perp * (end_half * 0.3)],
        Stroke::new(1.2_f32, Color32::from_rgb(252, 232, 176)),
    );

    // 4. Etched dark central diamond cutout (PoE's iconic link medallion)
    let hole_pts = vec![
        mid - dir * hole_len,
        mid + perp * hole_half,
        mid + dir * hole_len,
        mid - perp * hole_half,
    ];
    painter.add(egui::Shape::convex_polygon(
        hole_pts,
        Color32::from_rgb(18, 15, 11),
        Stroke::new(0.8_f32, Color32::from_rgb(122, 94, 48)),
    ));
}

/// Paints a single authentic sculpted metallic Path of Exile socket bezel + faceted gem crystal
/// when occupied (teardrop/diamond cut for Active Skill Gems, circular faceted medallion for Supports).
fn paint_poe_socket(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    sock: &ItemSocket,
    gem: Option<&CharacterItem>,
    hovered: bool,
) {
    let (rim_mid, rim_hi, gem_core) = socket_palette(&sock.colour);
    let inner_r = (radius * 0.60).max(4.0);

    // 1. Soft dark drop shadow behind socket
    painter.circle_filled(
        center + Vec2::new(1.0, 1.8),
        radius + 2.2,
        Color32::from_rgba_unmultiplied(0, 0, 0, 185),
    );

    // 2. Hover highlight halo when inspecting a specific socketed gem
    if hovered && gem.is_some() {
        painter.circle_stroke(
            center,
            radius + 2.5,
            Stroke::new(1.8_f32, Color32::from_rgb(244, 206, 124)),
        );
    }

    // 3. Outer dark steel rim
    painter.circle_filled(center, radius + 1.0, Color32::from_rgb(18, 16, 14));

    // 4. Sculpted metallic socket ring (outer colour band + 3D top-left highlight & lower-right shade arcs)
    painter.circle_filled(center, radius, rim_mid);
    let bevel_r = (radius - 1.5).max(inner_r + 1.0);
    let hi_pts: Vec<egui::Pos2> = (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            let ang = (-160.0_f32 + 130.0 * t).to_radians();
            center + Vec2::new(ang.cos() * bevel_r, ang.sin() * bevel_r)
        })
        .collect();
    painter.add(egui::Shape::line(
        hi_pts,
        Stroke::new(
            (radius * 0.16).clamp(1.3, 2.8),
            Color32::from_rgba_unmultiplied(rim_hi.r(), rim_hi.g(), rim_hi.b(), 195),
        ),
    ));
    let sh_pts: Vec<egui::Pos2> = (0..=10)
        .map(|i| {
            let t = i as f32 / 10.0;
            let ang = (20.0_f32 + 130.0 * t).to_radians();
            center + Vec2::new(ang.cos() * bevel_r, ang.sin() * bevel_r)
        })
        .collect();
    painter.add(egui::Shape::line(
        sh_pts,
        Stroke::new(
            (radius * 0.16).clamp(1.3, 2.8),
            Color32::from_rgba_unmultiplied(0, 0, 0, 105),
        ),
    ));
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.1_f32, Color32::from_rgb(22, 20, 18)),
    );

    // 5. Four antique-gold cardinal clasp prongs (N/E/S/W) around the bezel
    let prong_len = (radius * 0.21).clamp(2.0, 4.4);
    let prong_col = Color32::from_rgb(212, 180, 114);
    for dir in [
        Vec2::new(0.0, -1.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(-1.0, 0.0),
    ] {
        let a = center + dir * (inner_r + 0.6);
        let b = center + dir * (inner_r + prong_len + 0.9);
        painter.line_segment([a, b], Stroke::new(1.6_f32, prong_col));
    }

    // 6. Recessed dark socket cavity framed by a thin antique-gold inner bezel collar
    painter.circle_filled(center, inner_r, Color32::from_rgb(8, 9, 12));
    painter.circle_stroke(
        center,
        inner_r + 0.6,
        Stroke::new(1.2_f32, Color32::from_rgb(190, 158, 98)),
    );
    painter.circle_stroke(
        center,
        inner_r - 0.3,
        Stroke::new(0.9_f32, Color32::from_rgb(28, 24, 18)),
    );

    // 7. Occupied Gem / Abyssal Jewel crystal inside the socket cavity
    if let Some(g) = gem {
        // Inside White sockets, colour the gem crystal by its dominant Str/Dex/Int attribute
        let (gem_core, gem_hi) = if sock.colour.eq_ignore_ascii_case("W") {
            let req_str = g.tooltip.requirements.join(" ");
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
            let inferred = if s == 0 && d == 0 && i == 0 {
                "W"
            } else if s >= d && s >= i {
                "R"
            } else if d >= s && d >= i {
                "G"
            } else {
                "B"
            };
            let (_, hi, core) = socket_palette(inferred);
            (core, hi)
        } else {
            (gem_core, rim_hi)
        };
        let gem_r = (inner_r * 0.86).max(3.5);
        // Subtle inner glow
        painter.circle_filled(
            center,
            gem_r + 1.0,
            Color32::from_rgba_unmultiplied(gem_core.r(), gem_core.g(), gem_core.b(), 70),
        );

        if g.is_abyss_jewel {
            // Hexagonal Abyssal eye jewel
            let pts: Vec<egui::Pos2> = (0..6)
                .map(|i| {
                    let ang = std::f32::consts::FRAC_PI_3 * i as f32 - std::f32::consts::FRAC_PI_2;
                    center + Vec2::new(ang.cos() * gem_r, ang.sin() * gem_r)
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(
                pts,
                Color32::from_rgb(56, 172, 146),
                Stroke::new(1.0_f32, Color32::from_rgb(176, 232, 212)),
            ));
        } else if g.is_support {
            // Classic PoE Support Gem: crisp round faceted medallion gem
            painter.circle_filled(center, gem_r * 0.90, gem_core);
            painter.circle_stroke(
                center,
                gem_r * 0.90,
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 135)),
            );
            painter.circle_filled(
                center,
                gem_r * 0.50,
                Color32::from_rgba_unmultiplied(gem_hi.r(), gem_hi.g(), gem_hi.b(), 195),
            );
        } else {
            // Classic PoE Active Skill Gem: vertical faceted teardrop / marquise crystal
            let pts = vec![
                center + Vec2::new(0.0, -gem_r * 1.04),
                center + Vec2::new(gem_r * 0.72, -gem_r * 0.16),
                center + Vec2::new(gem_r * 0.58, gem_r * 0.62),
                center + Vec2::new(0.0, gem_r * 0.96),
                center + Vec2::new(-gem_r * 0.58, gem_r * 0.62),
                center + Vec2::new(-gem_r * 0.72, -gem_r * 0.16),
            ];
            painter.add(egui::Shape::convex_polygon(
                pts,
                gem_core,
                Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 120)),
            ));
            // Inner bright facet highlight
            let inner_pts = vec![
                center + Vec2::new(0.0, -gem_r * 0.62),
                center + Vec2::new(gem_r * 0.36, 0.0),
                center + Vec2::new(0.0, gem_r * 0.48),
                center + Vec2::new(-gem_r * 0.36, 0.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                inner_pts,
                Color32::from_rgba_unmultiplied(gem_hi.r(), gem_hi.g(), gem_hi.b(), 190),
                Stroke::NONE,
            ));
        }

        // Crisp upper-left specular crystal glint
        painter.circle_filled(
            center + Vec2::new(-gem_r * 0.26, -gem_r * 0.30),
            (gem_r * 0.22).clamp(1.2, 2.8),
            Color32::from_rgba_unmultiplied(255, 255, 255, 225),
        );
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
            self.handle.send(TrackerCommand::FetchCharacterGear);
        }

        if state.character_gear_loading {
            ui.ctx().request_repaint();
        }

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

                        if let Some(ref warn) = state.character_gear_error {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(warn)
                                    .font(FontId::proportional(10.5))
                                    .color(ACCENT_AMBER),
                            );
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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

                            if let Some(ref snap) = state.character_gear {
                                ui.add_space(8.0);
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
                        "Fetching equipped gear and flasks for {} from pathofexile.com.",
                        state.config.character_name
                    ),
                    false,
                );
            } else {
                let err_msg = state
                    .character_gear_error
                    .as_deref()
                    .unwrap_or("Click Sync Character to load equipped gear and flasks.");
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
        //    Left = intentionally clean empty space (reserved for future character stats / valuation)
        //    Right = Spiritually authentic Path of Exile Inventory card (exact gear & flask geometry + sculpted sockets)
        let col_gap = 16.0_f32;
        let inv_card_w = (avail_w * 0.56).clamp(620.0, 760.0).min(avail_w);
        let left_space_w = (avail_w - inv_card_w - col_gap).max(0.0);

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

                // --- RIGHT SIDE: Authentic Path of Exile Inventory Card ---
                ui.allocate_ui_with_layout(
                    Vec2::new(inv_card_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(15, 18, 23))
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                let inner_w = (inv_card_w - 34.0).max(520.0);
                                let inner_h = (body_h - 26.0).max(260.0);
                                ui.set_min_size(Vec2::new(inner_w, inner_h));
                                ui.set_max_size(Vec2::new(inner_w, inner_h));

                                // Subtle centered ornate title bar matching PoE's INVENTORY header
                                let title_h = 26.0_f32;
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
                                // Tapered horizontal gold rule flanking the INVENTORY plaque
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

                                // Compute responsive unit cell `u` so the entire PoE Inventory
                                // (10 gear slots + `I | II` tabs + unified 5-Flask tray) fits cleanly with zero overflow!
                                let canvas_h = (inner_h - title_h - 8.0).max(220.0);
                                let (canvas_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, canvas_h),
                                    egui::Sense::hover(),
                                );

                                // Width formula: `8u + 2*(0.36u) + 2*(0.40u) = 9.52u`
                                // Height formula: `top swap tabs (~0.25u) + 6u + 3.25g + 1.78u + 8px ≈ 8.58u + 8px`
                                let u_w = (canvas_rect.width() - 16.0) / 9.56;
                                let u_h = (canvas_rect.height() - 18.0) / 8.65;
                                let u = u_w.min(u_h).clamp(42.0, 74.0).floor();

                                // Measure exact bounds at (0, 0) and center cleanly inside `canvas_rect`
                                let probe = compute_poe_inventory_layout(
                                    egui::Pos2::ZERO,
                                    u,
                                    self.char_ui.weapon_set_two,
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
                                );

                                // Subtle dark recessed stone-slate atmosphere behind the paper-doll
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

                                // Paint all 10 authentic PoE paper-doll gear slots + sculpted sockets + gems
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

        // 3. Crisp floating authentic Path of Exile hover tooltip (positioned cleanly to the left
        //    of the hovered slot/gem into the open left area so it never blocks adjacent slots!)
        if let Some((item_ref, anchor_rect)) = hovered_tooltip {
            if let Some((item, _slot_lbl)) = resolve_char_item(snap, &item_ref) {
                self.render_character_floating_tooltip(ui.ctx(), item, anchor_rect);
            }
        }
    }

    /// Paints a single authentic double-framed PoE equipment slot with item artwork,
    /// subtle rarity/corrupted atmospheric backing, sculpted sockets, faceted gem crystals,
    /// and ornate gold diamond link clasps. Returns hovered `(CharItemRef, anchor_rect)`
    /// prioritizing individual occupied sockets over the parent gear slot.
    fn paint_poe_gear_slot(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        slot_id: &str,
        item: Option<&CharacterItem>,
        ghost_item: Option<&CharacterItem>,
        u: f32,
    ) -> Option<(CharItemRef, egui::Rect)> {
        let resp = ui.interact(
            rect,
            ui.id().with("poe_gear_slot").with(slot_id),
            egui::Sense::hover(),
        );
        let slot_hovered = resp.hovered();
        let ptr_pos = ui.ctx().input(|i| i.pointer.hover_pos());

        // Compute socket positions up front so we can check socket-level hover BEFORE painting
        let (sock_centers, sock_r) = item
            .map(|it| compute_socket_centers(rect, it, u))
            .unwrap_or_default();

        let mut hovered_socket_idx: Option<usize> = None;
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

            // Paint sculpted PoE sockets first, then ornate gold diamond link clasps ON TOP
            // (matching real Path of Exile where brass link bars clasp over the socket rims!)
            if !sock_centers.is_empty() {
                for (idx, center) in sock_centers.iter().enumerate() {
                    let sock = &it.sockets[idx];
                    let gem = it
                        .socketed_items
                        .iter()
                        .find(|s| s.socket_index == Some(idx as u8));
                    paint_poe_socket(
                        p,
                        *center,
                        sock_r,
                        sock,
                        gem,
                        hovered_socket_idx == Some(idx),
                    );
                }
                for i in 0..sock_centers.len().saturating_sub(1) {
                    if it.sockets[i].group == it.sockets[i + 1].group {
                        paint_poe_link_clasp(p, sock_centers[i], sock_centers[i + 1], sock_r);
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

    fn render_character_floating_tooltip(
        &mut self,
        ctx: &egui::Context,
        item: &CharacterItem,
        anchor_rect: egui::Rect,
    ) {
        let screen = ctx.screen_rect();
        let plate_w = 356.0_f32.min((screen.width() - 28.0).max(240.0));
        let est_h = self
            .char_ui
            .hover_tooltip_size
            .y
            .clamp(120.0, screen.height() - 24.0);

        // Prefer opening cleanly to the LEFT of the hovered item (into the clean open left side!)
        let mut x = anchor_rect.left() - plate_w - 14.0;
        if x < screen.left() + 12.0 {
            x = (anchor_rect.right() + 14.0).min(screen.right() - plate_w - 12.0);
        }
        let max_y = (screen.bottom() - est_h - 12.0).max(screen.top() + 12.0);
        let y = (anchor_rect.center().y - est_h * 0.5).clamp(screen.top() + 12.0, max_y);

        let area_resp = egui::Area::new(egui::Id::new("char_gear_hover_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x.round(), y.round()))
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);
                self.render_character_item_tooltip_plate(ui, item, plate_w);
            });
        let measured = area_resp.response.rect.size();
        if measured.x > 60.0 && measured.y > 40.0 {
            self.char_ui.hover_tooltip_size = measured;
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
    /// flask, or socketed gem (zero pricing footer).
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
    fn poe_inventory_slot_rects_never_overlap_and_preserve_mirror_symmetry() {
        for set_two in [false, true] {
            for u in [46.0_f32, 60.0, 72.0] {
                let origin = egui::pos2(80.0, 60.0);
                let layout = compute_poe_inventory_layout(origin, u, set_two);
                assert_eq!(layout.slots.len(), 10);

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
                // 1) Gloves, Belt, and Boots share the exact same bottom edge
                let gloves = layout.slots.iter().find(|(k, _)| *k == "Gloves").unwrap().1;
                let belt = layout.slots.iter().find(|(k, _)| *k == "Belt").unwrap().1;
                let boots = layout.slots.iter().find(|(k, _)| *k == "Boots").unwrap().1;
                assert!((gloves.bottom() - belt.bottom()).abs() < 0.01);
                assert!((boots.bottom() - belt.bottom()).abs() < 0.01);

                // 2) Left Ring right edge aligns flush with Gloves right edge; Right Ring & Amulet left edge align flush with Boots left edge
                let ring_l = layout.slots.iter().find(|(k, _)| *k == "Ring").unwrap().1;
                let ring_r = layout.slots.iter().find(|(k, _)| *k == "Ring2").unwrap().1;
                let amulet = layout.slots.iter().find(|(k, _)| *k == "Amulet").unwrap().1;
                assert!((ring_l.right() - gloves.right()).abs() < 0.01);
                assert!((ring_r.left() - boots.left()).abs() < 0.01);
                assert!((amulet.left() - boots.left()).abs() < 0.01);

                // 3) Unified 5-Flask tray aligns horizontally from Left Ring left edge to Right Ring right edge
                assert!((layout.flask_tray_rect.left() - ring_l.left()).abs() < 0.01);
                assert!((layout.flask_tray_rect.right() - ring_r.right()).abs() < 0.01);
            }
        }
    }

    #[test]
    fn character_tab_populated_renders_inventory_sockets_and_floating_tooltips_with_zero_overflow() {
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
            assert!(joined.contains("INVENTORY"), "Missing INVENTORY plaque");
            assert!(
                !joined.contains("ITEM INSPECTOR") && !joined.contains("EQUIPPED SKILL GEMS"),
                "Docked tooltip & gems cards should be removed for now"
            );
        }

        // Verify floating hover tooltip renders cleanly for both an equipped item and a socketed gem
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

        let anchor = egui::Rect::from_min_size(egui::pos2(900.0, 260.0), Vec2::new(120.0, 180.0));
        app.char_ui.test_hover_override = Some((CharItemRef::Slot("BodyArmour".to_string()), anchor));
        let mut tip_txt = String::new();
        for _ in 0..2 {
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
            tip_txt.clear();
            for cs in &out.shapes {
                collect_shape_text(&cs.shape, &mut tip_txt);
            }
        }
        assert!(tip_txt.contains("Bramble Shroud"), "BodyArmour floating tooltip missing");
        assert!(tip_txt.contains("Vaal Regalia"), "BodyArmour base type missing in floating tooltip");
        assert!(tip_txt.contains("Sockets: 6 (6-Link)"), "Sockets summary missing");
        assert!(
            !tip_txt.contains("Unit ") && !tip_txt.contains("Total ("),
            "Floating tooltip must have zero pricing lines"
        );

        // Verify socketed gem floating tooltip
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
    }
}
