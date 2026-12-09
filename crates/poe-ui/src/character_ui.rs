use super::*;
use crate::poe_api::{CharacterGearSnapshot, CharacterItem, ItemSocket};

/// Stable identifier for any hoverable/inspectable item on the Character tab
/// (equipped slot, flask, passive-tree jewel, individual socketed gem / Abyssal Jewel, or Viscera).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CharItemRef {
    Slot(String),
    Flask(u16),
    PassiveJewel(usize),
    Socketed { slot: String, index: usize },
    Viscera(usize),
}

/// Current PoE 1 league borrowed-power sub-tab configuration inside the Character Estimates card.
/// At league end, swap these constants (or set `LEAGUE_MECHANIC_TAB_ENABLED = false`) to rename,
/// hide, or replace the 3rd sub-tab cleanly without rewriting panel layout logic.
pub(super) const LEAGUE_MECHANIC_TAB_ENABLED: bool = true;
pub(super) const LEAGUE_MECHANIC_TAB_NAME: &str = "Viscera";
pub(super) const LEAGUE_MECHANIC_HEADER_TITLE: &str = "VISCERA ESTIMATES";
pub(super) const LEAGUE_MECHANIC_ESTIMATE_BTN: &str = "Estimate Viscera";

/// Maximum number of passive-tree jewel slots placed on a single centered row
/// beneath the 5-Flask tray (`10 * 0.86u + 9 * 0.09u = 9.41u <= 9.52u` inventory width).
pub(super) const JEWELS_PER_ROW: usize = 10;

fn truncate_chars_ellipsis(s: &str, max_chars: usize, keep_chars: usize, suffix: &str) -> String {
    if s.chars().count() > max_chars {
        let prefix: String = s.chars().take(keep_chars).collect();
        format!("{prefix}{suffix}")
    } else {
        s.to_string()
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CharacterEstimatesTab {
    #[default]
    Gear,
    Gems,
    Viscera,
}

#[derive(Debug, Clone, Default)]
pub(super) struct CharacterTabUiState {
    pub weapon_set_two: bool,
    /// Active sub-tab in the left estimates panel (`Gear` vs `Gems` vs `Viscera`).
    pub estimates_tab: CharacterEstimatesTab,
    /// Tracks which character name we already auto-requested once so failed syncs don't loop.
    pub auto_requested_char: Option<String>,
    /// Tracks which hovered item `hover_tooltip_size` was measured for so switching between
    /// short and tall items never uses a stale height estimate.
    pub hover_tooltip_key: Option<CharItemRef>,
    /// Last measured floating tooltip unclipped size for vertical confinement without flicker.
    pub hover_tooltip_size: Vec2,
    /// Active font scale converged for the currently hovered tooltip (`0.62..=1.0`).
    pub hover_tooltip_scale: f32,
    /// Active dynamic width converged for the currently hovered tooltip (`436..=760`).
    pub hover_tooltip_width: f32,
    /// Currently expanded item row (`item_id`) inside the left `GEAR ESTIMATES` panel.
    pub expanded_estimate_id: Option<String>,
    /// Tracks which pending gear upgrade `item_id` the prompt input currently belongs to.
    pub upgrade_prompt_item_id: Option<String>,
    /// Draft purchase amount typed in the pending gear upgrade prompt.
    pub upgrade_cost_input: String,
    /// Currency toggle for the pending upgrade prompt (`false` = Divine, `true` = Chaos).
    pub upgrade_cost_is_chaos: bool,
    /// Optional item ID currently editing its cost basis inline inside the expanded drawer.
    pub editing_cost_item_id: Option<String>,
    /// Draft numeric amount typed in the inline expanded-drawer cost editor.
    pub editing_cost_input: String,
    /// Currency toggle for the inline cost editor (`false` = Divine, `true` = Chaos).
    pub editing_cost_is_chaos: bool,
    /// Unified search / PoB link / paste input inside the Character `Viscera` sub-tab.
    pub viscera_input: String,
    /// True while the searchable Viscera dropdown is open below `viscera_input`.
    pub viscera_dropdown_open: bool,
    /// Immediate local validation notice inside the `Viscera` sub-tab (`(message, is_error)`).
    pub viscera_local_notice: Option<(String, bool)>,
    /// Cached socketed gem bonus breakdown keyed by `(snap_ptr, equipped_len, host_id, gem_id, weapon_set_two)`
    /// so hovering a socketed gem doesn't re-scan the entire character at 144 FPS.
    gem_bonus_cache_key: Option<(usize, usize, String, String, bool)>,
    gem_bonus_cache_val: Option<crate::poe_api::GemBonusBreakdown>,
    /// Cached Viscera search dropdown results keyed by `(prices_gen, trimmed_query)`.
    viscera_search_stamp: Option<(u64, String)>,
    viscera_search_cache: Vec<crate::viscera::VisceraCatalogMatch>,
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

/// Computes an authentic in-game Path of Exile dynamic tooltip width: standard items stay compact
/// (`436px`), while tall items or gems with long skill descriptions (e.g. `Cold Snap of Power` /
/// `Inspiration Support`) expand horizontally up to `740px` so text wraps onto fewer vertical lines.
fn compute_preferred_tooltip_width(
    item: &CharacterItem,
    gem_bonuses: Option<&crate::poe_api::GemBonusBreakdown>,
    max_avail_w: f32,
) -> f32 {
    let tt = &item.tooltip;
    let mut max_chars = item.name.chars().count().max(item.type_line.chars().count());
    let mut inspect_len = |s: &str| {
        max_chars = max_chars.max(s.chars().count());
    };
    for p in &tt.properties {
        inspect_len(p);
    }
    for r in &tt.requirements {
        inspect_len(r);
    }
    inspect_len(&tt.sec_descr_text);
    for m in tt
        .enchant_mods
        .iter()
        .chain(tt.implicit_mods.iter())
        .chain(tt.fractured_mods.iter())
        .chain(tt.explicit_mods.iter())
        .chain(tt.crafted_mods.iter())
        .chain(tt.veiled_mods.iter())
        .chain(tt.crucible_mods.iter())
        .chain(tt.hybrid_properties.iter())
        .chain(tt.hybrid_explicit_mods.iter())
        .chain(tt.flavour_text.iter())
    {
        inspect_len(m);
    }
    inspect_len(&tt.hybrid_sec_descr);
    inspect_len(&tt.descr_text);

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
    let logical_lines = tt.styled_properties.len().max(tt.properties.len())
        + bonus_lines
        + tt.styled_requirements.len().max(tt.requirements.len())
        + tt.enchant_mods.len()
        + tt.implicit_mods.len()
        + tt.fractured_mods.len()
        + tt.explicit_mods.len()
        + tt.crafted_mods.len()
        + tt.veiled_mods.len()
        + tt.crucible_mods.len()
        + tt.styled_hybrid_properties.len().max(tt.hybrid_properties.len())
        + tt.hybrid_explicit_mods.len()
        + tt.flavour_text.len()
        + usize::from(!tt.sec_descr_text.is_empty()) * 2
        + usize::from(!tt.hybrid_sec_descr.is_empty()) * 3
        + usize::from(!tt.descr_text.is_empty()) * 2;

    let tall_extra = ((logical_lines as f32 - 14.0).max(0.0) * 14.0).min(240.0);
    let wide_line_extra = ((max_chars as f32 - 54.0).max(0.0) * 2.8).min(220.0);
    let hybrid_floor = if !tt.hybrid_title.is_empty() && logical_lines >= 20 {
        660.0_f32
    } else {
        436.0_f32
    };
    let desired = (436.0 + tall_extra.max(wide_line_extra)).max(hybrid_floor);
    desired.clamp(280.0, max_avail_w.clamp(280.0, 740.0))
}

/// Fast pre-layout height estimate used on the first frame of hovering a new item so
/// tooltips never jump vertically on frame 2. Accounts for line wrapping at `plate_w`.
fn estimate_tooltip_height(
    item: &CharacterItem,
    gem_bonuses: Option<&crate::poe_api::GemBonusBreakdown>,
    plate_w: f32,
    scale: f32,
) -> f32 {
    let tt = &item.tooltip;
    let has_sub = tt.display_title_override.is_empty() && !item.subtitle_line().is_empty();
    let header_h = if has_sub { 58.0 } else { 40.0 };
    let chars_per_line = (((plate_w - 36.0) / (7.8 * scale.max(0.55))).floor() as usize).max(24);
    let wrap_lines = |s: &str| -> usize {
        if s.is_empty() {
            0
        } else {
            s.chars().count().div_ceil(chars_per_line).max(1)
        }
    };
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
    let mut wrapped_count = tt.styled_properties.len().max(tt.properties.len())
        + bonus_lines
        + tt.styled_requirements.len().max(tt.requirements.len())
        + usize::from(item.ilvl > 0 && !matches!(item.effective_item_class(), 4..=6))
        + wrap_lines(&tt.sec_descr_text)
        + wrap_lines(&tt.hybrid_sec_descr)
        + wrap_lines(&tt.descr_text)
        + usize::from(!tt.hybrid_title.is_empty())
        + tt.styled_hybrid_properties.len().max(tt.hybrid_properties.len())
        + usize::from(!item.sockets.is_empty())
        + usize::from(item.corrupted || item.twice_corrupted || !item.identified);
    for m in tt
        .enchant_mods
        .iter()
        .chain(tt.implicit_mods.iter())
        .chain(tt.fractured_mods.iter())
        .chain(tt.explicit_mods.iter())
        .chain(tt.crafted_mods.iter())
        .chain(tt.veiled_mods.iter())
        .chain(tt.crucible_mods.iter())
        .chain(tt.hybrid_explicit_mods.iter())
        .chain(tt.flavour_text.iter())
    {
        wrapped_count += wrap_lines(m);
    }
    let sep_count = 3
        + usize::from(!tt.sec_descr_text.is_empty())
        + usize::from(!tt.hybrid_title.is_empty()) * 3
        + usize::from(!tt.flavour_text.is_empty())
        + usize::from(!tt.descr_text.is_empty());
    let sep_each = if scale < 0.94 { 11.5 } else { 15.0 };
    (header_h + 22.0 + wrapped_count as f32 * 19.5 + sep_count as f32 * sep_each) * scale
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
        "Ring3" => "Unseen Ring",
        "Trinket" => "Trinket",
        "Flask" => "Flask",
        "VisceraHead" => "Viscera Head",
        "VisceraBody" => "Viscera Body",
        "VisceraArm" => "Viscera Arm",
        "VisceraLeg" => "Viscera Leg",
        "Viscera" => "Viscera",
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
    /// Optional 3rd Ring slot (`Ring3`) unlocked by `The Unseen Hand` (Nameless Bloodline Ascendancy),
    /// rendered directly above Left Ring (`Ring`) as the exact horizontal mirror of `Amulet`.
    pub ring3_rect: Option<egui::Rect>,
    /// Optional Heist Thieves' Trinket slot (`Trinket`), rendered directly left of the 5-Flask tray
    /// when a Trinket is equipped on the character.
    pub trinket_rect: Option<egui::Rect>,
    pub weapon_swap_tabs: (egui::Rect, egui::Rect),
    pub offhand_swap_tabs: (egui::Rect, egui::Rect),
    pub flask_tray_rect: egui::Rect,
    pub flask_rects: [egui::Rect; 5],
    /// Centered `0.86u x 0.86u` passive-tree jewel slot rects growing symmetrically outward from `cx`
    /// (1 row for `0..=10` jewels, balanced multi-row wrapping when >10 are equipped).
    pub jewel_rects: Vec<egui::Rect>,
    #[cfg(test)]
    pub jewel_row_count: usize,
    pub jewel_divider_y: f32,
    pub total_bounds: egui::Rect,
}

/// Computes pixel-accurate rectangles matching the authentic Path of Exile Inventory screen:
/// - Center column (`2u` wide): `Helm (2x2)` -> `BodyArmour (2x3)` -> `Belt (2x1)`
/// - Inner-left / Inner-right (`1u` wide): `Amulet` beside top of Body, optional `Ring3` (`The Unseen Hand`)
///   mirrored opposite `Amulet` above `Ring`, and `Ring` & `Ring2` mirrored below
/// - `Gloves (2x2)` right-aligned under `Ring`, bottom flush with `Belt`; `Boots (2x2)` left-aligned under `Ring2`, bottom flush with `Belt`
/// - `Weapon (2x4)` & `Offhand (2x4)` on the outer flanks with `I | II` swap tabs mounted flush above each
/// - Unified 5-Flask tray spanning cleanly from `Ring.left` to `Ring2.right` directly below `Belt`,
///   with optional Heist `Trinket (1x1)` beside its left flank when equipped
/// - Dynamic centered Passive Tree Jewel rows directly beneath the 5-Flask tray (1 row default, adding 2nd/3rd rows as needed)
pub(super) fn compute_poe_inventory_layout(
    origin: egui::Pos2,
    u: f32,
    weapon_set_two: bool,
    jewel_count: usize,
    show_ring3: bool,
    show_trinket: bool,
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
    // Optional 3rd Ring (`Ring3` — The Unseen Hand Bloodline Ascendancy): exact horizontal mirror of Amulet!
    let ring3_rect = show_ring3.then(|| {
        egui::Rect::from_min_size(
            egui::pos2(ring_l_rect.left(), amulet_rect.top()),
            Vec2::new(u, u),
        )
    });

    // Weapon (far left, 2u x 4u, bottom strictly `g` above Gloves top; `I | II` tabs mounted flush on top!)
    let weapon_right = ring_l_rect.left() - g_weap;
    let weapon_x = weapon_right - 2.0 * u;
    let tab_h = (u * 0.34).round().clamp(18.0, 38.0);
    let weapon_y = gloves_rect.top() - g - 4.0 * u;
    let weapon_rect =
        egui::Rect::from_min_size(egui::pos2(weapon_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));

    // Offhand (far right, exact mirror of Weapon)
    let offhand_x = ring_r_rect.right() + g_weap;
    let offhand_rect =
        egui::Rect::from_min_size(egui::pos2(offhand_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));

    // `I | II` swap tab pairs mounted flush on top of Weapon and Offhand slots
    let pair_tab_w = (u * 0.44).round().clamp(22.0, 52.0);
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

    // Optional Heist Thieves' Trinket slot (`1u x 1u`) directly left of the 5-Flask tray, centered vertically
    // with the flasks (matching in-game PoE Inventory bottom-left placement).
    let trinket_rect = show_trinket.then(|| {
        let trinket_x = (flask_tray_rect.left() - g_weap - u)
            .round()
            .max(weapon_rect.left());
        let trinket_y = (flask_tray_rect.center().y - u * 0.5).round();
        egui::Rect::from_min_size(egui::pos2(trinket_x, trinket_y), Vec2::new(u, u))
    });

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
        ring3_rect,
        trinket_rect,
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
        CharItemRef::Viscera(idx) => snap
            .viscera
            .get(*idx)
            .map(|i| (i, slot_display_label(&i.inventory_id).to_string())),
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
    let socket_size = (cell_step * (35.0 / 47.4645)).clamp(15.0, 96.0);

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
        let avail_w = ui.available_width().floor().max(320.0);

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
        let body_h = (ui.max_rect().bottom() - ui.cursor().top()).floor().max(260.0);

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
        // Margin::symmetric(16, 12) = 32px W / 24px H + 1px stroke on each side = 34px W / 26px H chrome.
        let frame_pad_w = 34.0_f32;
        let frame_pad_h = 26.0_f32;
        // Scale both cards cleanly up to fullscreen (1080p / 1440p / 4K / ultrawide) with zero bottom dead space:
        // - Both GEAR ESTIMATES and INVENTORY cards always fill the full `body_h` vertical workspace.
        // - INVENTORY scales `u` dynamically with screen size while keeping >= ~48% width for GEAR ESTIMATES.
        let max_inv_card_w = (avail_w * 0.52)
            .max(580.0)
            .min((avail_w - col_gap - 360.0).max(500.0))
            .min(avail_w);
        let inv_card_h = body_h.round();
        let inner_h = (inv_card_h - frame_pad_h).max(180.0).round();
        let max_canvas_w = (max_inv_card_w - frame_pad_w).max(460.0);

        let show_ring3 = snap.has_third_ring_visible();
        let show_trinket = snap.has_trinket_equipped();

        // Width units: `8u + 2*(0.36u) + 2*(0.40u) = 9.52u`
        // Height units: top swap tabs + 6u gear + 3.25g + 1.78u flasks + 0.32u jewel gap + jewel_rows * 0.95u
        let h_units = 8.65 + 0.32 + jewel_rows as f32 * 0.95;
        let u_w = (max_canvas_w - 20.0) / 9.56;
        let u_h = (inner_h - 54.0) / h_units;
        let mut u = u_w.min(u_h).clamp(36.0, 128.0).floor();

        let mut scale_k = (u / 64.0).clamp(1.0, 1.32);
        let mut title_h = (26.0 * scale_k).round();
        let mut canvas_h = (inner_h - title_h - 6.0).max(140.0).round();
        let mut probe = compute_poe_inventory_layout(
            egui::Pos2::ZERO,
            u,
            self.char_ui.weapon_set_two,
            jewel_count,
            show_ring3,
            show_trinket,
        );
        while u > 36.0
            && (probe.total_bounds.width() + 20.0 > max_canvas_w
                || probe.total_bounds.height() + 16.0 > canvas_h)
        {
            u -= 1.0;
            scale_k = (u / 64.0).clamp(1.0, 1.32);
            title_h = (26.0 * scale_k).round();
            canvas_h = (inner_h - title_h - 6.0).max(140.0).round();
            probe = compute_poe_inventory_layout(
                egui::Pos2::ZERO,
                u,
                self.char_ui.weapon_set_two,
                jewel_count,
                show_ring3,
                show_trinket,
            );
        }

        // Frame width wraps snugly around the scaled PoE inventory while height fills `body_h` cleanly
        let min_canvas_w = 480.0_f32.min(max_canvas_w);
        let inner_w = (probe.total_bounds.width() + 26.0)
            .clamp(min_canvas_w, max_canvas_w)
            .round();
        let inv_card_w = (inner_w + frame_pad_w).min(avail_w).round();
        let left_space_w = (avail_w - inv_card_w - col_gap).floor().max(0.0);

        let mut hovered_tooltip: Option<(CharItemRef, egui::Rect)> = None;

        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, body_h),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = col_gap;

                // --- LEFT SIDE: Unique Gear Valuation Panel (poe.ninja baselines + live Trade API estimates) ---
                if left_space_w >= 260.0 {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_space_w, body_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_min_width(left_space_w);
                            ui.set_max_width(left_space_w);
                            self.render_unique_estimates_card(
                                ui,
                                state,
                                snap,
                                left_space_w,
                                inner_h,
                                &mut hovered_tooltip,
                            );
                        },
                    );
                } else if left_space_w > 1.0 {
                    ui.allocate_exact_size(Vec2::new(left_space_w, body_h), egui::Sense::hover());
                }

                // --- RIGHT SIDE: Authentic Path of Exile Inventory Card (auto-scales up to fullscreen) ---
                ui.allocate_ui_with_layout(
                    Vec2::new(inv_card_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_min_width(inv_card_w);
                        ui.set_max_width(inv_card_w);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(15, 18, 23))
                            .corner_radius(CornerRadius::same(6))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.set_min_size(Vec2::new(inner_w, inner_h));
                                ui.set_max_size(Vec2::new(inner_w, inner_h));

                                // Subtle centered ornate title bar matching PoE's INVENTORY header
                                let (title_r, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, title_h),
                                    egui::Sense::hover(),
                                );
                                let tp = ui.painter();
                                let plaque_w = (188.0 * scale_k).min(inner_w * 0.5);
                                let plaque_h = (24.0 * scale_k).round();
                                let plaque = egui::Rect::from_center_size(
                                    title_r.center(),
                                    Vec2::new(plaque_w, plaque_h),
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
                                    Self::font_poe_smallcaps((14.0 * scale_k).clamp(14.0, 18.0)),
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
                                    show_ring3,
                                    show_trinket,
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
                                            Self::font_poe_bold((trect.height() * 0.54).clamp(11.5, 16.0)),
                                            text_col,
                                        );
                                        if resp.clicked() && self.char_ui.weapon_set_two != is_two {
                                            self.char_ui.weapon_set_two = is_two;
                                            self.handle.send(
                                                TrackerCommand::SyncCharacterUniqueBaselines {
                                                    weapon_set_two: is_two,
                                                },
                                            );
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

                                // Paint all 10 authentic PoE paper-doll gear slots + optional Ring3 (`The Unseen Hand`)
                                // & Heist `Trinket` slot + official GGG socket/gem/link sprites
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
                                if let Some(r3_rect) = layout.ring3_rect {
                                    if let Some(hit) = self.paint_poe_gear_slot(
                                        ui,
                                        r3_rect,
                                        "Ring3",
                                        snap.item_in_slot("Ring3"),
                                        None,
                                        u,
                                        sockets_ready,
                                    ) {
                                        hovered_tooltip = Some(hit);
                                    }
                                }
                                if let Some(tr_rect) = layout.trinket_rect {
                                    if let Some(hit) = self.paint_poe_gear_slot(
                                        ui,
                                        tr_rect,
                                        "Trinket",
                                        snap.item_in_slot("Trinket"),
                                        None,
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
                                            let short = truncate_chars_ellipsis(&fl.base_type, 10, 8, "...");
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
                        let snap_ptr = snap as *const CharacterGearSnapshot as usize;
                        let snap_len = snap.equipped.len();
                        let hit = self.char_ui.gem_bonus_cache_key.as_ref().is_some_and(
                            |(p, l, hid, gid, ws2)| {
                                *p == snap_ptr
                                    && *l == snap_len
                                    && *ws2 == self.char_ui.weapon_set_two
                                    && hid == &host.id
                                    && gid == &item.id
                            },
                        );
                        if !hit {
                            let computed = crate::poe_api::compute_socketed_gem_bonuses(
                                snap,
                                host,
                                item,
                                self.char_ui.weapon_set_two,
                            );
                            self.char_ui.gem_bonus_cache_key = Some((
                                snap_ptr,
                                snap_len,
                                host.id.clone(),
                                item.id.clone(),
                                self.char_ui.weapon_set_two,
                            ));
                            self.char_ui.gem_bonus_cache_val = Some(computed);
                        }
                        self.char_ui.gem_bonus_cache_val.clone().unwrap()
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
            self.char_ui.hover_tooltip_scale = 0.0;
            self.char_ui.hover_tooltip_width = 0.0;
        }
    }

    /// Renders the left-side Build Valuation panel split into `Gear`, `Gems`, and the active league
    /// mechanic (`Viscera`) sub-tabs. Clicking any item expands its modifier/level/quality checklist
    /// with per-item manual `Check Trade`, inline `Paid` cost tracking, and batch estimation.
    fn render_unique_estimates_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        snap: &CharacterGearSnapshot,
        card_w: f32,
        target_inner_h: f32,
        hovered_tooltip: &mut Option<(CharItemRef, egui::Rect)>,
    ) {
        let div_rate = state.divine_chaos();
        let gear_estimates = state.character_unique_estimates.as_ref();
        let gem_estimates = state.character_gem_estimates.as_ref();
        let viscera_estimates = state.character_viscera_estimates.as_ref();
        if !LEAGUE_MECHANIC_TAB_ENABLED && self.char_ui.estimates_tab == CharacterEstimatesTab::Viscera
        {
            self.char_ui.estimates_tab = CharacterEstimatesTab::Gear;
        }
        let active_tab = self.char_ui.estimates_tab;

        let gear_total_chaos: f64 = gear_estimates
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let gem_total_chaos: f64 = gem_estimates
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let viscera_total_chaos: f64 = viscera_estimates
            .iter()
            .filter_map(|e| e.effective_chaos())
            .sum();
        let unique_count = gear_estimates.iter().filter(|e| e.is_unique()).count();
        let active_gem_count = gem_estimates.iter().filter(|e| !e.is_support_gem).count();
        let support_gem_count = gem_estimates.iter().filter(|e| e.is_support_gem).count();
        // Margin::symmetric(14, 12) = 28px + 1px stroke on each side = 30px horizontal chrome.
        let inner_w = (card_w - 30.0).max(200.0);
        let inner_h = target_inner_h.max(160.0);

        egui::Frame::new()
            .fill(Color32::from_rgb(15, 18, 23))
            .corner_radius(CornerRadius::same(6))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_min_size(Vec2::new(inner_w, inner_h));
                ui.set_max_size(Vec2::new(inner_w, inner_h));
                let inner_bottom_y = ui.cursor().top() + inner_h;

                // Header bar: Title + summary total on left, `Estimate Gear` / `Estimate Gems` / `Estimate Viscera` / `Cancel` button on right
                let header_h = 38.0_f32;
                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, header_h), egui::Sense::hover());

                let btn_w = 132.0_f32.min(inner_w * 0.42);
                let btn_h = 26.0_f32;
                let btn_rect = egui::Rect::from_min_size(
                    egui::pos2(hdr_rect.right() - btn_w, hdr_rect.center().y - btn_h * 0.5),
                    Vec2::new(btn_w, btn_h),
                );
                let btn_resp = ui.interact(
                    btn_rect,
                    ui.id().with("char_estimate_uniques_btn"),
                    egui::Sense::click(),
                );
                let is_running = state.character_unique_estimating;
                let has_items = match active_tab {
                    CharacterEstimatesTab::Gear => !gear_estimates.is_empty(),
                    CharacterEstimatesTab::Gems => !gem_estimates.is_empty(),
                    CharacterEstimatesTab::Viscera => !viscera_estimates.is_empty(),
                };
                let btn_enabled = is_running || has_items;

                let p = ui.painter();
                let left_clip = egui::Rect::from_min_max(
                    hdr_rect.min,
                    egui::pos2((btn_rect.left() - 8.0).max(hdr_rect.left() + 40.0), hdr_rect.max.y),
                );
                let header_title = match active_tab {
                    CharacterEstimatesTab::Gear => "GEAR ESTIMATES",
                    CharacterEstimatesTab::Gems => "GEM ESTIMATES",
                    CharacterEstimatesTab::Viscera => LEAGUE_MECHANIC_HEADER_TITLE,
                };
                p.with_clip_rect(left_clip).text(
                    egui::pos2(hdr_rect.left(), hdr_rect.top() + 2.0),
                    egui::Align2::LEFT_TOP,
                    header_title,
                    Self::font_poe_bold(13.5),
                    ACCENT_GOLD,
                );
                let summary_str = match active_tab {
                    CharacterEstimatesTab::Gems => {
                        if gem_estimates.is_empty() {
                            "No socketed skill gems loaded".to_string()
                        } else if gem_total_chaos > 0.0 {
                            format!(
                                "{} gems ({} active · {} support) · Est. {}",
                                gem_estimates.len(),
                                active_gem_count,
                                support_gem_count,
                                format_chaos_or_div(gem_total_chaos, div_rate)
                            )
                        } else {
                            format!(
                                "{} gems ({} active · {} support) · Click gem to inspect",
                                gem_estimates.len(),
                                active_gem_count,
                                support_gem_count
                            )
                        }
                    }
                    CharacterEstimatesTab::Viscera => {
                        let count = viscera_estimates.len();
                        let count_lbl = if count <= 4 {
                            format!("{count}/4 equipped")
                        } else {
                            format!("{count} equipped")
                        };
                        if count == 0 {
                            "No equipped Viscera loaded".to_string()
                        } else if viscera_total_chaos > 0.0 {
                            format!(
                                "{count_lbl} · Est. {}",
                                format_chaos_or_div(viscera_total_chaos, div_rate)
                            )
                        } else {
                            format!("{count_lbl} · Click item to check mods")
                        }
                    }
                    CharacterEstimatesTab::Gear => {
                        if gear_estimates.is_empty() {
                            "No equipped gear loaded".to_string()
                        } else if gear_total_chaos > 0.0 {
                            format!(
                                "{} items ({} unique{}) · Est. {}",
                                gear_estimates.len(),
                                unique_count,
                                if unique_count == 1 { "" } else { "s" },
                                format_chaos_or_div(gear_total_chaos, div_rate)
                            )
                        } else {
                            format!(
                                "{} items ({} unique{}) · Click item to check mods",
                                gear_estimates.len(),
                                unique_count,
                                if unique_count == 1 { "" } else { "s" }
                            )
                        }
                    }
                };
                p.with_clip_rect(left_clip).text(
                    egui::pos2(hdr_rect.left(), hdr_rect.top() + 21.0),
                    egui::Align2::LEFT_TOP,
                    summary_str,
                    Self::font_mono(11.0),
                    TEXT_SECONDARY,
                );

                // Batch action button (`Estimate Gear` / `Estimate Gems` / `Estimate Viscera` / `Cancel (k/n)`)
                let btn_fill = if !btn_enabled {
                    Color32::from_rgb(18, 21, 28)
                } else if is_running {
                    if btn_resp.hovered() {
                        Color32::from_rgb(66, 28, 30)
                    } else {
                        Color32::from_rgb(48, 22, 24)
                    }
                } else if btn_resp.hovered() {
                    Color32::from_rgb(40, 34, 22)
                } else {
                    Color32::from_rgb(24, 24, 28)
                };
                let btn_stroke = if !btn_enabled {
                    BORDER_SUBTLE
                } else if is_running {
                    Color32::from_rgb(186, 72, 72)
                } else {
                    ACCENT_GOLD_DIM
                };
                let btn_text_col = if !btn_enabled {
                    TEXT_MUTED
                } else if is_running {
                    Color32::from_rgb(242, 166, 166)
                } else {
                    ACCENT_GOLD
                };
                p.rect_filled(btn_rect, CornerRadius::same(4), btn_fill);
                p.rect_stroke(
                    btn_rect,
                    CornerRadius::same(4),
                    Stroke::new(1.0_f32, btn_stroke),
                    egui::StrokeKind::Inside,
                );
                let btn_label = if is_running {
                    if let Some((done, tot)) = state.character_unique_progress {
                        format!("Cancel ({done}/{tot})")
                    } else {
                        "Cancel".to_string()
                    }
                } else {
                    match active_tab {
                        CharacterEstimatesTab::Gear => "Estimate Gear".to_string(),
                        CharacterEstimatesTab::Gems => "Estimate Gems".to_string(),
                        CharacterEstimatesTab::Viscera => LEAGUE_MECHANIC_ESTIMATE_BTN.to_string(),
                    }
                };
                p.with_clip_rect(btn_rect.shrink(3.0)).text(
                    btn_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    btn_label,
                    FontId::proportional(11.5),
                    btn_text_col,
                );
                if btn_resp.hovered() && btn_enabled {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if btn_resp.clicked() && btn_enabled {
                    if is_running {
                        self.handle
                            .send(TrackerCommand::CancelEstimateCharacterUniques);
                    } else {
                        match active_tab {
                            CharacterEstimatesTab::Gear => {
                                self.handle.send(TrackerCommand::EstimateCharacterUniques {
                                    weapon_set_two: self.char_ui.weapon_set_two,
                                });
                            }
                            CharacterEstimatesTab::Gems => {
                                self.handle.send(TrackerCommand::EstimateCharacterGems {
                                    weapon_set_two: self.char_ui.weapon_set_two,
                                });
                            }
                            CharacterEstimatesTab::Viscera => {
                                self.handle.send(TrackerCommand::EstimateCharacterViscera);
                            }
                        }
                    }
                }

                // Sub-tab switcher strip (`Gear (N)` | `Gems (M)` | `Viscera (K)`) + queued snapshot indicator
                ui.add_space(6.0);
                let subbar_h = 24.0_f32;
                let (sub_r, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, subbar_h), egui::Sense::hover());
                let gear_tab_lbl = format!("Gear ({})", gear_estimates.len());
                let gems_tab_lbl = format!("Gems ({})", gem_estimates.len());
                let viscera_tab_lbl =
                    format!("{LEAGUE_MECHANIC_TAB_NAME} ({})", viscera_estimates.len());
                let tab_font = FontId::proportional(11.0);
                let tab_gap = 5.0_f32;
                let mut tab_specs: Vec<(CharacterEstimatesTab, &str, String)> = vec![
                    (CharacterEstimatesTab::Gear, "char_est_subtab_gear", gear_tab_lbl),
                    (CharacterEstimatesTab::Gems, "char_est_subtab_gems", gems_tab_lbl),
                ];
                if LEAGUE_MECHANIC_TAB_ENABLED {
                    tab_specs.push((
                        CharacterEstimatesTab::Viscera,
                        "char_est_subtab_viscera",
                        viscera_tab_lbl,
                    ));
                }
                let raw_widths: Vec<f32> = tab_specs
                    .iter()
                    .map(|(_, _, lbl)| {
                        let tw = ui
                            .painter()
                            .layout_no_wrap(lbl.clone(), tab_font.clone(), TEXT_PRIMARY)
                            .rect
                            .width();
                        (tw + 14.0).clamp(58.0, 96.0).ceil()
                    })
                    .collect();
                let max_tabs_total = (inner_w - 6.0).max(160.0);
                let sum_raw: f32 =
                    raw_widths.iter().sum::<f32>() + tab_gap * tab_specs.len().saturating_sub(1) as f32;
                let scale_tabs = if sum_raw > max_tabs_total {
                    (max_tabs_total / sum_raw).clamp(0.65, 1.0)
                } else {
                    1.0
                };
                let mut tab_rects: Vec<egui::Rect> = Vec::with_capacity(tab_specs.len());
                let mut tab_resps: Vec<egui::Response> = Vec::with_capacity(tab_specs.len());
                let mut tx = sub_r.left();
                for ((_, salt, _), raw_w) in tab_specs.iter().zip(raw_widths.iter()) {
                    let w = (*raw_w * scale_tabs).floor().max(48.0);
                    let r = egui::Rect::from_min_size(egui::pos2(tx, sub_r.top()), Vec2::new(w, subbar_h));
                    let resp = ui.interact(r, ui.id().with(*salt), egui::Sense::click());
                    tab_rects.push(r);
                    tab_resps.push(resp);
                    tx = r.right() + tab_gap;
                }
                let sp = ui.painter();
                let mut any_tab_hovered = false;
                for (i, (tab_kind, _, tab_lbl)) in tab_specs.iter().enumerate() {
                    let tab_rect = tab_rects[i];
                    let hovered = tab_resps[i].hovered();
                    any_tab_hovered |= hovered;
                    let active = active_tab == *tab_kind;
                    let fill = if active {
                        Color32::from_rgb(34, 29, 20)
                    } else if hovered {
                        Color32::from_rgb(24, 28, 36)
                    } else {
                        Color32::from_rgb(17, 20, 27)
                    };
                    let stroke = if active {
                        ACCENT_GOLD_DIM
                    } else if hovered {
                        BORDER_SUBTLE
                    } else {
                        Color32::from_rgb(36, 42, 54)
                    };
                    let txt_col = if active {
                        ACCENT_GOLD
                    } else if hovered {
                        TEXT_PRIMARY
                    } else {
                        TEXT_SECONDARY
                    };
                    sp.rect_filled(tab_rect, CornerRadius::same(4), fill);
                    sp.rect_stroke(
                        tab_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, stroke),
                        egui::StrokeKind::Inside,
                    );
                    sp.with_clip_rect(tab_rect.shrink(3.0)).text(
                        tab_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        tab_lbl,
                        tab_font.clone(),
                        txt_col,
                    );
                }
                if any_tab_hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                for (i, (tab_kind, _, _)) in tab_specs.iter().enumerate() {
                    if tab_resps[i].clicked() {
                        self.char_ui.estimates_tab = *tab_kind;
                    }
                }

                // Right-aligned status pill: queued character snapshot or combined build total
                let last_tab_right = tab_rects.last().map(|r| r.right()).unwrap_or(sub_r.left());
                let right_info_left = (last_tab_right + 8.0).min(sub_r.right());
                if sub_r.right() - right_info_left >= 64.0 {
                    let right_clip = egui::Rect::from_min_max(
                        egui::pos2(right_info_left, sub_r.top()),
                        sub_r.max,
                    );
                    if state.char_snapshot_queued {
                        let q_txt = if state.queued_gear_snapshot_events > 0 {
                            format!(
                                "Queued ({}) -> next snapshot",
                                state.queued_gear_snapshot_events
                            )
                        } else {
                            "Queued -> next snapshot".to_string()
                        };
                        sp.with_clip_rect(right_clip).text(
                            egui::pos2(sub_r.right(), sub_r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            q_txt,
                            Self::font_mono(10.0),
                            Color32::from_rgb(138, 206, 178),
                        );
                        let q_resp = ui.interact(
                            right_clip,
                            ui.id().with("char_snap_queued_tip"),
                            egui::Sense::hover(),
                        );
                        q_resp.on_hover_text(
                            "Character sync snapshot and detected gear/gem/viscera upgrades are queued and will commit automatically on the next global snapshot.",
                        );
                    } else {
                        let combined = gear_total_chaos + gem_total_chaos + viscera_total_chaos;
                        if combined > 0.0 {
                            sp.with_clip_rect(right_clip).text(
                                egui::pos2(sub_r.right(), sub_r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("Build ~{}", format_chaos_or_div(combined, div_rate)),
                                Self::font_mono(10.0),
                                TEXT_MUTED,
                            );
                        }
                    }
                }

                // Thin live progress bar strictly while batch Trade queries are active
                if is_running {
                    ui.add_space(4.0);
                    let (bar_r, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 3.0), egui::Sense::hover());
                    let bp = ui.painter();
                    bp.rect_filled(bar_r, CornerRadius::same(2), Color32::from_rgb(28, 32, 42));
                    let frac = state
                        .character_unique_progress
                        .map(|(d, t)| if t == 0 { 0.1 } else { (d as f32 / t as f32).clamp(0.08, 1.0) })
                        .unwrap_or(0.15);
                    let fill_r = egui::Rect::from_min_size(
                        bar_r.min,
                        Vec2::new((bar_r.width() * frac).max(8.0), bar_r.height()),
                    );
                    bp.rect_filled(fill_r, CornerRadius::same(2), ACCENT_GOLD);
                }

                ui.add_space(6.0);
                let (div_r, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, 1.0), egui::Sense::hover());
                ui.painter().line_segment(
                    [
                        egui::pos2(div_r.left(), div_r.center().y),
                        egui::pos2(div_r.right(), div_r.center().y),
                    ],
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
                ui.add_space(6.0);

                if active_tab == CharacterEstimatesTab::Viscera {
                    // Compact unified input bar: search Viscera catalog, paste in-game Ctrl+C item, or import pobb.in/PoB code
                    let bar_h = 26.0_f32;
                    let (bar_r, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, bar_h), egui::Sense::hover());
                    let import_w = 64.0_f32;
                    let inp_w = (bar_r.width() - import_w - 6.0).max(120.0);
                    let inp_r = egui::Rect::from_min_size(bar_r.min, Vec2::new(inp_w, bar_h));
                    let import_r = egui::Rect::from_min_size(
                        egui::pos2(inp_r.right() + 6.0, bar_r.top()),
                        Vec2::new(import_w, bar_h),
                    );

                    let has_clear = !self.char_ui.viscera_input.is_empty();
                    let clear_r = egui::Rect::from_min_size(
                        egui::pos2(inp_r.right() - 20.0, inp_r.center().y - 8.0),
                        Vec2::splat(16.0),
                    );
                    let te_rect = if has_clear {
                        egui::Rect::from_min_max(inp_r.min, egui::pos2(clear_r.left() - 2.0, inp_r.max.y))
                    } else {
                        inp_r
                    };

                    // Paint unified dark input container so optional clear `x` sits seamlessly inside the border
                    let bp = ui.painter();
                    bp.rect_filled(inp_r, CornerRadius::same(4), Color32::from_rgb(11, 13, 18));
                    bp.rect_stroke(
                        inp_r,
                        CornerRadius::same(4),
                        Stroke::new(
                            1.0_f32,
                            if self.char_ui.viscera_dropdown_open {
                                ACCENT_GOLD_DIM
                            } else {
                                BORDER_SUBTLE
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );

                    let te_resp = ui.put(
                        te_rect,
                        egui::TextEdit::singleline(&mut self.char_ui.viscera_input)
                            .id_salt("char_viscera_input")
                            .frame(false)
                            .font(FontId::proportional(11.5))
                            .margin(Margin::symmetric(8, 5)),
                    );
                    super::paint_faded_input_hint(
                        ui,
                        &te_resp,
                        self.char_ui.viscera_input.is_empty(),
                        "Search Viscera, Ctrl+V item, or pobb.in link...",
                        11.0,
                        8.0,
                    );

                    if has_clear {
                        let clr_resp = ui.interact(
                            clear_r,
                            ui.id().with("char_viscera_clear_btn"),
                            egui::Sense::click(),
                        );
                        ui.painter().text(
                            clear_r.center(),
                            egui::Align2::CENTER_CENTER,
                            "x",
                            Self::font_mono(11.0),
                            if clr_resp.hovered() {
                                TEXT_PRIMARY
                            } else {
                                TEXT_MUTED
                            },
                        );
                        if clr_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if clr_resp.clicked() {
                            self.char_ui.viscera_input.clear();
                            self.char_ui.viscera_dropdown_open = false;
                            self.char_ui.viscera_local_notice = None;
                        }
                    }

                    if te_resp.gained_focus() || te_resp.changed() {
                        self.char_ui.viscera_dropdown_open = true;
                        self.char_ui.viscera_local_notice = None;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.char_ui.viscera_dropdown_open = false;
                    }

                    // Intercept Ctrl+V anywhere on the Viscera tab (when not typing in a cost editor)
                    // so multi-line in-game PoE `Ctrl+C` copies & `pobb.in` links work instantaneously.
                    if self.char_ui.editing_cost_item_id.is_none() {
                        let pasted_events: Vec<String> = ui.input(|i| {
                            i.events
                                .iter()
                                .filter_map(|ev| match ev {
                                    egui::Event::Paste(s) => Some(s.clone()),
                                    _ => None,
                                })
                                .collect()
                        });
                        for pasted in pasted_events {
                            if crate::viscera::looks_like_viscera_clipboard(&pasted) {
                                match crate::viscera::parse_viscera_clipboard(&pasted) {
                                    Ok(item) => {
                                        self.handle.send(TrackerCommand::AddManualViscera(Box::new(item)));
                                        self.char_ui.viscera_input.clear();
                                        self.char_ui.viscera_dropdown_open = false;
                                        self.char_ui.viscera_local_notice = None;
                                    }
                                    Err(err) => {
                                        self.char_ui.viscera_local_notice =
                                            Some((format!("{err}"), true));
                                        self.char_ui.viscera_input.clear();
                                        self.char_ui.viscera_dropdown_open = false;
                                    }
                                }
                            } else if crate::viscera::extract_pobb_in_raw_url(&pasted).is_some()
                                || crate::viscera::looks_like_pob_code(&pasted)
                            {
                                self.handle.send(TrackerCommand::ImportVisceraFromPob(pasted));
                                self.char_ui.viscera_input.clear();
                                self.char_ui.viscera_dropdown_open = false;
                                self.char_ui.viscera_local_notice = None;
                            }
                        }
                    }

                    let trimmed_in = self.char_ui.viscera_input.trim().to_string();
                    let is_pob_in = crate::viscera::extract_pobb_in_raw_url(&trimmed_in).is_some()
                        || crate::viscera::looks_like_pob_code(&trimmed_in);
                    let is_clip_in = crate::viscera::looks_like_viscera_clipboard(&trimmed_in);
                    let can_import = !state.viscera_import_busy && (is_pob_in || is_clip_in);

                    let imp_resp = ui.interact(
                        import_r,
                        ui.id().with("char_viscera_import_btn"),
                        egui::Sense::click(),
                    );
                    let bp = ui.painter();
                    let imp_fill = if !can_import {
                        Color32::from_rgb(18, 21, 28)
                    } else if imp_resp.hovered() {
                        Color32::from_rgb(44, 36, 22)
                    } else {
                        Color32::from_rgb(28, 26, 24)
                    };
                    let imp_stroke = if can_import {
                        ACCENT_GOLD_DIM
                    } else {
                        BORDER_SUBTLE
                    };
                    bp.rect_filled(import_r, CornerRadius::same(4), imp_fill);
                    bp.rect_stroke(
                        import_r,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, imp_stroke),
                        egui::StrokeKind::Inside,
                    );
                    bp.with_clip_rect(import_r.shrink(2.0)).text(
                        import_r.center(),
                        egui::Align2::CENTER_CENTER,
                        if state.viscera_import_busy {
                            "..."
                        } else {
                            "Import"
                        },
                        FontId::proportional(11.0),
                        if can_import { ACCENT_GOLD } else { TEXT_MUTED },
                    );
                    if can_import && imp_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let enter_pressed =
                        te_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

                    let catalog_matches: &[crate::viscera::VisceraCatalogMatch] =
                        if self.char_ui.viscera_dropdown_open && !is_pob_in && !is_clip_in {
                            let hit = self
                                .char_ui
                                .viscera_search_stamp
                                .as_ref()
                                .is_some_and(|(gen, q)| *gen == state.prices_gen && q == &trimmed_in);
                            if !hit {
                                self.char_ui.viscera_search_cache =
                                    crate::viscera::search_viscera_catalog(
                                        &state.prices,
                                        &trimmed_in,
                                        12,
                                    );
                                self.char_ui.viscera_search_stamp =
                                    Some((state.prices_gen, trimmed_in.clone()));
                            }
                            &self.char_ui.viscera_search_cache
                        } else {
                            &[]
                        };

                    if (imp_resp.clicked() || enter_pressed) && can_import {
                        if is_clip_in {
                            match crate::viscera::parse_viscera_clipboard(&trimmed_in) {
                                Ok(item) => {
                                    self.handle.send(TrackerCommand::AddManualViscera(Box::new(item)));
                                    self.char_ui.viscera_input.clear();
                                    self.char_ui.viscera_dropdown_open = false;
                                    self.char_ui.viscera_local_notice = None;
                                }
                                Err(err) => {
                                    self.char_ui.viscera_local_notice =
                                        Some((format!("{err}"), true));
                                }
                            }
                        } else if is_pob_in {
                            self.handle
                                .send(TrackerCommand::ImportVisceraFromPob(trimmed_in.clone()));
                            self.char_ui.viscera_input.clear();
                            self.char_ui.viscera_dropdown_open = false;
                            self.char_ui.viscera_local_notice = None;
                        }
                    } else if enter_pressed && !catalog_matches.is_empty() {
                        let picked = &catalog_matches[0];
                        let item = crate::viscera::build_viscera_from_catalog(picked, String::new());
                        self.handle.send(TrackerCommand::AddManualViscera(Box::new(item)));
                        self.char_ui.viscera_input.clear();
                        self.char_ui.viscera_dropdown_open = false;
                        self.char_ui.viscera_local_notice = None;
                    }

                    // Floating searchable Viscera catalog dropdown directly beneath input bar
                    if self.char_ui.viscera_dropdown_open && !catalog_matches.is_empty() {
                        let dd_w = inner_w;
                        let dd_pos = egui::pos2(bar_r.left(), bar_r.bottom() + 4.0);
                        let max_dd_h = (inner_bottom_y - dd_pos.y - 6.0).clamp(120.0, 280.0);
                        let mut picked_entry: Option<crate::viscera::VisceraCatalogMatch> = None;
                        let area_resp = egui::Area::new(egui::Id::new("char_viscera_search_dropdown"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(dd_pos)
                            .fade_in(false)
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(13, 16, 22))
                                    .corner_radius(CornerRadius::same(5))
                                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                                    .shadow(egui::Shadow {
                                        offset: [0, 8],
                                        blur: 18,
                                        spread: 0,
                                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 190),
                                    })
                                    .inner_margin(Margin::symmetric(6, 5))
                                    .show(ui, |ui| {
                                        let inner_dd_w = (dd_w - 14.0).max(180.0);
                                        ui.set_min_width(inner_dd_w);
                                        ui.set_max_width(inner_dd_w);
                                        let desired_dd_h = ((catalog_matches.len() as f32) * 40.0 + 4.0)
                                            .min(max_dd_h)
                                            .max(42.0);
                                        egui::ScrollArea::vertical()
                                            .id_salt("char_viscera_dd_scroll")
                                            .min_scrolled_height(desired_dd_h)
                                            .max_height(max_dd_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 2.0;
                                                let row_w = (ui.available_width() - 2.0).max(160.0);
                                                let (visc_title_col, visc_border_col, _) =
                                                    poe_rarity_palette(15);
                                                for (di, entry) in catalog_matches.iter().enumerate() {
                                                    let (rr, rresp) = ui.allocate_exact_size(
                                                        Vec2::new(row_w, 38.0),
                                                        egui::Sense::click(),
                                                    );
                                                    let p = ui.painter();
                                                    if rresp.hovered() {
                                                        p.rect_filled(
                                                            rr,
                                                            CornerRadius::same(3),
                                                            Color32::from_rgb(28, 32, 42),
                                                        );
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    } else if di % 2 == 1 {
                                                        p.rect_filled(
                                                            rr,
                                                            CornerRadius::same(3),
                                                            Color32::from_rgba_unmultiplied(
                                                                255, 255, 255, 4,
                                                            ),
                                                        );
                                                    }

                                                    // Slot pill badge on left (`Head` / `Body` / `Arm` / `Leg`)
                                                    let badge_w = 40.0_f32;
                                                    let badge_r = egui::Rect::from_min_size(
                                                        egui::pos2(
                                                            rr.left() + 5.0,
                                                            rr.center().y - 9.0,
                                                        ),
                                                        Vec2::new(badge_w, 18.0),
                                                    );
                                                    p.rect_filled(
                                                        badge_r,
                                                        CornerRadius::same(3),
                                                        Color32::from_rgb(32, 16, 22),
                                                    );
                                                    p.rect_stroke(
                                                        badge_r,
                                                        CornerRadius::same(3),
                                                        Stroke::new(1.0_f32, visc_border_col),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    p.with_clip_rect(badge_r).text(
                                                        badge_r.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        entry.slot_label,
                                                        Self::font_mono(9.5),
                                                        visc_title_col,
                                                    );

                                                    // Right chaos/divine price
                                                    let p_w = 72.0_f32;
                                                    let p_clip = egui::Rect::from_min_max(
                                                        egui::pos2(rr.right() - p_w, rr.top()),
                                                        rr.max,
                                                    );
                                                    p.with_clip_rect(p_clip).text(
                                                        egui::pos2(rr.right() - 6.0, rr.center().y),
                                                        egui::Align2::RIGHT_CENTER,
                                                        format_chaos_or_div(entry.chaos, div_rate),
                                                        Self::font_mono(11.0),
                                                        ACCENT_GOLD,
                                                    );

                                                    // Center title + mod variant
                                                    let mid_l = badge_r.right() + 7.0;
                                                    let mid_r = (p_clip.left() - 6.0).max(mid_l + 40.0);
                                                    let top_c = egui::Rect::from_min_max(
                                                        egui::pos2(mid_l, rr.top()),
                                                        egui::pos2(mid_r, rr.top() + 20.0),
                                                    );
                                                    let bot_c = egui::Rect::from_min_max(
                                                        egui::pos2(mid_l, rr.top() + 19.0),
                                                        egui::pos2(mid_r, rr.bottom()),
                                                    );
                                                    p.with_clip_rect(top_c).text(
                                                        egui::pos2(mid_l, rr.top() + 11.0),
                                                        egui::Align2::LEFT_CENTER,
                                                        &entry.name,
                                                        Self::font_poe_smallcaps(12.5),
                                                        visc_title_col,
                                                    );
                                                    if !entry.variant.is_empty() {
                                                        p.with_clip_rect(bot_c).text(
                                                            egui::pos2(mid_l, rr.top() + 28.0),
                                                            egui::Align2::LEFT_CENTER,
                                                            &entry.variant,
                                                            FontId::proportional(10.0),
                                                            TEXT_SECONDARY,
                                                        );
                                                    }
                                                    if rresp.clicked() {
                                                        picked_entry = Some(entry.clone());
                                                    }
                                                }
                                            });
                                    });
                            });
                        if let Some(picked) = picked_entry {
                            let item =
                                crate::viscera::build_viscera_from_catalog(&picked, String::new());
                            self.handle.send(TrackerCommand::AddManualViscera(Box::new(item)));
                            self.char_ui.viscera_input.clear();
                            self.char_ui.viscera_dropdown_open = false;
                            self.char_ui.viscera_local_notice = None;
                        } else if !te_resp.has_focus()
                            && ui.input(|i| i.pointer.any_pressed())
                            && !area_resp
                                .response
                                .rect
                                .union(bar_r)
                                .contains(ui.input(|i| {
                                    i.pointer.interact_pos().unwrap_or(egui::Pos2::ZERO)
                                }))
                        {
                            self.char_ui.viscera_dropdown_open = false;
                        }
                    }

                    // Inline status / error notice (local paste validation or async PoB import status)
                    let active_notice = self
                        .char_ui
                        .viscera_local_notice
                        .as_ref()
                        .or(state.viscera_import_notice.as_ref());
                    if let Some((msg, is_err)) = active_notice {
                        ui.add_space(4.0);
                        let (nr, _) =
                            ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
                        ui.painter().with_clip_rect(nr).text(
                            egui::pos2(nr.left() + 2.0, nr.center().y),
                            egui::Align2::LEFT_CENTER,
                            msg,
                            FontId::proportional(10.5),
                            if *is_err {
                                Color32::from_rgb(224, 124, 124)
                            } else {
                                Color32::from_rgb(138, 206, 178)
                            },
                        );
                    }
                    ui.add_space(6.0);
                }

                if let Some(ref err) = state.character_unique_error {
                    let (er, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 18.0), egui::Sense::hover());
                    ui.painter().with_clip_rect(er).text(
                        egui::pos2(er.left(), er.center().y),
                        egui::Align2::LEFT_CENTER,
                        err,
                        FontId::proportional(11.0),
                        Color32::from_rgb(224, 112, 112),
                    );
                    ui.add_space(4.0);
                }

                // --- PENDING GEAR/GEM UPGRADE COST PROMPT (non-intrusive banner when Sync Char sees new item IDs) ---
                if let Some(upg) = state.pending_gear_upgrades.first() {
                    if self.char_ui.upgrade_prompt_item_id.as_deref() != Some(upg.item_id.as_str())
                    {
                        self.char_ui.upgrade_prompt_item_id = Some(upg.item_id.clone());
                        self.char_ui.upgrade_cost_input.clear();
                        self.char_ui.upgrade_cost_is_chaos = false;
                    }
                    let banner_h = 88.0_f32;
                    let (br, _) = ui.allocate_exact_size(
                        Vec2::new(inner_w, banner_h),
                        egui::Sense::hover(),
                    );
                    let (upg_title_col, upg_border_col, _) = poe_rarity_palette(upg.frame_type);
                    let bp = ui.painter();
                    bp.rect_filled(br, CornerRadius::same(5), Color32::from_rgb(20, 23, 30));
                    bp.rect_stroke(
                        br,
                        CornerRadius::same(5),
                        Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
                        egui::StrokeKind::Inside,
                    );
                    bp.rect_filled(
                        egui::Rect::from_min_max(br.min, egui::pos2(br.left() + 3.0, br.bottom())),
                        CornerRadius {
                            nw: 5,
                            ne: 0,
                            sw: 5,
                            se: 0,
                        },
                        ACCENT_GOLD,
                    );

                    // Row 1: Header + Skip button
                    let r1_top = br.top() + 5.0;
                    let skip_w = 40.0_f32;
                    let skip_r = egui::Rect::from_min_size(
                        egui::pos2(br.right() - skip_w - 8.0, r1_top),
                        Vec2::new(skip_w, 18.0),
                    );
                    let skip_resp = ui.interact(
                        skip_r,
                        ui.id().with(("upg_skip_btn", &upg.item_id)),
                        egui::Sense::click(),
                    );
                    let bp = ui.painter();
                    let upg_kind_title = match upg.item_kind.as_str() {
                        "gem" => "GEM UPGRADE DETECTED",
                        "viscera" => "VISCERA UPGRADE DETECTED",
                        _ => "GEAR UPGRADE DETECTED",
                    };
                    let hdr_txt = if state.pending_gear_upgrades.len() > 1 {
                        format!(
                            "{upg_kind_title} (1/{})",
                            state.pending_gear_upgrades.len()
                        )
                    } else {
                        upg_kind_title.to_string()
                    };
                    let hdr_clip = egui::Rect::from_min_max(
                        egui::pos2(br.left() + 10.0, r1_top),
                        egui::pos2((skip_r.left() - 6.0).max(br.left() + 40.0), r1_top + 18.0),
                    );
                    bp.with_clip_rect(hdr_clip).text(
                        egui::pos2(br.left() + 10.0, r1_top + 9.0),
                        egui::Align2::LEFT_CENTER,
                        hdr_txt,
                        Self::font_poe_bold(11.0),
                        ACCENT_GOLD,
                    );
                    bp.rect_filled(
                        skip_r,
                        CornerRadius::same(3),
                        if skip_resp.hovered() {
                            Color32::from_rgb(32, 36, 46)
                        } else {
                            Color32::from_rgb(22, 26, 34)
                        },
                    );
                    bp.rect_stroke(
                        skip_r,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        egui::StrokeKind::Inside,
                    );
                    bp.with_clip_rect(skip_r).text(
                        skip_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Skip",
                        FontId::proportional(10.0),
                        if skip_resp.hovered() {
                            TEXT_PRIMARY
                        } else {
                            TEXT_MUTED
                        },
                    );
                    if skip_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if skip_resp.clicked() {
                        self.handle.send(TrackerCommand::RecordCharacterGearCost {
                            item_id: upg.item_id.clone(),
                            amount: None,
                            currency: "dismissed".to_string(),
                        });
                    }

                    // Row 2: Item icon + name + replaced info
                    let r2_top = br.top() + 27.0;
                    let upg_icon_r = egui::Rect::from_min_size(
                        egui::pos2(br.left() + 10.0, r2_top),
                        Vec2::splat(22.0),
                    );
                    let bp = ui.painter();
                    bp.rect_filled(
                        upg_icon_r,
                        CornerRadius::same(3),
                        Color32::from_rgb(10, 12, 16),
                    );
                    bp.rect_stroke(
                        upg_icon_r,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, upg_border_col),
                        egui::StrokeKind::Inside,
                    );
                    if !upg.icon.is_empty() {
                        self.icons
                            .paint_icon_in_rect(bp, upg_icon_r.shrink(2.0), &upg.icon);
                    } else {
                        let initial = upg
                            .slot_label
                            .chars()
                            .next()
                            .unwrap_or('G')
                            .to_string();
                        bp.text(
                            upg_icon_r.center(),
                            egui::Align2::CENTER_CENTER,
                            initial,
                            Self::font_poe_bold(10.0),
                            upg_title_col,
                        );
                    }
                    let item_desc = match upg.replaced_name.as_deref() {
                        Some(prev) if prev.eq_ignore_ascii_case(&upg.name) => {
                            format!("{} · {} · Upgraded roll", upg.name, upg.slot_label)
                        }
                        Some(prev) => {
                            format!("{} · {} · Replaced {prev}", upg.name, upg.slot_label)
                        }
                        None => format!("{} · {}", upg.name, upg.slot_label),
                    };
                    let r2_clip = egui::Rect::from_min_max(
                        egui::pos2(upg_icon_r.right() + 7.0, r2_top),
                        egui::pos2(br.right() - 8.0, r2_top + 22.0),
                    );
                    bp.with_clip_rect(r2_clip).text(
                        egui::pos2(upg_icon_r.right() + 7.0, r2_top + 11.0),
                        egui::Align2::LEFT_CENTER,
                        item_desc,
                        Self::font_poe_smallcaps(12.0),
                        upg_title_col,
                    );

                    // Row 3: `Paid:` [input] [div|c] [Save] [Self-Found]
                    let r3_top = br.top() + 56.0;
                    let r3_h = 22.0_f32;
                    let lbl_r = egui::Rect::from_min_size(
                        egui::pos2(br.left() + 10.0, r3_top),
                        Vec2::new(36.0, r3_h),
                    );
                    bp.with_clip_rect(lbl_r).text(
                        egui::pos2(lbl_r.left(), lbl_r.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Paid:",
                        FontId::proportional(11.0),
                        TEXT_SECONDARY,
                    );

                    let inp_r = egui::Rect::from_min_size(
                        egui::pos2(lbl_r.right() + 4.0, r3_top),
                        Vec2::new(72.0, r3_h),
                    );
                    let te_resp = ui.put(
                        inp_r,
                        egui::TextEdit::singleline(&mut self.char_ui.upgrade_cost_input)
                            .id_salt(("upg_cost_input", &upg.item_id))
                            .font(Self::font_mono(11.5))
                            .margin(Margin::symmetric(6, 3)),
                    );
                    super::paint_faded_input_hint(
                        ui,
                        &te_resp,
                        self.char_ui.upgrade_cost_input.is_empty(),
                        "0.0",
                        11.5,
                        6.0,
                    );
                    let parsed_amt = self
                        .char_ui
                        .upgrade_cost_input
                        .trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite() && *v > 0.0);

                    let cur_r = egui::Rect::from_min_size(
                        egui::pos2(inp_r.right() + 6.0, r3_top),
                        Vec2::new(40.0, r3_h),
                    );
                    let cur_resp = ui.interact(
                        cur_r,
                        ui.id().with(("upg_cur_btn", &upg.item_id)),
                        egui::Sense::click(),
                    );
                    let save_r = egui::Rect::from_min_size(
                        egui::pos2(cur_r.right() + 6.0, r3_top),
                        Vec2::new(52.0, r3_h),
                    );
                    let save_resp = ui.interact(
                        save_r,
                        ui.id().with(("upg_save_btn", &upg.item_id)),
                        egui::Sense::click(),
                    );
                    let sf_r = egui::Rect::from_min_size(
                        egui::pos2(save_r.right() + 6.0, r3_top),
                        Vec2::new(74.0, r3_h),
                    );
                    let sf_resp = ui.interact(
                        sf_r,
                        ui.id().with(("upg_sf_btn", &upg.item_id)),
                        egui::Sense::click(),
                    );

                    let bp = ui.painter();
                    bp.rect_filled(
                        cur_r,
                        CornerRadius::same(3),
                        if cur_resp.hovered() {
                            Color32::from_rgb(38, 34, 24)
                        } else {
                            Color32::from_rgb(24, 26, 34)
                        },
                    );
                    bp.rect_stroke(
                        cur_r,
                        CornerRadius::same(3),
                        Stroke::new(
                            1.0_f32,
                            if self.char_ui.upgrade_cost_is_chaos {
                                BORDER_SUBTLE
                            } else {
                                ACCENT_GOLD_DIM
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    bp.with_clip_rect(cur_r).text(
                        cur_r.center(),
                        egui::Align2::CENTER_CENTER,
                        if self.char_ui.upgrade_cost_is_chaos {
                            "c"
                        } else {
                            "div"
                        },
                        Self::font_mono(11.0),
                        if self.char_ui.upgrade_cost_is_chaos {
                            TEXT_PRIMARY
                        } else {
                            ACCENT_GOLD
                        },
                    );

                    let can_save = parsed_amt.is_some();
                    bp.rect_filled(
                        save_r,
                        CornerRadius::same(3),
                        if !can_save {
                            Color32::from_rgb(20, 22, 28)
                        } else if save_resp.hovered() {
                            Color32::from_rgb(50, 40, 22)
                        } else {
                            Color32::from_rgb(34, 29, 20)
                        },
                    );
                    bp.rect_stroke(
                        save_r,
                        CornerRadius::same(3),
                        Stroke::new(
                            1.0_f32,
                            if can_save { ACCENT_GOLD_DIM } else { BORDER_SUBTLE },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    bp.with_clip_rect(save_r).text(
                        save_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Save",
                        FontId::proportional(10.5),
                        if can_save { ACCENT_GOLD } else { TEXT_MUTED },
                    );

                    bp.rect_filled(
                        sf_r,
                        CornerRadius::same(3),
                        if sf_resp.hovered() {
                            Color32::from_rgb(28, 36, 36)
                        } else {
                            Color32::from_rgb(20, 24, 30)
                        },
                    );
                    bp.rect_stroke(
                        sf_r,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        egui::StrokeKind::Inside,
                    );
                    bp.with_clip_rect(sf_r).text(
                        sf_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "Self-Found",
                        FontId::proportional(10.0),
                        if sf_resp.hovered() {
                            TEXT_PRIMARY
                        } else {
                            TEXT_SECONDARY
                        },
                    );

                    if cur_resp.hovered() || (can_save && save_resp.hovered()) || sf_resp.hovered()
                    {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if cur_resp.clicked() {
                        self.char_ui.upgrade_cost_is_chaos = !self.char_ui.upgrade_cost_is_chaos;
                    }
                    let enter_submitted = te_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (save_resp.clicked() || enter_submitted) && parsed_amt.is_some() {
                        self.handle.send(TrackerCommand::RecordCharacterGearCost {
                            item_id: upg.item_id.clone(),
                            amount: parsed_amt,
                            currency: if self.char_ui.upgrade_cost_is_chaos {
                                "chaos".to_string()
                            } else {
                                "divine".to_string()
                            },
                        });
                        self.char_ui.upgrade_cost_input.clear();
                    }
                    if sf_resp.clicked() {
                        self.handle.send(TrackerCommand::RecordCharacterGearCost {
                            item_id: upg.item_id.clone(),
                            amount: None,
                            currency: "self_found".to_string(),
                        });
                        self.char_ui.upgrade_cost_input.clear();
                    }

                    ui.add_space(6.0);
                    ui.add_space(6.0);
                }

                let viscera_footer_h = if active_tab == CharacterEstimatesTab::Viscera {
                    30.0_f32
                } else {
                    0.0_f32
                };
                let list_h = (inner_bottom_y - ui.cursor().top() - viscera_footer_h).max(60.0);
                let active_list_empty = match active_tab {
                    CharacterEstimatesTab::Gear => gear_estimates.is_empty(),
                    CharacterEstimatesTab::Gems => gem_estimates.is_empty(),
                    CharacterEstimatesTab::Viscera => viscera_estimates.is_empty(),
                };
                if active_list_empty {
                    let (empty_r, _) = ui.allocate_exact_size(
                        Vec2::new(inner_w, list_h + viscera_footer_h),
                        egui::Sense::hover(),
                    );
                    if active_tab == CharacterEstimatesTab::Viscera {
                        let p = ui.painter().with_clip_rect(empty_r);
                        let line1 = "Search above, press Ctrl+C in-game then Ctrl+V here, or paste a pobb.in link.";
                        let line2 = "Live auto-sync is planned once official GGG OAuth 2.1 access is enabled.";
                        let g1 = p.layout(
                            line1.to_string(),
                            FontId::proportional(11.5),
                            TEXT_SECONDARY,
                            (inner_w - 24.0).max(160.0),
                        );
                        let g2 = p.layout(
                            line2.to_string(),
                            FontId::proportional(10.5),
                            TEXT_MUTED,
                            (inner_w - 24.0).max(160.0),
                        );
                        let tot_h = g1.size().y + 6.0 + g2.size().y;
                        let start_y = (empty_r.center().y - tot_h * 0.5).max(empty_r.top() + 8.0);
                        p.galley(
                            egui::pos2(empty_r.center().x - g1.size().x * 0.5, start_y),
                            g1,
                            TEXT_SECONDARY,
                        );
                        p.galley(
                            egui::pos2(
                                empty_r.center().x - g2.size().x * 0.5,
                                start_y + tot_h - g2.size().y,
                            ),
                            g2,
                            TEXT_MUTED,
                        );
                    } else {
                        let empty_msg = match active_tab {
                            CharacterEstimatesTab::Gems => {
                                "Sync your character to inspect socketed skill gems and run Trade price checks."
                            }
                            CharacterEstimatesTab::Gear | CharacterEstimatesTab::Viscera => {
                                "Sync your character to inspect gear modifiers and run Trade price checks."
                            }
                        };
                        ui.painter().with_clip_rect(empty_r).text(
                            empty_r.center(),
                            egui::Align2::CENTER_CENTER,
                            empty_msg,
                            FontId::proportional(11.5),
                            TEXT_MUTED,
                        );
                    }
                    return;
                }

                let scroll_id = match active_tab {
                    CharacterEstimatesTab::Gear => "char_unique_estimates_scroll",
                    CharacterEstimatesTab::Gems => "char_gem_estimates_scroll",
                    CharacterEstimatesTab::Viscera => "char_viscera_estimates_scroll",
                };
                egui::ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .max_width(inner_w)
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let avail_row_w = ui.available_width().min(inner_w);
                        ui.set_max_width(avail_row_w);
                        let row_w = (avail_row_w - 4.0).min(inner_w - 10.0).max(180.0);

                        match active_tab {
                            CharacterEstimatesTab::Gems => {
                                let active_gems: Vec<&crate::trade_pricing::CharacterItemEstimate> =
                                    gem_estimates.iter().filter(|e| !e.is_support_gem).collect();
                                let support_gems: Vec<&crate::trade_pricing::CharacterItemEstimate> =
                                    gem_estimates.iter().filter(|e| e.is_support_gem).collect();

                                let paint_gem_section_hdr =
                                    |ui: &mut egui::Ui, title: &str, gems: &[&crate::trade_pricing::CharacterItemEstimate]| {
                                        let sec_chaos: f64 =
                                            gems.iter().filter_map(|e| e.effective_chaos()).sum();
                                        let (sr, _) = ui.allocate_exact_size(
                                            Vec2::new(row_w, 22.0),
                                            egui::Sense::hover(),
                                        );
                                        let p = ui.painter();
                                        p.rect_filled(
                                            sr,
                                            CornerRadius::same(3),
                                            Color32::from_rgb(18, 23, 30),
                                        );
                                        p.line_segment(
                                            [
                                                egui::pos2(sr.left(), sr.bottom()),
                                                egui::pos2(sr.right(), sr.bottom()),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(44, 138, 132, 110),
                                            ),
                                        );
                                        let right_w = 110.0_f32;
                                        let left_clip = egui::Rect::from_min_max(
                                            sr.min,
                                            egui::pos2((sr.right() - right_w).max(sr.left() + 40.0), sr.max.y),
                                        );
                                        p.with_clip_rect(left_clip).text(
                                            egui::pos2(sr.left() + 8.0, sr.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            format!("{title} ({})", gems.len()),
                                            Self::font_poe_bold(10.5),
                                            Color32::from_rgb(86, 198, 192),
                                        );
                                        if sec_chaos > 0.0 {
                                            let right_clip = egui::Rect::from_min_max(
                                                egui::pos2(sr.right() - right_w, sr.top()),
                                                sr.max,
                                            );
                                            p.with_clip_rect(right_clip).text(
                                                egui::pos2(sr.right() - 8.0, sr.center().y),
                                                egui::Align2::RIGHT_CENTER,
                                                format_chaos_or_div(sec_chaos, div_rate),
                                                Self::font_mono(10.5),
                                                TEXT_SECONDARY,
                                            );
                                        }
                                    };

                                if !active_gems.is_empty() {
                                    paint_gem_section_hdr(ui, "ACTIVE GEMS", &active_gems);
                                    for (idx, est) in active_gems.iter().enumerate() {
                                        self.render_estimate_item_row(
                                            ui,
                                            est,
                                            idx,
                                            row_w,
                                            div_rate,
                                            snap,
                                            hovered_tooltip,
                                        );
                                    }
                                }
                                if !support_gems.is_empty() {
                                    if !active_gems.is_empty() {
                                        ui.add_space(6.0);
                                    }
                                    paint_gem_section_hdr(ui, "SUPPORT GEMS", &support_gems);
                                    for (idx, est) in support_gems.iter().enumerate() {
                                        self.render_estimate_item_row(
                                            ui,
                                            est,
                                            idx,
                                            row_w,
                                            div_rate,
                                            snap,
                                            hovered_tooltip,
                                        );
                                    }
                                }
                            }
                            CharacterEstimatesTab::Viscera => {
                                for (idx, est) in viscera_estimates.iter().enumerate() {
                                    self.render_estimate_item_row(
                                        ui,
                                        est,
                                        idx,
                                        row_w,
                                        div_rate,
                                        snap,
                                        hovered_tooltip,
                                    );
                                }
                            }
                            CharacterEstimatesTab::Gear => {
                                for (idx, est) in gear_estimates.iter().enumerate() {
                                    self.render_estimate_item_row(
                                        ui,
                                        est,
                                        idx,
                                        row_w,
                                        div_rate,
                                        snap,
                                        hovered_tooltip,
                                    );
                                }
                            }
                        }
                    });

                if active_tab == CharacterEstimatesTab::Viscera {
                    let (fr, _) = ui.allocate_exact_size(
                        Vec2::new(inner_w, viscera_footer_h),
                        egui::Sense::hover(),
                    );
                    let fp = ui.painter();
                    fp.line_segment(
                        [
                            egui::pos2(fr.left(), fr.top() + 3.0),
                            egui::pos2(fr.right(), fr.top() + 3.0),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(54, 62, 78, 85)),
                    );
                    let note_galley = fp.layout(
                        "Ctrl+C in-game -> Ctrl+V here, search above, or paste pobb.in. Live auto-sync planned with GGG OAuth 2.1.".to_string(),
                        FontId::proportional(9.8),
                        TEXT_MUTED,
                        inner_w,
                    );
                    fp.with_clip_rect(fr).galley(
                        egui::pos2(fr.left(), fr.top() + 6.0),
                        note_galley,
                        TEXT_MUTED,
                    );
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_estimate_item_row(
        &mut self,
        ui: &mut egui::Ui,
        est: &crate::trade_pricing::CharacterItemEstimate,
        idx: usize,
        row_w: f32,
        div_rate: f64,
        snap: &CharacterGearSnapshot,
        hovered_tooltip: &mut Option<(CharItemRef, egui::Rect)>,
    ) {
        use crate::trade_pricing::QueryModKind;

        let draw_mini_checkbox =
            |painter: &egui::Painter, rect: egui::Rect, checked: bool, hovered: bool| {
                let fill = if checked {
                    Color32::from_rgb(56, 44, 18)
                } else if hovered {
                    Color32::from_rgb(28, 33, 44)
                } else {
                    Color32::from_rgb(16, 19, 26)
                };
                let stroke = if checked {
                    ACCENT_GOLD
                } else if hovered {
                    ACCENT_GOLD_DIM
                } else {
                    BORDER_SUBTLE
                };
                painter.rect_filled(rect, CornerRadius::same(2), fill);
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(2),
                    Stroke::new(1.0_f32, stroke),
                    egui::StrokeKind::Inside,
                );
                if checked {
                    let p1 = egui::pos2(rect.left() + rect.width() * 0.22, rect.center().y + 0.5);
                    let p2 = egui::pos2(
                        rect.left() + rect.width() * 0.44,
                        rect.bottom() - rect.height() * 0.24,
                    );
                    let p3 = egui::pos2(
                        rect.right() - rect.width() * 0.18,
                        rect.top() + rect.height() * 0.24,
                    );
                    painter.line_segment([p1, p2], Stroke::new(1.6_f32, ACCENT_GOLD));
                    painter.line_segment([p2, p3], Stroke::new(1.6_f32, ACCENT_GOLD));
                }
            };

        let row_h = 54.0_f32;
        let mod_blue_muted = Color32::from_rgb(144, 158, 198);
        let is_expanded =
            self.char_ui.expanded_estimate_id.as_deref() == Some(est.item_id.as_str());
        let (title_col, border_col, _hdr_bg) = poe_rarity_palette(est.frame_type);

        let (row_r, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), egui::Sense::click());
        let rp = ui.painter();
        let bg = if is_expanded {
            Color32::from_rgb(21, 25, 34)
        } else if resp.hovered() {
            Color32::from_rgb(23, 27, 36)
        } else if idx % 2 == 1 {
            Color32::from_rgba_unmultiplied(255, 255, 255, 5)
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            rp.rect_filled(row_r, CornerRadius::same(4), bg);
        }
        if is_expanded {
            rp.rect_filled(
                egui::Rect::from_min_max(row_r.min, egui::pos2(row_r.left() + 2.5, row_r.bottom())),
                CornerRadius::ZERO,
                border_col,
            );
        }
        if !is_expanded {
            rp.line_segment(
                [
                    egui::pos2(row_r.left() + 4.0, row_r.bottom()),
                    egui::pos2(row_r.right() - 4.0, row_r.bottom()),
                ],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(54, 62, 78, 95)),
            );
        }

        // Crisp vector expand chevron on far left (`>` collapsed, `v` expanded)
        let chev_c = egui::pos2(row_r.left() + 10.0, row_r.center().y);
        let chev_col = if is_expanded || resp.hovered() {
            ACCENT_GOLD
        } else {
            TEXT_MUTED
        };
        if is_expanded {
            rp.line_segment(
                [
                    egui::pos2(chev_c.x - 3.5, chev_c.y - 2.0),
                    egui::pos2(chev_c.x, chev_c.y + 2.5),
                ],
                Stroke::new(1.5_f32, chev_col),
            );
            rp.line_segment(
                [
                    egui::pos2(chev_c.x, chev_c.y + 2.5),
                    egui::pos2(chev_c.x + 3.5, chev_c.y - 2.0),
                ],
                Stroke::new(1.5_f32, chev_col),
            );
        } else {
            rp.line_segment(
                [
                    egui::pos2(chev_c.x - 2.0, chev_c.y - 3.5),
                    egui::pos2(chev_c.x + 2.5, chev_c.y),
                ],
                Stroke::new(1.5_f32, chev_col),
            );
            rp.line_segment(
                [
                    egui::pos2(chev_c.x + 2.5, chev_c.y),
                    egui::pos2(chev_c.x - 2.0, chev_c.y + 3.5),
                ],
                Stroke::new(1.5_f32, chev_col),
            );
        }

        // Compact icon box next to chevron
        let icon_r = egui::Rect::from_min_size(
            egui::pos2(row_r.left() + 19.0, row_r.center().y - 14.0),
            Vec2::splat(28.0),
        );
        rp.rect_filled(icon_r, CornerRadius::same(3), Color32::from_rgb(10, 12, 16));
        rp.rect_stroke(
            icon_r,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, border_col),
            egui::StrokeKind::Inside,
        );
        if !est.icon.is_empty() {
            self.icons.paint_icon_in_rect(rp, icon_r.shrink(2.0), &est.icon);
        } else {
            let initial = if est.is_gem {
                if est.is_support_gem { "S" } else { "A" }.to_string()
            } else {
                est.slot_label
                    .chars()
                    .next()
                    .unwrap_or('I')
                    .to_string()
            };
            rp.text(
                icon_r.center(),
                egui::Align2::CENTER_CENTER,
                initial,
                Self::font_poe_bold(11.0),
                title_col,
            );
        }

        // Right price + source column (leaving room for quiet `x` remove button on manual Viscera)
        let is_manual_viscera = est.is_viscera && est.item_id.starts_with("manual_visc:");
        let remove_col_w = if is_manual_viscera { 22.0_f32 } else { 0.0 };
        let price_right = row_r.right() - remove_col_w;
        let price_col_w = 108.0_f32.min((row_w - remove_col_w) * 0.32);
        let price_clip = egui::Rect::from_min_max(
            egui::pos2(price_right - price_col_w, row_r.top()),
            egui::pos2(price_right, row_r.bottom()),
        );
        let text_left = icon_r.right() + 9.0;
        let text_right = (price_clip.left() - 8.0).max(text_left + 40.0);
        let mid_top_clip = egui::Rect::from_min_max(
            egui::pos2(text_left, row_r.top()),
            egui::pos2(text_right, row_r.top() + 27.0),
        );
        let mid_bot_clip = egui::Rect::from_min_max(
            egui::pos2(text_left, row_r.top() + 27.0),
            egui::pos2(text_right, row_r.bottom()),
        );

        // Primary title line: Name (+ Base for Rares) · Slot · Links/Imbued · Corrupted
        let mut title_line = if est.is_gem
            || est.is_unique()
            || est.base_type.is_empty()
            || est.name.eq_ignore_ascii_case(&est.base_type)
        {
            format!("{} · {}", est.name, est.slot_label)
        } else {
            format!("{} · {} · {}", est.name, est.base_type, est.slot_label)
        };
        if est.gem_imbued {
            title_line.push_str(" · Imbued");
        }
        if est.links >= 5 {
            title_line.push_str(&format!(" · {}L", est.links));
        }
        if est.corrupted {
            title_line.push_str(" · Corrupted");
        }
        rp.with_clip_rect(mid_top_clip).text(
            egui::pos2(text_left, row_r.top() + 15.0),
            egui::Align2::LEFT_CENTER,
            title_line,
            Self::font_poe_smallcaps(13.0),
            title_col,
        );

        // Secondary line: checked modifier preview (or concise status note)
        let checked_summaries = est.selected_mod_summaries();
        let sub_line = if !checked_summaries.is_empty() {
            checked_summaries.join(" · ")
        } else {
            est.note.clone()
        };
        let sub_col = if est.error.is_some() {
            Color32::from_rgb(220, 128, 128)
        } else {
            mod_blue_muted
        };
        rp.with_clip_rect(mid_bot_clip).text(
            egui::pos2(text_left, row_r.top() + 38.0),
            egui::Align2::LEFT_CENTER,
            sub_line,
            FontId::proportional(10.5),
            sub_col,
        );

        // Price value (top-right)
        let (price_txt, price_col) = if est.checking {
            ("Checking...".to_string(), ACCENT_GOLD_DIM)
        } else if let Some(tc) = est.trade_chaos {
            (format_chaos_or_div(tc, div_rate), ACCENT_GOLD)
        } else if let Some(nc) = est.ninja_chaos {
            (format_chaos_or_div(nc, div_rate), TEXT_PRIMARY)
        } else if let Some(pc) = est.paid_chaos {
            (
                format_chaos_or_div(pc, div_rate),
                Color32::from_rgb(138, 200, 178),
            )
        } else {
            ("--".to_string(), TEXT_MUTED)
        };
        rp.with_clip_rect(price_clip).text(
            egui::pos2(price_right - 6.0, row_r.top() + 15.0),
            egui::Align2::RIGHT_CENTER,
            price_txt,
            Self::font_mono(12.0),
            price_col,
        );

        // Source / count line (bottom-right)
        let checked_n = checked_summaries.len();
        let (src_txt, src_col) = if est.checking {
            ("Trade API...".to_string(), TEXT_MUTED)
        } else if est.trade_query_url.is_some() {
            let col = if est.trade_listing_count > 0 {
                Color32::from_rgb(168, 148, 102)
            } else {
                Color32::from_rgb(196, 132, 102)
            };
            (format!("Trade ({})", est.trade_listing_count), col)
        } else if est.is_ninja_nobrainer {
            ("poe.ninja".to_string(), Color32::from_rgb(122, 184, 152))
        } else if est.error.is_some() {
            ("Trade error".to_string(), Color32::from_rgb(220, 114, 114))
        } else if est.ninja_chaos.is_some() {
            ("poe.ninja base".to_string(), TEXT_MUTED)
        } else if est.paid_chaos.is_some() {
            ("Paid cost".to_string(), Color32::from_rgb(122, 184, 152))
        } else if est.paid_currency.as_deref() == Some("self_found") {
            ("Self-Found".to_string(), TEXT_MUTED)
        } else if checked_n > 0 {
            (format!("{checked_n} mods ready"), TEXT_MUTED)
        } else {
            ("Manual check".to_string(), TEXT_MUTED)
        };
        rp.with_clip_rect(price_clip).text(
            egui::pos2(price_right - 6.0, row_r.top() + 38.0),
            egui::Align2::RIGHT_CENTER,
            src_txt,
            FontId::proportional(10.0),
            src_col,
        );

        let mut remove_clicked = false;
        if is_manual_viscera {
            let x_r = egui::Rect::from_center_size(
                egui::pos2(row_r.right() - 11.0, row_r.center().y),
                Vec2::splat(16.0),
            );
            let x_resp = ui.interact(
                x_r,
                ui.id().with(("viscera_row_rm", &est.item_id)),
                egui::Sense::click(),
            );
            let xp = ui.painter();
            if x_resp.hovered() {
                xp.rect_filled(x_r, CornerRadius::same(3), Color32::from_rgb(56, 26, 30));
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            xp.text(
                x_r.center(),
                egui::Align2::CENTER_CENTER,
                "x",
                Self::font_mono(10.5),
                if x_resp.hovered() {
                    Color32::from_rgb(240, 152, 152)
                } else {
                    TEXT_MUTED
                },
            );
            if x_resp.clicked() {
                remove_clicked = true;
                self.handle.send(TrackerCommand::RemoveManualViscera {
                    slot_id: est.slot_id.clone(),
                });
                if is_expanded {
                    self.char_ui.expanded_estimate_id = None;
                }
            }
        }

        if resp.hovered() && !remove_clicked {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if est.is_viscera {
            if let Some(viscera_idx) = snap.viscera.iter().position(|v| v.id == est.item_id) {
                if !is_expanded && resp.hovered() {
                    *hovered_tooltip = Some((CharItemRef::Viscera(viscera_idx), row_r));
                } else if is_expanded && ui.rect_contains_pointer(icon_r) {
                    *hovered_tooltip = Some((CharItemRef::Viscera(viscera_idx), icon_r));
                }
            }
        }
        if resp.clicked() && !remove_clicked {
            if is_expanded {
                self.char_ui.expanded_estimate_id = None;
            } else {
                self.char_ui.expanded_estimate_id = Some(est.item_id.clone());
            }
        }

        // --- EXPANDED MOD-CHECKLIST DRAWER ---
        if is_expanded {
                                let toolbar_h = 30.0_f32;
                                let mod_row_h = 22.0_f32;
                                let mod_rows_n = est.mods.len().max(1);
                                let footer_line: Option<(String, Color32)> = if let Some(ref err) =
                                    est.error
                                {
                                    Some((
                                        format!("Trade error: {err}"),
                                        Color32::from_rgb(228, 122, 122),
                                    ))
                                } else if let (Some(tc), Some(nc)) =
                                    (est.trade_chaos, est.ninja_chaos)
                                {
                                    Some((
                                        format!(
                                            "Trade: {} ({} listed) · poe.ninja base: {} · {}",
                                            format_chaos_or_div(tc, div_rate),
                                            est.trade_listing_count,
                                            format_chaos_or_div(nc, div_rate),
                                            est.note
                                        ),
                                        Color32::from_rgb(174, 162, 126),
                                    ))
                                } else if est.trade_query_url.is_some()
                                    || est.is_ninja_nobrainer
                                    || !est.note.is_empty()
                                {
                                    Some((est.note.clone(), TEXT_MUTED))
                                } else {
                                    None
                                };
                                let cost_bar_h = 26.0_f32;
                                let footer_h = if footer_line.is_some() { 22.0_f32 } else { 0.0 };
                                let drawer_h = toolbar_h
                                    + (mod_rows_n as f32) * mod_row_h
                                    + cost_bar_h
                                    + footer_h
                                    + 12.0;

                                let (drawer_r, _) = ui.allocate_exact_size(
                                    Vec2::new(row_w, drawer_h),
                                    egui::Sense::hover(),
                                );
                                let dp = ui.painter();
                                dp.rect_filled(
                                    drawer_r,
                                    CornerRadius {
                                        nw: 0,
                                        ne: 0,
                                        sw: 4,
                                        se: 4,
                                    },
                                    Color32::from_rgb(11, 13, 18),
                                );
                                dp.rect_stroke(
                                    drawer_r,
                                    CornerRadius {
                                        nw: 0,
                                        ne: 0,
                                        sw: 4,
                                        se: 4,
                                    },
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(64, 72, 90, 120),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                // Rarity left accent continuing seamlessly from the expanded header row
                                dp.rect_filled(
                                    egui::Rect::from_min_max(
                                        drawer_r.min,
                                        egui::pos2(drawer_r.left() + 2.5, drawer_r.bottom()),
                                    ),
                                    CornerRadius::ZERO,
                                    border_col,
                                );

                                // 1. Toolbar row: `[x] Non-corrupted` + `[x] Exact base` on left,
                                //    `Open Trade` + `Check Trade` buttons on right.
                                let tb_r = egui::Rect::from_min_size(
                                    egui::pos2(drawer_r.left() + 10.0, drawer_r.top() + 4.0),
                                    Vec2::new((drawer_r.width() - 18.0).max(120.0), toolbar_h - 4.0),
                                );
                                let check_w = 84.0_f32;
                                let check_r = egui::Rect::from_min_size(
                                    egui::pos2(tb_r.right() - check_w, tb_r.center().y - 11.0),
                                    Vec2::new(check_w, 22.0),
                                );
                                let check_resp = ui.interact(
                                    check_r,
                                    ui.id().with(("est_check_btn", &est.item_id)),
                                    egui::Sense::click(),
                                );
                                let check_fill = if est.checking {
                                    Color32::from_rgb(20, 22, 28)
                                } else if check_resp.hovered() {
                                    Color32::from_rgb(46, 38, 22)
                                } else {
                                    Color32::from_rgb(30, 27, 22)
                                };
                                let check_stroke = if est.checking {
                                    BORDER_SUBTLE
                                } else {
                                    ACCENT_GOLD_DIM
                                };
                                let dp = ui.painter();
                                dp.rect_filled(check_r, CornerRadius::same(3), check_fill);
                                dp.rect_stroke(
                                    check_r,
                                    CornerRadius::same(3),
                                    Stroke::new(1.0_f32, check_stroke),
                                    egui::StrokeKind::Inside,
                                );
                                dp.with_clip_rect(check_r.shrink(2.0)).text(
                                    check_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    if est.checking {
                                        "Checking..."
                                    } else {
                                        "Check Trade"
                                    },
                                    FontId::proportional(10.5),
                                    if est.checking {
                                        TEXT_MUTED
                                    } else {
                                        ACCENT_GOLD
                                    },
                                );
                                if !est.checking && check_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if !est.checking && check_resp.clicked() {
                                    self.handle.send(
                                        TrackerCommand::EstimateSingleCharacterItem {
                                            item_id: est.item_id.clone(),
                                        },
                                    );
                                }

                                let mut right_btns_left = check_r.left();
                                if let Some(ref url) = est.trade_query_url {
                                    let open_w = 72.0_f32;
                                    let open_r = egui::Rect::from_min_size(
                                        egui::pos2(
                                            check_r.left() - 6.0 - open_w,
                                            tb_r.center().y - 11.0,
                                        ),
                                        Vec2::new(open_w, 22.0),
                                    );
                                    let open_resp = ui.interact(
                                        open_r,
                                        ui.id().with(("est_open_btn", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let dp = ui.painter();
                                    dp.rect_filled(
                                        open_r,
                                        CornerRadius::same(3),
                                        if open_resp.hovered() {
                                            Color32::from_rgb(28, 34, 46)
                                        } else {
                                            Color32::from_rgb(18, 22, 30)
                                        },
                                    );
                                    dp.rect_stroke(
                                        open_r,
                                        CornerRadius::same(3),
                                        Stroke::new(
                                            1.0_f32,
                                            if open_resp.hovered() {
                                                ACCENT_GOLD_DIM
                                            } else {
                                                BORDER_SUBTLE
                                            },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    dp.with_clip_rect(open_r.shrink(2.0)).text(
                                        open_r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "Open Trade",
                                        FontId::proportional(10.5),
                                        if open_resp.hovered() {
                                            ACCENT_GOLD
                                        } else {
                                            TEXT_SECONDARY
                                        },
                                    );
                                    if open_resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if open_resp.clicked() {
                                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                                    }
                                    right_btns_left = open_r.left();
                                }

                                // Left-side option checkboxes strictly clipped left of the buttons
                                let opts_max_x = (right_btns_left - 8.0).max(tb_r.left() + 20.0);
                                let mut opt_x = tb_r.left();

                                if !est.is_viscera {
                                    let opt1_w = 100.0_f32.min((opts_max_x - opt_x).max(0.0));
                                    if opt1_w >= 48.0 {
                                        let opt1_r = egui::Rect::from_min_size(
                                            egui::pos2(opt_x, tb_r.center().y - 10.0),
                                            Vec2::new(opt1_w, 20.0),
                                        );
                                        let opt1_resp = ui.interact(
                                            opt1_r,
                                            ui.id().with(("est_opt_noncorr", &est.item_id)),
                                            egui::Sense::click(),
                                        );
                                        let box1 = egui::Rect::from_min_size(
                                            egui::pos2(opt1_r.left(), opt1_r.center().y - 6.0),
                                            Vec2::splat(12.0),
                                        );
                                        let dp = ui.painter();
                                        draw_mini_checkbox(
                                            dp,
                                            box1,
                                            est.include_non_corrupted,
                                            opt1_resp.hovered(),
                                        );
                                        dp.with_clip_rect(opt1_r).text(
                                            egui::pos2(box1.right() + 5.0, opt1_r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            if opt1_w >= 94.0 {
                                                "Non-corrupted"
                                            } else {
                                                "Non-corr"
                                            },
                                            FontId::proportional(10.5),
                                            if est.include_non_corrupted {
                                                TEXT_PRIMARY
                                            } else {
                                                TEXT_MUTED
                                            },
                                        );
                                        if opt1_resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if opt1_resp.clicked() {
                                            self.handle.send(
                                                TrackerCommand::ToggleCharacterItemOption {
                                                    item_id: est.item_id.clone(),
                                                    include_non_corrupted: Some(
                                                        !est.include_non_corrupted,
                                                    ),
                                                    match_base_type: None,
                                                },
                                            );
                                        }
                                        opt_x += opt1_w + 8.0;
                                    }
                                }

                                if !est.is_unique() && !est.is_gem {
                                    let opt2_w = 82.0_f32.min((opts_max_x - opt_x).max(0.0));
                                    if opt2_w >= 48.0 {
                                        let opt2_r = egui::Rect::from_min_size(
                                            egui::pos2(opt_x, tb_r.center().y - 10.0),
                                            Vec2::new(opt2_w, 20.0),
                                        );
                                        let opt2_resp = ui.interact(
                                            opt2_r,
                                            ui.id().with(("est_opt_base", &est.item_id)),
                                            egui::Sense::click(),
                                        );
                                        let box2 = egui::Rect::from_min_size(
                                            egui::pos2(opt2_r.left(), opt2_r.center().y - 6.0),
                                            Vec2::splat(12.0),
                                        );
                                        let dp = ui.painter();
                                        draw_mini_checkbox(
                                            dp,
                                            box2,
                                            est.match_base_type,
                                            opt2_resp.hovered(),
                                        );
                                        dp.with_clip_rect(opt2_r).text(
                                            egui::pos2(box2.right() + 5.0, opt2_r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            "Exact base",
                                            FontId::proportional(10.5),
                                            if est.match_base_type {
                                                TEXT_PRIMARY
                                            } else {
                                                TEXT_MUTED
                                            },
                                        );
                                        if opt2_resp.hovered() {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if opt2_resp.clicked() {
                                            self.handle.send(
                                                TrackerCommand::ToggleCharacterItemOption {
                                                    item_id: est.item_id.clone(),
                                                    include_non_corrupted: None,
                                                    match_base_type: Some(!est.match_base_type),
                                                },
                                            );
                                        }
                                        opt_x += opt2_w + 8.0;
                                    }
                                }

                                if est.has_any_exact_toggle() {
                                    let opt3_w = 84.0_f32.min((opts_max_x - opt_x).max(0.0));
                                    if opt3_w >= 48.0 {
                                        let all_exact = est.all_exact_rolls();
                                        let opt3_r = egui::Rect::from_min_size(
                                            egui::pos2(opt_x, tb_r.center().y - 10.0),
                                            Vec2::new(opt3_w, 20.0),
                                        );
                                        let opt3_resp = ui.interact(
                                            opt3_r,
                                            ui.id().with(("est_opt_exact_all", &est.item_id)),
                                            egui::Sense::click(),
                                        );
                                        let box3 = egui::Rect::from_min_size(
                                            egui::pos2(opt3_r.left(), opt3_r.center().y - 6.0),
                                            Vec2::splat(12.0),
                                        );
                                        let dp = ui.painter();
                                        draw_mini_checkbox(
                                            dp,
                                            box3,
                                            all_exact,
                                            opt3_resp.hovered(),
                                        );
                                        dp.with_clip_rect(opt3_r).text(
                                            egui::pos2(box3.right() + 5.0, opt3_r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            "Exact rolls",
                                            FontId::proportional(10.5),
                                            if all_exact { ACCENT_GOLD } else { TEXT_MUTED },
                                        );
                                        if opt3_resp.hovered() {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if opt3_resp.clicked() {
                                            self.handle.send(
                                                TrackerCommand::SetCharacterItemAllExact {
                                                    item_id: est.item_id.clone(),
                                                    exact: !all_exact,
                                                },
                                            );
                                        }
                                    }
                                }

                                // Thin separator below toolbar
                                let sep_y = drawer_r.top() + toolbar_h + 2.0;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(drawer_r.left() + 10.0, sep_y),
                                        egui::pos2(drawer_r.right() - 10.0, sep_y),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(54, 62, 78, 95),
                                    ),
                                );

                                // 2. Checkable modifier rows
                                let mut cur_y = sep_y + 3.0;
                                if est.mods.is_empty() {
                                    let empty_mod_r = egui::Rect::from_min_size(
                                        egui::pos2(drawer_r.left() + 10.0, cur_y),
                                        Vec2::new((drawer_r.width() - 20.0).max(80.0), mod_row_h),
                                    );
                                    ui.painter().with_clip_rect(empty_mod_r).text(
                                        egui::pos2(empty_mod_r.left(), empty_mod_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        "No checkable modifiers. Check Trade queries base item.",
                                        FontId::proportional(10.5),
                                        TEXT_MUTED,
                                    );
                                    cur_y += mod_row_h;
                                } else {
                                    for m in &est.mods {
                                        let mr = egui::Rect::from_min_size(
                                            egui::pos2(drawer_r.left() + 6.0, cur_y),
                                            Vec2::new(
                                                (drawer_r.width() - 12.0).max(80.0),
                                                mod_row_h,
                                            ),
                                        );
                                        let bound_txt = m.bound_preview();
                                        let bound_w = if bound_txt.is_empty() { 0.0 } else { 52.0 };
                                        let show_exact_cb = m.has_exact_toggle();
                                        let exact_w = if show_exact_cb { 54.0 } else { 0.0 };
                                        let right_ctrl_left =
                                            (mr.right() - bound_w - exact_w - 6.0)
                                                .max(mr.left() + 60.0);

                                        let mod_hit_r = egui::Rect::from_min_max(
                                            mr.min,
                                            egui::pos2(
                                                if show_exact_cb {
                                                    right_ctrl_left
                                                } else {
                                                    mr.right()
                                                },
                                                mr.bottom(),
                                            ),
                                        );
                                        let m_resp = ui.interact(
                                            mod_hit_r,
                                            ui.id().with(("est_mod_cb", &est.item_id, &m.id)),
                                            egui::Sense::click(),
                                        );
                                        let exact_hit_r = egui::Rect::from_min_max(
                                            egui::pos2(right_ctrl_left, mr.top()),
                                            mr.max,
                                        );
                                        let ex_resp = if show_exact_cb {
                                            Some(ui.interact(
                                                exact_hit_r,
                                                ui.id()
                                                    .with(("est_mod_exact", &est.item_id, &m.id)),
                                                egui::Sense::click(),
                                            ))
                                        } else {
                                            None
                                        };
                                        let ex_hovered = ex_resp.as_ref().is_some_and(|r| r.hovered());

                                        let dp = ui.painter();
                                        if m_resp.hovered() || ex_hovered {
                                            dp.rect_filled(
                                                mr,
                                                CornerRadius::same(3),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 9),
                                            );
                                        }
                                        let cb_r = egui::Rect::from_min_size(
                                            egui::pos2(mr.left() + 4.0, mr.center().y - 6.5),
                                            Vec2::splat(13.0),
                                        );
                                        draw_mini_checkbox(dp, cb_r, m.selected, m_resp.hovered());

                                        let mut tx_left = cb_r.right() + 7.0;
                                        let badge = m.kind.badge();
                                        if !badge.is_empty() {
                                            let bw = if badge.len() <= 2 { 22.0 } else { 36.0 };
                                            let br = egui::Rect::from_min_size(
                                                egui::pos2(tx_left, mr.center().y - 7.5),
                                                Vec2::new(bw, 15.0),
                                            );
                                            let b_col = match m.kind {
                                                QueryModKind::DefenceEs
                                                | QueryModKind::DefenceArmour
                                                | QueryModKind::DefenceEvasion
                                                | QueryModKind::DefenceWard
                                                | QueryModKind::DefenceBlock
                                                | QueryModKind::WeaponTotalDps
                                                | QueryModKind::WeaponPhysDps
                                                | QueryModKind::WeaponEleDps
                                                | QueryModKind::WeaponAps
                                                | QueryModKind::WeaponCrit
                                                | QueryModKind::ItemLevel
                                                | QueryModKind::GemLevel
                                                | QueryModKind::Links
                                                | QueryModKind::Quality => {
                                                    Color32::from_rgb(220, 188, 114)
                                                }
                                                QueryModKind::Pseudo => {
                                                    Color32::from_rgb(112, 206, 178)
                                                }
                                                QueryModKind::Influence => {
                                                    Color32::from_rgb(212, 162, 232)
                                                }
                                                QueryModKind::Enchant => {
                                                    Color32::from_rgb(176, 176, 255)
                                                }
                                                QueryModKind::Fractured => {
                                                    Color32::from_rgb(184, 158, 102)
                                                }
                                                QueryModKind::Crafted => {
                                                    Color32::from_rgb(168, 210, 240)
                                                }
                                                QueryModKind::Implicit | QueryModKind::Explicit => {
                                                    Color32::from_rgb(142, 156, 244)
                                                }
                                            };
                                            let b_col = if m.selected {
                                                b_col
                                            } else {
                                                b_col.gamma_multiply(0.55)
                                            };
                                            dp.rect_filled(
                                                br,
                                                CornerRadius::same(2),
                                                Color32::from_rgb(20, 24, 34),
                                            );
                                            dp.rect_stroke(
                                                br,
                                                CornerRadius::same(2),
                                                Stroke::new(0.8_f32, b_col.gamma_multiply(0.6)),
                                                egui::StrokeKind::Inside,
                                            );
                                            dp.with_clip_rect(br).text(
                                                br.center(),
                                                egui::Align2::CENTER_CENTER,
                                                badge,
                                                Self::font_mono(8.5),
                                                b_col,
                                            );
                                            tx_left = br.right() + 6.0;
                                        }

                                        if m.is_max_roll
                                            && !matches!(
                                                m.kind,
                                                QueryModKind::Links
                                                    | QueryModKind::Quality
                                                    | QueryModKind::ItemLevel
                                                    | QueryModKind::GemLevel
                                            )
                                        {
                                            let max_r = egui::Rect::from_min_size(
                                                egui::pos2(tx_left, mr.center().y - 7.5),
                                                Vec2::new(28.0, 15.0),
                                            );
                                            let max_col = if m.selected {
                                                ACCENT_GOLD
                                            } else {
                                                ACCENT_GOLD_DIM
                                            };
                                            dp.rect_filled(
                                                max_r,
                                                CornerRadius::same(2),
                                                Color32::from_rgb(46, 36, 14),
                                            );
                                            dp.rect_stroke(
                                                max_r,
                                                CornerRadius::same(2),
                                                Stroke::new(0.8_f32, max_col),
                                                egui::StrokeKind::Inside,
                                            );
                                            dp.with_clip_rect(max_r).text(
                                                max_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "MAX",
                                                Self::font_mono(8.5),
                                                max_col,
                                            );
                                            tx_left = max_r.right() + 6.0;
                                        }

                                        let tx_right =
                                            (right_ctrl_left - 4.0).max(tx_left + 30.0);

                                        let base_mod_col = match m.kind {
                                            QueryModKind::DefenceEs
                                            | QueryModKind::DefenceArmour
                                            | QueryModKind::DefenceEvasion
                                            | QueryModKind::DefenceWard
                                            | QueryModKind::DefenceBlock
                                            | QueryModKind::WeaponTotalDps
                                            | QueryModKind::WeaponPhysDps
                                            | QueryModKind::WeaponEleDps
                                            | QueryModKind::WeaponAps
                                            | QueryModKind::WeaponCrit
                                            | QueryModKind::ItemLevel
                                            | QueryModKind::GemLevel
                                            | QueryModKind::Links
                                            | QueryModKind::Quality => {
                                                Color32::from_rgb(232, 206, 140)
                                            }
                                            QueryModKind::Pseudo => {
                                                Color32::from_rgb(138, 218, 194)
                                            }
                                            QueryModKind::Influence => {
                                                Color32::from_rgb(218, 174, 238)
                                            }
                                            QueryModKind::Enchant => {
                                                Color32::from_rgb(182, 182, 255)
                                            }
                                            QueryModKind::Fractured => {
                                                Color32::from_rgb(182, 158, 106)
                                            }
                                            QueryModKind::Crafted => {
                                                Color32::from_rgb(176, 214, 242)
                                            }
                                            QueryModKind::Implicit | QueryModKind::Explicit => {
                                                Color32::from_rgb(146, 160, 248)
                                            }
                                        };
                                        let mod_col = if m.selected {
                                            base_mod_col
                                        } else {
                                            base_mod_col.gamma_multiply(0.48)
                                        };

                                        let mod_clip = egui::Rect::from_min_max(
                                            egui::pos2(tx_left, mr.top()),
                                            egui::pos2(tx_right, mr.bottom()),
                                        );
                                        dp.with_clip_rect(mod_clip).text(
                                            egui::pos2(tx_left, mr.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &m.raw_text,
                                            FontId::proportional(11.0),
                                            mod_col,
                                        );

                                        // Per-mod `[x] Exact` toggle right beside the bound preview
                                        if show_exact_cb {
                                            let ex_box = egui::Rect::from_min_size(
                                                egui::pos2(
                                                    right_ctrl_left + 2.0,
                                                    mr.center().y - 5.5,
                                                ),
                                                Vec2::splat(11.0),
                                            );
                                            draw_mini_checkbox(
                                                dp,
                                                ex_box,
                                                m.exact_roll,
                                                ex_hovered,
                                            );
                                            let ex_lbl_clip = egui::Rect::from_min_max(
                                                egui::pos2(ex_box.right() + 4.0, mr.top()),
                                                egui::pos2(
                                                    (mr.right() - bound_w - 4.0)
                                                        .max(ex_box.right() + 4.0),
                                                    mr.bottom(),
                                                ),
                                            );
                                            dp.with_clip_rect(ex_lbl_clip).text(
                                                egui::pos2(ex_box.right() + 4.0, mr.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                "Exact",
                                                FontId::proportional(9.5),
                                                if m.exact_roll {
                                                    if m.selected {
                                                        ACCENT_GOLD
                                                    } else {
                                                        ACCENT_GOLD_DIM
                                                    }
                                                } else if ex_hovered {
                                                    TEXT_SECONDARY
                                                } else {
                                                    TEXT_MUTED.gamma_multiply(0.75)
                                                },
                                            );
                                        }

                                        if !bound_txt.is_empty() {
                                            let bound_left =
                                                (mr.right() - bound_w - 2.0).max(tx_right + 2.0);
                                            let bound_clip = egui::Rect::from_min_max(
                                                egui::pos2(bound_left, mr.top()),
                                                egui::pos2(mr.right() - 4.0, mr.bottom()),
                                            );
                                            dp.with_clip_rect(bound_clip).text(
                                                egui::pos2(mr.right() - 4.0, mr.center().y),
                                                egui::Align2::RIGHT_CENTER,
                                                bound_txt,
                                                Self::font_mono(10.0),
                                                if m.selected {
                                                    ACCENT_GOLD
                                                } else {
                                                    TEXT_MUTED.gamma_multiply(0.55)
                                                },
                                            );
                                        }

                                        if m_resp.hovered() || ex_hovered {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if let Some(er) = ex_resp {
                                            if er.clicked() {
                                                self.handle.send(
                                                    TrackerCommand::ToggleCharacterItemModExact {
                                                        item_id: est.item_id.clone(),
                                                        mod_id: m.id.clone(),
                                                    },
                                                );
                                            }
                                        }
                                        if m_resp.clicked() {
                                            self.handle.send(
                                                TrackerCommand::ToggleCharacterItemMod {
                                                    item_id: est.item_id.clone(),
                                                    mod_id: m.id.clone(),
                                                },
                                            );
                                        }
                                        cur_y += mod_row_h;
                                    }
                                }

                                // 3. Inline Cost Basis bar (view Paid vs Market diff, or click Set/Edit Cost)
                                let cost_sep_y = cur_y + 2.0;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(drawer_r.left() + 10.0, cost_sep_y),
                                        egui::pos2(drawer_r.right() - 10.0, cost_sep_y),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(54, 62, 78, 85),
                                    ),
                                );
                                let cost_r = egui::Rect::from_min_size(
                                    egui::pos2(drawer_r.left() + 10.0, cost_sep_y + 3.0),
                                    Vec2::new(
                                        (drawer_r.width() - 20.0).max(80.0),
                                        cost_bar_h - 4.0,
                                    ),
                                );
                                let editing_this = self
                                    .char_ui
                                    .editing_cost_item_id
                                    .as_deref()
                                    == Some(est.item_id.as_str());
                                if editing_this {
                                    let lbl_r = egui::Rect::from_min_size(
                                        cost_r.min,
                                        Vec2::new(34.0, cost_r.height()),
                                    );
                                    ui.painter().with_clip_rect(lbl_r).text(
                                        egui::pos2(lbl_r.left(), lbl_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        "Paid:",
                                        FontId::proportional(10.5),
                                        TEXT_SECONDARY,
                                    );
                                    let inp_r = egui::Rect::from_min_size(
                                        egui::pos2(lbl_r.right() + 4.0, cost_r.top() + 1.0),
                                        Vec2::new(66.0, cost_r.height() - 2.0),
                                    );
                                    let te_resp = ui.put(
                                        inp_r,
                                        egui::TextEdit::singleline(
                                            &mut self.char_ui.editing_cost_input,
                                        )
                                        .id_salt(("edit_cost_in", &est.item_id))
                                        .font(Self::font_mono(10.5))
                                        .margin(Margin::symmetric(5, 2)),
                                    );
                                    super::paint_faded_input_hint(
                                        ui,
                                        &te_resp,
                                        self.char_ui.editing_cost_input.is_empty(),
                                        "0.0",
                                        10.5,
                                        5.0,
                                    );
                                    let parsed_edit = self
                                        .char_ui
                                        .editing_cost_input
                                        .trim()
                                        .replace(',', ".")
                                        .parse::<f64>()
                                        .ok()
                                        .filter(|v| v.is_finite() && *v > 0.0);

                                    let cur_r = egui::Rect::from_min_size(
                                        egui::pos2(inp_r.right() + 5.0, cost_r.top() + 1.0),
                                        Vec2::new(36.0, cost_r.height() - 2.0),
                                    );
                                    let cur_resp = ui.interact(
                                        cur_r,
                                        ui.id().with(("edit_cost_cur", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let sv_r = egui::Rect::from_min_size(
                                        egui::pos2(cur_r.right() + 5.0, cost_r.top() + 1.0),
                                        Vec2::new(46.0, cost_r.height() - 2.0),
                                    );
                                    let sv_resp = ui.interact(
                                        sv_r,
                                        ui.id().with(("edit_cost_sv", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let sf_r = egui::Rect::from_min_size(
                                        egui::pos2(sv_r.right() + 5.0, cost_r.top() + 1.0),
                                        Vec2::new(32.0, cost_r.height() - 2.0),
                                    );
                                    let sf_resp = ui.interact(
                                        sf_r,
                                        ui.id().with(("edit_cost_sf", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let cx_r = egui::Rect::from_min_size(
                                        egui::pos2(sf_r.right() + 5.0, cost_r.top() + 1.0),
                                        Vec2::new(48.0, cost_r.height() - 2.0),
                                    );
                                    let cx_resp = ui.interact(
                                        cx_r,
                                        ui.id().with(("edit_cost_cx", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let dp = ui.painter();
                                    let paint_mini_btn =
                                        |r: egui::Rect, label: &str, col: Color32, active: bool| {
                                            dp.rect_filled(
                                                r,
                                                CornerRadius::same(3),
                                                if active {
                                                    Color32::from_rgb(34, 30, 22)
                                                } else {
                                                    Color32::from_rgb(18, 22, 30)
                                                },
                                            );
                                            dp.rect_stroke(
                                                r,
                                                CornerRadius::same(3),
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
                                            dp.with_clip_rect(r).text(
                                                r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                label,
                                                FontId::proportional(10.0),
                                                col,
                                            );
                                        };
                                    paint_mini_btn(
                                        cur_r,
                                        if self.char_ui.editing_cost_is_chaos {
                                            "c"
                                        } else {
                                            "div"
                                        },
                                        if self.char_ui.editing_cost_is_chaos {
                                            TEXT_PRIMARY
                                        } else {
                                            ACCENT_GOLD
                                        },
                                        !self.char_ui.editing_cost_is_chaos,
                                    );
                                    paint_mini_btn(
                                        sv_r,
                                        "Save",
                                        if parsed_edit.is_some() {
                                            ACCENT_GOLD
                                        } else {
                                            TEXT_MUTED
                                        },
                                        parsed_edit.is_some(),
                                    );
                                    paint_mini_btn(sf_r, "SF", TEXT_SECONDARY, false);
                                    paint_mini_btn(cx_r, "Cancel", TEXT_MUTED, false);

                                    if cur_resp.hovered()
                                        || (parsed_edit.is_some() && sv_resp.hovered())
                                        || sf_resp.hovered()
                                        || cx_resp.hovered()
                                    {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if cur_resp.clicked() {
                                        self.char_ui.editing_cost_is_chaos =
                                            !self.char_ui.editing_cost_is_chaos;
                                    }
                                    let enter_edit = te_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if (sv_resp.clicked() || enter_edit) && parsed_edit.is_some() {
                                        self.handle.send(TrackerCommand::RecordCharacterGearCost {
                                            item_id: est.item_id.clone(),
                                            amount: parsed_edit,
                                            currency: if self.char_ui.editing_cost_is_chaos {
                                                "chaos".to_string()
                                            } else {
                                                "divine".to_string()
                                            },
                                        });
                                        self.char_ui.editing_cost_item_id = None;
                                    }
                                    if sf_resp.clicked() {
                                        self.handle.send(TrackerCommand::RecordCharacterGearCost {
                                            item_id: est.item_id.clone(),
                                            amount: None,
                                            currency: "self_found".to_string(),
                                        });
                                        self.char_ui.editing_cost_item_id = None;
                                    }
                                    if cx_resp.clicked()
                                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                    {
                                        self.char_ui.editing_cost_item_id = None;
                                    }
                                } else {
                                    let edit_w = 64.0_f32;
                                    let edit_r = egui::Rect::from_min_size(
                                        egui::pos2(cost_r.right() - edit_w, cost_r.top() + 1.0),
                                        Vec2::new(edit_w, cost_r.height() - 2.0),
                                    );
                                    let edit_resp = ui.interact(
                                        edit_r,
                                        ui.id().with(("est_cost_edit_btn", &est.item_id)),
                                        egui::Sense::click(),
                                    );
                                    let (cost_txt, cost_col) = if let Some(paid_lbl) =
                                        est.formatted_paid()
                                    {
                                        if let (Some(mkt_c), Some(paid_c)) =
                                            (est.trade_chaos.or(est.ninja_chaos), est.paid_chaos)
                                        {
                                            let diff = mkt_c - paid_c;
                                            let sign = if diff >= 0.0 { "+" } else { "-" };
                                            (
                                                format!(
                                                    "Paid: {paid_lbl}  ·  vs Est: {sign}{}",
                                                    format_chaos_or_div(diff.abs(), div_rate)
                                                ),
                                                if diff >= 0.0 {
                                                    Color32::from_rgb(122, 196, 152)
                                                } else {
                                                    Color32::from_rgb(224, 134, 128)
                                                },
                                            )
                                        } else {
                                            (
                                                format!("Cost basis: {paid_lbl}"),
                                                Color32::from_rgb(138, 200, 178),
                                            )
                                        }
                                    } else {
                                        ("Cost basis: Not recorded".to_string(), TEXT_MUTED)
                                    };
                                    let cost_clip = egui::Rect::from_min_max(
                                        cost_r.min,
                                        egui::pos2(
                                            (edit_r.left() - 6.0).max(cost_r.left() + 30.0),
                                            cost_r.bottom(),
                                        ),
                                    );
                                    let dp = ui.painter();
                                    dp.with_clip_rect(cost_clip).text(
                                        egui::pos2(cost_r.left(), cost_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        cost_txt,
                                        FontId::proportional(10.5),
                                        cost_col,
                                    );
                                    dp.rect_filled(
                                        edit_r,
                                        CornerRadius::same(3),
                                        if edit_resp.hovered() {
                                            Color32::from_rgb(30, 34, 44)
                                        } else {
                                            Color32::from_rgb(18, 22, 30)
                                        },
                                    );
                                    dp.rect_stroke(
                                        edit_r,
                                        CornerRadius::same(3),
                                        Stroke::new(
                                            1.0_f32,
                                            if edit_resp.hovered() {
                                                ACCENT_GOLD_DIM
                                            } else {
                                                BORDER_SUBTLE
                                            },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    dp.with_clip_rect(edit_r).text(
                                        edit_r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        if est.formatted_paid().is_some() {
                                            "Edit Cost"
                                        } else {
                                            "Set Cost"
                                        },
                                        FontId::proportional(10.0),
                                        if edit_resp.hovered() {
                                            ACCENT_GOLD
                                        } else {
                                            TEXT_SECONDARY
                                        },
                                    );
                                    if edit_resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if edit_resp.clicked() {
                                        self.char_ui.editing_cost_item_id =
                                            Some(est.item_id.clone());
                                        self.char_ui.editing_cost_is_chaos =
                                            est.paid_currency.as_deref() == Some("chaos");
                                        self.char_ui.editing_cost_input = est
                                            .paid_amount
                                            .map(|a| {
                                                if (a - a.round()).abs() < 0.01 {
                                                    format!("{}", a.round() as i64)
                                                } else {
                                                    format!("{a:.1}")
                                                }
                                            })
                                            .unwrap_or_default();
                                    }
                                }
                                cur_y += cost_bar_h + 2.0;

                                // 4. Inline status / comparison footer (replaces hover tooltip)
                                if let Some((foot_txt, foot_col)) = footer_line {
                                    let foot_r = egui::Rect::from_min_size(
                                        egui::pos2(drawer_r.left() + 10.0, cur_y + 2.0),
                                        Vec2::new(
                                            (drawer_r.width() - 20.0).max(80.0),
                                            footer_h - 2.0,
                                        ),
                                    );
                                    ui.painter().with_clip_rect(foot_r).text(
                                        egui::pos2(foot_r.left(), foot_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        foot_txt,
                                        FontId::proportional(10.0),
                                        foot_col,
                                    );
                                }
                                ui.add_space(4.0);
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
                let short = truncate_chars_ellipsis(&it.name, 14, 11, "...");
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
                    "Ring" | "Ring2" | "Ring3" => "Ring",
                    "Trinket" => "Trinket",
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
                let short = truncate_chars_ellipsis(&jw.name, 8, 6, "..");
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
        let max_w = (bounds.width() - 16.0).max(280.0);

        let same_item = self.char_ui.hover_tooltip_key.as_ref() == Some(item_ref);
        let base_plate_w = compute_preferred_tooltip_width(item, gem_bonuses, max_w);
        let mut plate_w = if same_item && self.char_ui.hover_tooltip_width >= base_plate_w {
            self.char_ui.hover_tooltip_width.min(max_w.min(780.0))
        } else {
            base_plate_w
        };

        let font_scale = if same_item && self.char_ui.hover_tooltip_scale > 0.1 {
            self.char_ui.hover_tooltip_scale
        } else {
            let natural_est_h = estimate_tooltip_height(item, gem_bonuses, plate_w, 1.0);
            if natural_est_h > max_h - 4.0 {
                // First expand tooltip horizontally (just like Path of Exile in-game!) to collapse
                // wrapped descriptions/mods onto fewer vertical lines before tightening font scale.
                plate_w = (plate_w + 140.0).min(max_w.min(760.0));
                let widened_est_h = estimate_tooltip_height(item, gem_bonuses, plate_w, 1.0);
                if widened_est_h > max_h - 4.0 {
                    ((max_h - 10.0) / widened_est_h.max(1.0)).clamp(0.64, 0.96)
                } else {
                    1.0
                }
            } else {
                1.0
            }
        };

        let est_h = (if same_item && self.char_ui.hover_tooltip_size.y > 40.0 {
            self.char_ui.hover_tooltip_size.y
        } else {
            estimate_tooltip_height(item, gem_bonuses, plate_w, font_scale)
        })
        .clamp(120.0, max_h);

        // Prefer opening cleanly to the LEFT of the hovered item (over the left panel / open space)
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

        // Do NOT clamp `ui.set_max_height(max_h)` — measuring true unclipped height lets us expand
        // width and smoothly converge `font_scale` on the very next frame so tall Vaal Hybrid gems
        // (such as Cold Snap of Power) fit 100% inside the tab with ZERO clipped bottom lines!
        let area_resp = egui::Area::new(egui::Id::new("char_gear_hover_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x.round(), y.round()))
            .constrain_to(bounds)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);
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
            self.char_ui.hover_tooltip_size = measured;
            if measured.y > max_h - 2.0 {
                let next_w = (plate_w + 90.0).min(max_w.min(780.0));
                let ratio = (max_h - 8.0) / measured.y.max(1.0);
                let next_scale = (font_scale * ratio * 0.985).clamp(0.60, 1.0);
                self.char_ui.hover_tooltip_width = next_w;
                self.char_ui.hover_tooltip_scale = next_scale;
                if (next_scale - font_scale).abs() > 0.01 || (next_w - plate_w).abs() > 4.0 {
                    ctx.request_repaint();
                }
            } else {
                self.char_ui.hover_tooltip_width = plate_w;
                self.char_ui.hover_tooltip_scale = font_scale;
            }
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

        let compact = font_scale < 0.94;
        let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
            let pad = if compact {
                (2.2 * font_scale).max(1.0)
            } else {
                (3.5 * font_scale).max(2.0)
            };
            let sep_h = if compact {
                (7.5 * font_scale).max(5.0)
            } else {
                (10.0 * font_scale).max(7.0)
            };
            ui.add_space(pad);
            let w = ui.available_width().max(60.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, sep_h), egui::Sense::hover());
            icons.paint_poe_separator(ui.painter(), r, item_class, border_col);
            ui.add_space(pad);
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
                let v_margin = if compact {
                    (6.5 * font_scale).round().max(4.0) as i8
                } else {
                    (10.0 * font_scale).round() as i8
                };
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(16, v_margin))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 32.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = if compact {
                                (1.4 * font_scale).max(0.8)
                            } else {
                                (2.2 * font_scale).max(1.2)
                            };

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
                    let layout = compute_poe_inventory_layout(
                        origin,
                        u,
                        set_two,
                        jewel_count,
                        set_two,
                        set_two,
                    );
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

                    // Optional Ring3 (`The Unseen Hand`) mirrors Amulet horizontally directly above Left Ring!
                    if let Some(ring3) = layout.ring3_rect {
                        assert!((ring3.left() - ring_l.left()).abs() < 0.01);
                        assert!((ring3.top() - amulet.top()).abs() < 0.01);
                        assert!(ring3.bottom() < ring_l.top());
                        for (name, r) in &layout.slots {
                            let inter = ring3.intersect(*r);
                            assert!(
                                inter.width() <= 0.01 || inter.height() <= 0.01,
                                "Ring3 overlapped {name}: {ring3:?} vs {r:?}"
                            );
                        }
                    }

                    // Optional Heist Trinket sits strictly left of the 5-Flask tray, centered vertically with flasks!
                    if let Some(trinket) = layout.trinket_rect {
                        assert!(trinket.right() < layout.flask_tray_rect.left());
                        assert!(trinket.left() >= layout.total_bounds.left() - 0.5);
                        assert!(trinket.top() > gloves.bottom());
                        assert!(
                            (trinket.center().y - layout.flask_tray_rect.center().y).abs() <= 1.0
                        );
                    }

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

        let mut prev_right_card_w = 0.0_f32;
        for size in [
            Vec2::new(
                crate::config::MIN_WINDOW_WIDTH,
                crate::config::MIN_WINDOW_HEIGHT,
            ),
            Vec2::new(
                crate::config::DEFAULT_WINDOW_WIDTH,
                crate::config::DEFAULT_WINDOW_HEIGHT,
            ),
            Vec2::new(1920.0, 1080.0),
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
            assert!(joined.contains("GEAR ESTIMATES"), "Missing Gear Estimates left card");
            assert!(joined.contains("Estimate Gear"), "Missing Estimate Gear button");
            assert!(joined.contains("Mageblood"), "Missing Mageblood row in Gear Estimates");
            assert!(joined.contains("Bramble Shroud"), "Missing Rare Body Armour row in Gear Estimates");
            assert!(
                !joined.contains("ITEM INSPECTOR")
                    && !joined.contains("EQUIPPED SKILL GEMS")
                    && !joined.contains("Sync Character"),
                "Redundant Character header card & docked cards should stay removed"
            );

            // Verify GEAR ESTIMATES and INVENTORY cards share exact equal top & bottom Y bounds
            let main_cards: Vec<egui::Rect> = last_shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r)
                        if r.fill == Color32::from_rgb(15, 18, 23)
                            && r.rect.height() > 300.0
                            && r.rect.width() > 250.0 =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .collect();
            assert!(
                main_cards.len() >= 2,
                "Expected both GEAR ESTIMATES and INVENTORY card frames at {:?}, got {:?}",
                size,
                main_cards
            );
            let left_card = main_cards
                .iter()
                .min_by(|a, b| a.left().total_cmp(&b.left()))
                .copied()
                .unwrap();
            let right_card = main_cards
                .iter()
                .max_by(|a, b| a.left().total_cmp(&b.left()))
                .copied()
                .unwrap();
            assert!(
                (left_card.top() - right_card.top()).abs() <= 0.5
                    && (left_card.bottom() - right_card.bottom()).abs() <= 0.5,
                "GEAR ESTIMATES ({:?}) and INVENTORY ({:?}) card vertical bounds must match at {:?}",
                left_card,
                right_card,
                size
            );
            assert!(
                (central_max.bottom() - left_card.bottom()).abs() <= 6.0
                    && (left_card.top() - central_max.top()).abs() <= 6.0,
                "Character cards must fill full vertical workspace with zero bottom/top dead space at {:?}: central={:?}, left={:?}, right={:?}",
                size,
                central_max,
                left_card,
                right_card
            );
            assert!(
                right_card.width() > prev_right_card_w,
                "INVENTORY card must scale up across larger fullscreen resolutions at {:?}: {} <= {}",
                size,
                right_card.width(),
                prev_right_card_w
            );
            prev_right_card_w = right_card.width();
        }

        // Verify expanding a Rare item row + rendering a live `GEAR UPGRADE DETECTED` banner
        // + active Trade API throttle countdown in top-right status produces zero overlapping text
        // even at minimum window size (1240x860)!
        let mut upgrade_state = state.clone();
        upgrade_state.busy_message = None;
        upgrade_state.sync_progress = None;
        upgrade_state.trade_busy_message = Some("Checking Trade: Ashes of the Stars...".to_string());
        upgrade_state.trade_quota = crate::rate_limit::QuotaSnapshot {
            rules: vec![(5, 5, 10), (14, 15, 60)],
            waiting_secs: 24.0,
            pacing_reason: Some("GGG 60s window".to_string()),
            total_requests_sent: 14,
            total_429s: 0,
        };
        upgrade_state.pending_gear_upgrades = std::sync::Arc::new(vec![
            crate::db::PendingGearUpgrade {
                item_id: "ashes_new_99".to_string(),
                item_kind: "gear".to_string(),
                slot_id: "Amulet".to_string(),
                slot_label: "Amulet".to_string(),
                name: "Ashes of the Stars".to_string(),
                base_type: "Onyx Amulet".to_string(),
                frame_type: 3,
                icon: String::new(),
                replaced_name: Some("Ashes of the Stars".to_string()),
            },
        ]);
        let rare_id = upgrade_state
            .character_unique_estimates
            .iter()
            .find(|e| e.name == "Bramble Shroud")
            .expect("Expected Rare Body Armour Bramble Shroud in Gear Estimates")
            .item_id
            .clone();
        app.char_ui.expanded_estimate_id = Some(rare_id);
        let mut expanded_shapes = Vec::new();
        for _ in 0..2 {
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
                    app.render_top_panels(ctx, &upgrade_state);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(BG_CANVAS)
                                .inner_margin(Margin::symmetric(20, 16)),
                        )
                        .show(ctx, |ui| {
                            app.render_character(ui, &upgrade_state);
                        });
                },
            );
            expanded_shapes = out.shapes;
        }
        let mut exp_texts: Vec<(String, egui::Rect)> = Vec::new();
        for cs in &expanded_shapes {
            if let egui::Shape::Text(t) = &cs.shape {
                let txt = t.galley.text().trim();
                if txt.is_empty() {
                    continue;
                }
                let vis = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                if vis.width() > 1.0 && vis.height() > 1.0 {
                    exp_texts.push((txt.to_string(), vis));
                }
            }
        }
        for i in 0..exp_texts.len() {
            for j in (i + 1)..exp_texts.len() {
                let inter = exp_texts[i].1.intersect(exp_texts[j].1);
                assert!(
                    inter.width() <= 2.0 || inter.height() <= 2.0,
                    "Overlapping text in expanded Gear Estimates drawer / upgrade banner: {:?} ({:?}) vs {:?} ({:?})",
                    exp_texts[i].0,
                    exp_texts[i].1,
                    exp_texts[j].0,
                    exp_texts[j].1
                );
            }
        }
        let exp_joined: String = exp_texts
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(exp_joined.contains("GEAR UPGRADE DETECTED"), "Missing Gear Upgrade prompt banner");
        assert!(exp_joined.contains("Ashes of the Stars"), "Missing upgraded item name in banner");
        assert!(exp_joined.contains("Self-Found"), "Missing Self-Found button in upgrade banner");
        assert!(exp_joined.contains("[Trade wait 24s]"), "Missing Trade throttle countdown badge in top-right bar");
        assert!(exp_joined.contains("waiting 24s for GGG 60s window"), "Missing Trade throttle status text in top-right bar");
        assert!(exp_joined.contains("Check Trade"), "Missing Check Trade button in expanded drawer");
        assert!(exp_joined.contains("Exact base"), "Missing Exact base toggle for Rare item");
        assert!(exp_joined.contains("Exact rolls"), "Missing Exact rolls toolbar toggle");
        assert!(exp_joined.contains("Exact"), "Missing per-mod Exact toggle");
        assert!(exp_joined.contains("Set Cost"), "Missing inline Set Cost button in drawer");
        assert!(exp_joined.contains("Energy Shield (Q20):"), "Missing auto-checked Q20 ES defence row");

        // Verify switching to the Gems sub-tab renders ACTIVE GEMS / SUPPORT GEMS groups,
        // queued snapshot indicator, expanded gem level/quality drawer, and ZERO overlapping text!
        let mut gem_tab_state = state.clone();
        gem_tab_state.char_snapshot_queued = true;
        gem_tab_state.queued_gear_snapshot_events = 2;
        app.char_ui.estimates_tab = CharacterEstimatesTab::Gems;
        let active_gem_id = gem_tab_state
            .character_gem_estimates
            .iter()
            .find(|e| e.name == "Penance Brand of Dissipation")
            .expect("Expected Penance Brand of Dissipation in character_gem_estimates")
            .item_id
            .clone();
        app.char_ui.expanded_estimate_id = Some(active_gem_id);
        let mut gem_tab_shapes = Vec::new();
        for _ in 0..2 {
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
                    app.render_top_panels(ctx, &gem_tab_state);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(BG_CANVAS)
                                .inner_margin(Margin::symmetric(20, 16)),
                        )
                        .show(ctx, |ui| {
                            app.render_character(ui, &gem_tab_state);
                        });
                },
            );
            gem_tab_shapes = out.shapes;
        }
        let mut gem_tab_texts: Vec<(String, egui::Rect)> = Vec::new();
        for cs in &gem_tab_shapes {
            if let egui::Shape::Text(t) = &cs.shape {
                let txt = t.galley.text().trim();
                if txt.is_empty() {
                    continue;
                }
                let vis = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                if vis.width() > 1.0 && vis.height() > 1.0 {
                    gem_tab_texts.push((txt.to_string(), vis));
                }
            }
        }
        for i in 0..gem_tab_texts.len() {
            for j in (i + 1)..gem_tab_texts.len() {
                let inter = gem_tab_texts[i].1.intersect(gem_tab_texts[j].1);
                assert!(
                    inter.width() <= 2.0 || inter.height() <= 2.0,
                    "Overlapping text in Gems Estimates sub-tab: {:?} ({:?}) vs {:?} ({:?})",
                    gem_tab_texts[i].0,
                    gem_tab_texts[i].1,
                    gem_tab_texts[j].0,
                    gem_tab_texts[j].1
                );
            }
        }
        let gem_tab_joined: String = gem_tab_texts
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(gem_tab_joined.contains("GEM ESTIMATES"), "Missing GEM ESTIMATES header");
        assert!(gem_tab_joined.contains("Estimate Gems"), "Missing Estimate Gems action button");
        assert!(gem_tab_joined.contains("Queued (2) -> next snapshot"), "Missing queued snapshot badge");
        assert!(gem_tab_joined.contains("ACTIVE GEMS (4)"), "Missing ACTIVE GEMS section header; got:\n{gem_tab_joined}");
        assert!(gem_tab_joined.contains("Penance Brand of Dissipation"), "Missing active gem row");
        assert!(gem_tab_joined.contains("Gem Level: 21"), "Missing Gem Level filter in expanded gem drawer");
        assert!(gem_tab_joined.contains("Quality: +20%"), "Missing Gem Quality filter in expanded gem drawer");

        // Collapsed Gems view shows BOTH Active and Support sections cleanly together
        app.char_ui.expanded_estimate_id = None;
        let collapsed_gems_out = ctx.run(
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
                app.render_top_panels(ctx, &gem_tab_state);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(BG_CANVAS)
                            .inner_margin(Margin::symmetric(20, 16)),
                    )
                    .show(ctx, |ui| {
                        app.render_character(ui, &gem_tab_state);
                    });
            },
        );
        let collapsed_gems_txt: String = collapsed_gems_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some(t.galley.text().trim()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            collapsed_gems_txt.contains("ACTIVE GEMS (4)")
                && collapsed_gems_txt.contains("SUPPORT GEMS (7)")
                && collapsed_gems_txt.contains("Enlighten Support"),
            "Collapsed Gems sub-tab must display ACTIVE GEMS, SUPPORT GEMS, and Enlighten Support; got:\n{collapsed_gems_txt}"
        );
        app.char_ui.estimates_tab = CharacterEstimatesTab::Gear;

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

        // Verify an ultra-tall Vaal Hybrid Gem (`Cold Snap of Power` + `Vaal Cold Snap`) widens
        // horizontally and scales smoothly so even its VERY BOTTOM line fits strictly inside the
        // Character tab bounds at minimum window height (`1240x860`) with ZERO clipping!
        let mut tall_state = state.clone();
        let mut tall_snap = (*tall_state.character_gear.clone().expect("gear")).clone();
        tall_snap.has_third_ring_slot = true;
        if let Some(body) = tall_snap
            .equipped
            .iter_mut()
            .find(|i| i.inventory_id == "BodyArmour")
        {
            body.tooltip
                .implicit_mods
                .push("+2 to Level of Socketed AoE Gems".to_string());
            body.socketed_items[0] = CharacterItem {
                id: "gem_csop".to_string(),
                name: "Vaal Cold Snap".to_string(),
                type_line: "Vaal Cold Snap".to_string(),
                base_type: "Vaal Cold Snap".to_string(),
                frame_type: 4,
                ilvl: 0,
                w: 1,
                h: 1,
                x: 0,
                y: 0,
                inventory_id: String::new(),
                corrupted: true,
                twice_corrupted: true,
                identified: true,
                mirrored: false,
                split: false,
                fractured: false,
                synthesised: false,
                is_relic: false,
                searing: false,
                tangled: false,
                influences: Vec::new(),
                sockets: Vec::new(),
                links: 0,
                socket_index: Some(0),
                gem_colour: "I".to_string(),
                is_support: false,
                is_abyss_jewel: false,
                gem_level: Some(21),
                gem_quality: Some(20),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData {
                    display_title_override: "Cold Snap of Power".to_string(),
                    properties: vec![
                        "Critical, Spell, AoE, Duration, Vaal, Cold".into(),
                        "Level: 21 (Max)".into(),
                        "Cost: 21 Mana".into(),
                        "Cooldown Time: 3.00 sec".into(),
                        "Cast Time: 0.60 sec".into(),
                        "Critical Strike Chance: 10.00%".into(),
                        "Effectiveness of Added Damage: 390%".into(),
                        "Quality: +20%".into(),
                    ],
                    requirements: vec!["Requires Level 72, 70 Dex, 100 Int".into()],
                    sec_descr_text: "Creates a sudden burst of cold in a targeted area, damaging enemies. The cooldown can be bypassed by expending a Power Charge.".into(),
                    explicit_mods: vec![
                        "Deals 1952 to 2927 Cold Damage".into(),
                        "25% chance to Freeze enemies".into(),
                        "70% chance to gain a Power Charge on Critical Strike".into(),
                        "Burst Base radius is 2.5 metres".into(),
                    ],
                    hybrid_title: "Vaal Cold Snap".into(),
                    hybrid_properties: vec![
                        "Souls Per Use: 25".into(),
                        "Can Store 2 Uses".into(),
                        "Soul Gain Prevention: 5 sec".into(),
                        "Cast Time: 0.80 sec".into(),
                        "Critical Strike Chance: 7.50%".into(),
                        "Effectiveness of Added Damage: 420%".into(),
                    ],
                    hybrid_sec_descr: "Creates a sudden burst of cold around you, damaging enemies. This also creates a chilling area around you which expands and deals cold damage over time to surrounding enemies in addition to chilling them. Enemies that die while in the area grant Frenzy Charges, and you will passively gain Frenzy Charges while there are enemies in the area.".into(),
                    hybrid_explicit_mods: vec![
                        "Deals 2111 to 3167 Cold Damage".into(),
                        "Base duration is 4.00 seconds".into(),
                        "Deals 4142.2 Base Cold Damage per second".into(),
                        "Modifiers to Spell Damage apply to this Skill's Damage Over Time effect".into(),
                        "Modifiers to Skill Effect Duration also apply to this Skill's Soul Gain Prevention".into(),
                        "Always Freezes enemies".into(),
                        "20% more Effect of Chill".into(),
                        "Base radius is 3.2 metres".into(),
                        "Base secondary radius is 2 metres".into(),
                        "Base tertiary radius is 3.6 metres".into(),
                        "Gain a Frenzy Charge when an Enemy Dies while in this Skill's Area".into(),
                        "Every second, gain a Frenzy Charge if an Enemy is in this Skill's Area".into(),
                    ],
                    descr_text: "Place into an item socket to gain this skill. Right click to remove from a socket.".into(),
                    twice_corrupted: true,
                    ..Default::default()
                },
                socketed_items: Vec::new(),
            };
        }
        tall_state.character_gear = Some(std::sync::Arc::new(tall_snap));
        app.char_ui.test_hover_override = Some((
            CharItemRef::Socketed {
                slot: "BodyArmour".to_string(),
                index: 0,
            },
            anchor,
        ));
        let mut csop_tab_rect = egui::Rect::NOTHING;
        let mut csop_shapes = Vec::new();
        for _ in 0..5 {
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
                    app.render_top_panels(ctx, &tall_state);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(BG_CANVAS)
                                .inner_margin(Margin::symmetric(20, 16)),
                        )
                        .show(ctx, |ui| {
                            csop_tab_rect = ui.max_rect();
                            app.render_character(ui, &tall_state);
                        });
                },
            );
            csop_shapes = out.shapes;
        }
        let footer_needle = "Place into an item socket to gain this skill.";
        let footer_rect = csop_shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().contains(footer_needle) => {
                    Some(cs.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("Expected Cold Snap of Power bottom footer line to be rendered");
        assert!(
            footer_rect.bottom() <= csop_tab_rect.bottom() + 2.0,
            "Cold Snap of Power bottom line clipped/escaped at 1240x860: {:?} vs tab {:?}",
            footer_rect,
            csop_tab_rect
        );
        assert!(
            app.char_ui.hover_tooltip_width >= 600.0,
            "Expected tall Vaal gem tooltip to expand horizontally like in-game PoE, got width {}",
            app.char_ui.hover_tooltip_width
        );

        // Verify exact symmetric outer margins (`left == right == 20px`, `bottom == 16px`) even
        // when 24 gear rows overflow vertically and activate the non-floating scrollbar gutter!
        app.char_ui.test_hover_override = None;
        let mut many_state = state.clone();
        let mut many_gear = (*many_state.character_unique_estimates).clone();
        while !many_gear.is_empty() && many_gear.len() < 24 {
            let mut extra = many_gear[many_gear.len() % 3].clone();
            extra.item_id = format!("overflow_item_{}", many_gear.len());
            many_gear.push(extra);
        }
        many_state.character_unique_estimates = std::sync::Arc::new(many_gear);
        let card_fill = Color32::from_rgb(15, 18, 23);
        for (win_w, win_h) in [(1719.0_f32, 999.0_f32), (1920.0, 1080.0), (1280.0, 860.0)] {
            let mut m_shapes = Vec::new();
            for _ in 0..2 {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(win_w, win_h),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        app.render_top_panels(ctx, &many_state);
                        egui::CentralPanel::default()
                            .frame(
                                egui::Frame::new()
                                    .fill(BG_CANVAS)
                                    .inner_margin(Margin::symmetric(20, 16)),
                            )
                            .show(ctx, |ui| {
                                app.render_character(ui, &many_state);
                            });
                    },
                );
                m_shapes = out.shapes;
            }
            let mut card_rects = Vec::new();
            fn find_card_rects(shape: &egui::Shape, target: Color32, out: &mut Vec<egui::Rect>) {
                match shape {
                    egui::Shape::Rect(r)
                        if r.fill == target && r.rect.width() >= 250.0 && r.rect.height() >= 250.0 =>
                    {
                        out.push(r.rect);
                    }
                    egui::Shape::Vec(v) => {
                        for s in v {
                            find_card_rects(s, target, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &m_shapes {
                find_card_rects(&cs.shape, card_fill, &mut card_rects);
            }
            assert_eq!(
                card_rects.len(),
                2,
                "Expected exactly 2 outer Character cards at {win_w}x{win_h}, got {:?}",
                card_rects
            );
            card_rects.sort_by(|a, b| a.left().total_cmp(&b.left()));
            let left_card = card_rects[0];
            let right_card = card_rects[1];
            let left_margin = left_card.left();
            let right_margin = win_w - right_card.right();
            let bottom_margin_l = win_h - left_card.bottom();
            let bottom_margin_r = win_h - right_card.bottom();
            assert!(
                (left_margin - 20.0).abs() <= 1.0 && (right_margin - 20.0).abs() <= 1.0,
                "Character outer left/right margins must both equal 20px at {win_w}x{win_h}: left={left_margin}, right={right_margin} (left_card={left_card:?}, right_card={right_card:?})"
            );
            assert!(
                (bottom_margin_l - 16.0).abs() <= 1.0 && (bottom_margin_r - 16.0).abs() <= 1.0,
                "Character outer bottom margins must both equal 16px at {win_w}x{win_h}: left_bot={bottom_margin_l}, right_bot={bottom_margin_r}"
            );
        }
    }

    #[test]
    fn truncate_chars_ellipsis_handles_multibyte_utf8_cleanly() {
        // Multi-byte UTF-8 characters (`ö`, `ä`, CJK) at truncation boundaries must never panic
        assert_eq!(truncate_chars_ellipsis("Mjölner", 8, 6, ".."), "Mjölner");
        assert_eq!(
            truncate_chars_ellipsis("Doppelgänger Guise", 14, 11, "..."),
            "Doppelgänge..."
        );
        assert_eq!(
            truncate_chars_ellipsis("フラッシュフラスコテスト", 10, 8, "..."),
            "フラッシュフラス..."
        );
    }

    #[test]
    fn viscera_subtab_renders_estimates_drawer_and_floating_tooltip_without_overlap() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = crate::ui::tests::make_test_app();
        app.active_tab = NavTab::Character;
        app.char_ui.estimates_tab = CharacterEstimatesTab::Viscera;

        let visc_head = CharacterItem {
            id: "visc_h1".into(),
            name: "Greater Shaper's Head".into(),
            type_line: "Greater Shaper's Head".into(),
            base_type: "Greater Shaper's Head".into(),
            frame_type: 15,
            ilvl: 85,
            w: 1,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: "VisceraHead".into(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: crate::poe_api::ItemTooltipData {
                properties: vec!["Head".into()],
                implicit_mods: vec!["Utility Flasks gain 2 Charges every 3 seconds".into()],
                descr_text: "Take this to the Wickerman in a town or hideout to attach it.".into(),
                ..Default::default()
            },
            socketed_items: Vec::new(),
        };

        let mut prices = crate::pricing::PriceTable {
            divine_chaos: 190.0,
            ..Default::default()
        };
        prices.by_name.insert(
            "greater shaper's head".into(),
            vec![crate::pricing::PriceEntry {
                name: "Greater Shaper's Head".into(),
                category: "Viscera".into(),
                variant: "Utility Flasks gain # Charges every # seconds".into(),
                chaos: 950.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );

        {
            let mut st = app.handle.state.lock();
            st.poesessid_configured = true;
            st.config.account_name = "Exile#1234".to_string();
            st.config.character_name = "StormBrandExile".to_string();
            if let Some(gear) = st.character_gear.as_mut() {
                let snap = std::sync::Arc::make_mut(gear);
                snap.viscera = vec![visc_head];
                let ests = crate::trade_pricing::build_initial_character_viscera_estimates(
                    snap, &prices,
                );
                st.character_viscera_estimates = std::sync::Arc::new(ests);
            }
        }
        app.char_ui.expanded_estimate_id = Some("visc_h1".into());
        app.char_ui.test_hover_override = Some((
            CharItemRef::Viscera(0),
            egui::Rect::from_min_size(egui::pos2(36.0, 220.0), Vec2::new(360.0, 54.0)),
        ));

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1280.0, 820.0),
            )),
            ..Default::default()
        };
        let mut texts: Vec<(String, egui::Rect)> = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(raw.clone(), |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    let state = app.handle.state.lock().clone();
                    app.render_character(ui, &state);
                });
            });
            texts.clear();
            fn walk_text(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => {
                        out.push((t.galley.text().to_string(), t.visual_bounding_rect()));
                    }
                    egui::Shape::Vec(v) => {
                        for c in v {
                            walk_text(c, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out.shapes {
                walk_text(&cs.shape, &mut texts);
            }
        }

        let has = |needle: &str| texts.iter().any(|(t, _)| t.contains(needle));
        assert!(has("VISCERA ESTIMATES"), "Expected VISCERA ESTIMATES header");
        assert!(has("Estimate Viscera"), "Expected Estimate Viscera batch button");
        assert!(has("Viscera (1)"), "Expected Viscera (1) sub-tab pill");
        assert!(has("Exact base"), "Expected Exact base checkbox inside Viscera drawer");
        assert!(has("Check Trade"), "Expected Check Trade button inside Viscera drawer");
        assert!(
            !has("Non-corrupted") && !has("Non-corr"),
            "Viscera drawer must hide Non-corrupted toggle"
        );
        assert!(
            has("Utility Flasks gain 2 Charges every 3 seconds"),
            "Expected floating PoE Viscera tooltip implicit text"
        );
        assert!(
            has("Take this to the Wickerman"),
            "Expected floating PoE Viscera tooltip description text"
        );

        // Verify the 3 sub-tab pills do not horizontally overlap each other
        let gear_pill = texts.iter().find(|(t, _)| t.starts_with("Gear (")).unwrap().1;
        let gems_pill = texts.iter().find(|(t, _)| t.starts_with("Gems (")).unwrap().1;
        let visc_pill = texts.iter().find(|(t, _)| t.starts_with("Viscera (")).unwrap().1;
        assert!(
            gear_pill.right() < gems_pill.left() && gems_pill.right() < visc_pill.left(),
            "Sub-tab labels must sit cleanly left-to-right without overlap: gear={gear_pill:?}, gems={gems_pill:?}, visc={visc_pill:?}"
        );
        assert!(
            has("GGG OAuth 2.1"),
            "Expected live auto-sync GGG OAuth 2.1 roadmap note in Viscera sub-tab"
        );

        // Verify searchable Viscera dropdown renders cleanly when typing a query (2 passes for egui::Area sizing)
        {
            let mut st = app.handle.state.lock();
            st.prices = std::sync::Arc::new(prices);
        }
        app.char_ui.viscera_input = "shaper".to_string();
        app.char_ui.viscera_dropdown_open = true;
        let mut dd_texts: Vec<String> = Vec::new();
        for _ in 0..2 {
            let out_dd = ctx.run(raw.clone(), |c| {
                egui::CentralPanel::default().show(c, |ui| {
                    let state = app.handle.state.lock().clone();
                    app.render_character(ui, &state);
                });
            });
            dd_texts.clear();
            fn walk_dd(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => {
                        for c in v {
                            walk_dd(c, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in &out_dd.shapes {
                walk_dd(&cs.shape, &mut dd_texts);
            }
        }
        assert!(
            dd_texts.iter().any(|t| t == "Head"),
            "Expected Head slot badge in Viscera search dropdown"
        );
        assert!(
            dd_texts
                .iter()
                .any(|t| t.contains("Utility Flasks gain # Charges")),
            "Expected ninja variant subtitle in Viscera search dropdown, got: {dd_texts:?}"
        );

        // Verify Ctrl+V in-game Viscera paste is intercepted immediately and closes dropdown
        let mut paste_raw = raw.clone();
        paste_raw.events.push(egui::Event::Paste(
            "Item Class: Viscera\nGreater Gladiator's Heart\n--------\nTorso\n--------\nItem Level: 75\n--------\n+6 to Maximum Rage\n--------\nTake this to the Wickerman in a town or hideout to attach it.".to_string(),
        ));
        let _ = ctx.run(paste_raw, |c| {
            egui::CentralPanel::default().show(c, |ui| {
                let state = app.handle.state.lock().clone();
                app.render_character(ui, &state);
            });
        });
        assert!(
            app.char_ui.viscera_input.is_empty(),
            "Intercepted Ctrl+V Viscera paste must clear the input box"
        );
        assert!(
            !app.char_ui.viscera_dropdown_open,
            "Intercepted Ctrl+V Viscera paste must close the dropdown"
        );
        assert!(
            app.char_ui.viscera_local_notice.is_none(),
            "Valid pasted Viscera must not raise a local error notice"
        );
    }
}
