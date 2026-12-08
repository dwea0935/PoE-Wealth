use chrono::{Local, Utc};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText,
    Stroke, Vec2,
};
use egui_extras::{Column, TableBuilder};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::config::{
    default_currency_rate_pairs, guess_client_log_path, save_window_ini, AppConfig,
    CurrencyRatePair, WindowGeometry,
};
use crate::goals::{estimate_goal_eta, format_eta_hours, GoalHistoryPoint, TrackedGoal};
use crate::icons::{
    official_stash_tab_icon_url, IconCache, POE_DIV_CARD_FRAME_URL, POE_DIV_CARD_SEP_URL,
};
use crate::pricing::{format_chaos_or_div, format_rate_value};
use crate::tracker::{NetWorthPoint, PricedItemRow, TrackerCommand, TrackerHandle, TrackerState};

#[path = "character_ui.rs"]
mod character_ui;

// Restrained obsidian / financial-terminal palette (zero neon, zero emoji)
const BG_CANVAS: Color32 = Color32::from_rgb(11, 13, 17);
const BG_RAIL: Color32 = Color32::from_rgb(16, 19, 25);
const BG_CARD: Color32 = Color32::from_rgb(21, 25, 33);
const BG_CARD_ALT: Color32 = Color32::from_rgb(17, 21, 28);
const BG_INPUT: Color32 = Color32::from_rgb(12, 15, 20);
const BG_HOVER: Color32 = Color32::from_rgb(29, 34, 46);
const BG_HOVER_BLUE: Color32 = Color32::from_rgb(20, 27, 40);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(35, 41, 54);
const BORDER_STRONG: Color32 = Color32::from_rgb(56, 65, 84);

const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 239, 244);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 160, 180);
const TEXT_MUTED: Color32 = Color32::from_rgb(96, 107, 128);

const ACCENT_GOLD: Color32 = Color32::from_rgb(212, 169, 91);
const ACCENT_GOLD_DIM: Color32 = Color32::from_rgb(94, 76, 44);
const ACCENT_HOVER_BLUE: Color32 = Color32::from_rgb(86, 165, 255);
const ACCENT_GREEN: Color32 = Color32::from_rgb(78, 184, 137);
const ACCENT_RED: Color32 = Color32::from_rgb(217, 107, 107);
const ACCENT_AMBER: Color32 = Color32::from_rgb(217, 155, 78);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NavTab {
    Overview,
    Snapshots,
    Inventory,
    Goals,
    Character,
    Settings,
}

impl NavTab {
    fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Inventory => "stash",
            Self::Goals => "goals",
            Self::Snapshots => "snapshots",
            Self::Character => "character",
            Self::Settings => "settings",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Inventory => "Stash",
            Self::Goals => "Goals",
            Self::Snapshots => "Snapshots",
            Self::Character => "Character",
            Self::Settings => "Settings",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        match k.trim().to_ascii_lowercase().as_str() {
            "overview" => Some(Self::Overview),
            "stash" | "inventory" => Some(Self::Inventory),
            "goals" => Some(Self::Goals),
            "snapshots" => Some(Self::Snapshots),
            "character" => Some(Self::Character),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }

    fn order_from_keys(raw: &[String]) -> Vec<Self> {
        crate::config::normalize_tab_order(raw)
            .into_iter()
            .filter_map(|k| Self::from_key(&k))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    Name,
    Category,
    Source,
    Quantity,
    Unit,
    Total,
    Change7d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CurrencyUnit {
    Divine,
    Chaos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnapshotDiffTab {
    ItemFlow,
    PriceChanges,
    GearUpgrades,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangelogTab {
    Changelog,
    TechnicalReview,
}

impl ChangelogTab {
    fn label(self) -> &'static str {
        match self {
            Self::Changelog => "Changelog",
            Self::TechnicalReview => "Technical Review",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolicyTab {
    Privacy,
    CodeSigning,
}

impl PolicyTab {
    fn label(self) -> &'static str {
        match self {
            Self::Privacy => "Privacy Policy",
            Self::CodeSigning => "Code Signing",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ModalScrollAnim {
    initialized: bool,
    last_offset: f32,
    last_active_time: f64,
    alpha: f32,
    dragging: bool,
    drag_grab_offset_y: f32,
    drag_target: Option<f32>,
}

#[derive(Debug, Clone)]
struct GoalSearchItem {
    name: String,
    variant: String,
    category: String,
    name_lower: String,
    variant_lower: String,
    icon: String,
    chaos: f64,
}

pub struct PoeWealthApp {
    handle: TrackerHandle,
    active_tab: NavTab,
    chart_unit: CurrencyUnit,
    table_unit: CurrencyUnit,
    search_query: String,
    filter_tab_id: Option<String>,
    filter_category: String,
    sort_col: SortColumn,
    sort_desc: bool,
    selected_snapshot_id: Option<i64>,
    pending_scroll_to_snapshot_id: Option<i64>,
    jumped_snapshot_highlight: Option<(i64, Instant)>,
    snapshot_diff_tab: SnapshotDiffTab,
    gear_upgrades_all_history: bool,
    price_changes_show_filtered: bool,

    // Goals tab UI state (pre-indexed O(1)-alloc per-keystroke search + animated borderless dropdown)
    goal_search_query: String,
    goal_search_index: Vec<GoalSearchItem>,
    goal_search_index_stamp: Option<(chrono::DateTime<Utc>, usize)>,
    goal_search_last_query: String,
    goal_search_matches: Vec<usize>,
    goal_search_open: bool,
    goal_search_anim_h: f32,
    goal_search_highlight: usize,
    goal_search_anchor: egui::Pos2,
    goal_search_width: f32,
    goal_search_input_rect: egui::Rect,
    selected_goal_id: Option<i64>,
    pending_select_goal: Option<(String, String)>,
    goal_chart_unit: CurrencyUnit,
    goal_tooltip_heights: HashMap<(i64, u32), f32>,
    copied_goal_toast: Option<(i64, Instant)>,

    // Borderless character selector popup anchored under POE WEALTH
    char_picker_open: bool,
    char_picker_anchor: egui::Pos2,
    char_trigger_rect: egui::Rect,

    // Character equipment & tooltips tab state
    char_ui: character_ui::CharacterTabUiState,

    // Floating currency rate pair configurator popup anchored to the Overview Currency Rates card
    rates_picker_open: bool,
    rates_picker_anchor: egui::Pos2,
    rates_trigger_rect: egui::Rect,

    // Settings form draft state
    draft_cfg: AppConfig,
    draft_poesessid: String,
    show_poesessid: bool,
    settings_dirty: bool,
    disconnect_confirm: bool,
    settings_league_open: bool,
    open_settings_league_next_frame: bool,
    settings_league_rect: egui::Rect,
    settings_char_open: bool,
    settings_char_rect: egui::Rect,

    // Onboarding & account-reset sequence trackers synced from TrackerState
    last_onboarding_jump_seq: u64,
    last_account_reset_seq: u64,

    // Interactive Changelog (Changelog | Technical Review), Credits & Privacy/Code-Signing modals
    changelog_open: bool,
    changelog_tab: ChangelogTab,
    changelog_tab_anim_start: Instant,
    changelog_tab_lip_from: Option<(f32, f32)>,
    changelog_tab_last_bounds: Option<(f32, f32)>,
    credits_open: bool,
    privacy_open: bool,
    policy_tab: PolicyTab,
    policy_tab_anim_start: Instant,
    policy_tab_lip_from: Option<(f32, f32)>,
    policy_tab_last_bounds: Option<(f32, f32)>,
    modal_scroll_anims: HashMap<&'static str, ModalScrollAnim>,

    // Persisted window geometry (`~/.config/poe-wealth/config.ini`)
    window_geom: WindowGeometry,
    window_geom_dirty: bool,
    last_window_change: Instant,
    window_controls_rect: egui::Rect,

    // Disk-cached async Path of Exile item/currency icon textures
    icons: IconCache,

    // Smooth tab-switch micro-animation (140ms ease-out gold lip glide + subtle settle)
    // and persistent drag-and-drop folder tab ordering (`config.ini` `tab_order`)
    tab_order: Vec<NavTab>,
    tab_drag_tab: Option<NavTab>,
    tab_drag_active: bool,
    tab_drag_start_x: f32,
    tab_drag_grab_x: f32,
    tab_x_smooth: HashMap<NavTab, f32>,
    tab_anim_start: Instant,
    tab_lip_from: Option<(f32, f32)>,
    tab_last_bounds: Option<(f32, f32)>,

    // Smooth 165ms cross-dissolve ("diffusion") inside stationary detail cards for Goals, Stash & Bag, and Snapshots
    goal_dissolve: PanelDissolve<i64>,
    inv_dissolve: PanelDissolve<String>,
    snap_dissolve: PanelDissolve<i64>,

    // Smooth vertical divider height glide in Goals when switching between short currencies and tall gems
    goal_top_h_smooth: Option<f32>,
    goal_last_avail_h: f32,

    // Smooth, taut progress bar interpolation during stash tab syncing (not choppy, not mushy)
    sync_bar_frac: f32,
    sync_bar_active: bool,

    // 3-second hold-to-inspect authentic PoE item tooltip in the Stash tab
    stash_hover_key: Option<String>,
    stash_hover_since: Instant,
    stash_hover_pos: egui::Pos2,
    stash_hover_size: Vec2,

    // Cached Stash filter/sort indices + categories (avoids O(N log N) re-filtering on 240 Hz frames)
    stash_cache_stamp: Option<(usize, Option<String>, String, String, SortColumn, bool)>,
    stash_filtered_indices: Vec<usize>,
    stash_filtered_sum: f64,
    stash_cat_items_ptr: usize,
    stash_cat_names: Vec<String>,

    // Tight damped smooth scroll + rubber-band edge overscroll per scrollable region
    scroll_feels: HashMap<&'static str, ScrollFeel>,

    // Virtualized Snapshots scroll viewport settle gate + deduplicated archive decompression requests
    snap_scroll_range: std::ops::Range<usize>,
    snap_scroll_changed_at: f64,
    snap_prefetched_range: Option<std::ops::Range<usize>>,
    snap_last_requested_id: Option<i64>,
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Gamma-correct premultiplied opacity scaling matching `egui::Painter::multiply_opacity`.
fn multiply_shape_opacity(shape: &mut egui::Shape, opacity: f32) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity >= 0.999 {
        return;
    }
    if opacity <= 0.001 {
        *shape = egui::Shape::Noop;
        return;
    }
    egui::epaint::shape_transform::adjust_colors(shape, move |color| {
        if *color != Color32::PLACEHOLDER {
            *color = color.gamma_multiply(opacity);
        }
    });
}

/// Smooth 165ms optical cross-dissolve ("diffusion") for stationary detail panes when switching
/// tracked items (`Goals`), stash tabs (`Stash & Bag`), or economy snapshots (`Snapshots`).
/// Outer card frames stay 100% solid and stationary (zero hopping or layout jolts) while the
/// previous content smoothly diffuses out as the new content blooms in.
#[derive(Debug, Clone)]
struct PanelDissolve<K: PartialEq> {
    start: Instant,
    last_key: Option<K>,
    /// Previous item's inner content shapes + card slot index, dissolved out (`alpha: 1 -> 0`).
    outgoing: Vec<(usize, egui::epaint::ClippedShape)>,
    /// Latest full-opacity snapshot of the current item, ready to become `outgoing` on switch.
    last_snapshot: Vec<(usize, egui::epaint::ClippedShape)>,
    /// Screen dimensions when `last_snapshot` was captured (clears ghosts on resize/maximize).
    last_screen: Vec2,
    /// Timestamp of last steady-state snapshot capture (throttles steady-state cloning to 4 Hz).
    last_capture_at: Option<Instant>,
}

impl<K: PartialEq> Default for PanelDissolve<K> {
    fn default() -> Self {
        Self {
            start: Instant::now() - Duration::from_secs(1),
            last_key: None,
            outgoing: Vec::new(),
            last_snapshot: Vec::new(),
            last_screen: Vec2::ZERO,
            last_capture_at: None,
        }
    }
}

impl<K: PartialEq> PanelDissolve<K> {
    const DURATION_SECS: f32 = 0.24;

    /// Records the active key and begins a staged 240ms dissolve strictly when switching from a
    /// previously displayed item/tab/snapshot to a different one.
    fn sync_key(&mut self, key: K) {
        match &self.last_key {
            Some(prev) if *prev == key => {}
            Some(_) => {
                self.outgoing = std::mem::take(&mut self.last_snapshot);
                self.last_capture_at = None;
                self.start = Instant::now();
                self.last_key = Some(key);
            }
            None => {
                self.last_capture_at = None;
                self.last_key = Some(key);
            }
        }
    }

    fn progress(&self) -> f32 {
        (self.start.elapsed().as_secs_f32() / Self::DURATION_SECS).clamp(0.0, 1.0)
    }

    /// Smooth 0 -> 1 blend factor for melting a newly clicked card's blue hover border into gold.
    fn selection_blend(&self, ctx: &egui::Context) -> f32 {
        let t = self.progress();
        if t < 1.0 {
            ctx.request_repaint();
            1.0 - (1.0 - t).powi(3)
        } else {
            1.0
        }
    }

    /// Staged exhale -> brief ~4-frame breath -> velvety cubic ease-out bloom curves:
    /// old content clears smoothly (`0..100ms`) before new content peaks (`62..240ms`), avoiding
    /// harsh 50/50 text collision while keeping stationary card frames rock-solid.
    fn dissolve_alphas(t: f32) -> (f32, f32) {
        let t = t.clamp(0.0, 1.0);
        let out_u = (1.0 - t / 0.42).clamp(0.0, 1.0);
        let out_alpha = out_u * out_u;
        let in_u = ((t - 0.26) / 0.74).clamp(0.0, 1.0);
        let in_alpha = 1.0 - (1.0 - in_u).powi(3);
        (out_alpha, in_alpha)
    }

    /// Captures full-opacity content snapshots and applies the staged dissolve across each
    /// `(start_idx, end_idx, clip_rect)` card content slot.
    fn apply(
        &mut self,
        ctx: &egui::Context,
        layer_id: egui::LayerId,
        slots: &[(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)],
    ) {
        let screen = ctx.screen_rect().size();
        if self.last_screen != Vec2::ZERO && (screen - self.last_screen).length() > 4.0 {
            self.outgoing.clear();
            self.last_capture_at = None;
        }
        self.last_screen = screen;

        let capture_slots =
            |pl: &egui::layers::PaintList, dst: &mut Vec<(usize, egui::epaint::ClippedShape)>| {
                dst.clear();
                let max_end = slots.iter().map(|&(_, e, _)| e.0).max().unwrap_or(0);
                let min_start = slots.iter().map(|&(s, _, _)| s.0).min().unwrap_or(0);
                if max_end <= min_start {
                    return;
                }
                for (idx, cs) in pl.all_entries().enumerate().skip(min_start) {
                    if idx >= max_end {
                        break;
                    }
                    for (slot_idx, &(start, end, _)) in slots.iter().enumerate() {
                        if idx >= start.0 && idx < end.0 {
                            dst.push((slot_idx, cs.clone()));
                        }
                    }
                }
            };

        let t = self.progress();
        if t >= 1.0 {
            self.outgoing.clear();
            let needs_capture = self.last_snapshot.is_empty()
                || self
                    .last_capture_at
                    .is_none_or(|ts| ts.elapsed() >= Duration::from_millis(250));
            if needs_capture {
                ctx.graphics(|g| {
                    if let Some(pl) = g.get(layer_id) {
                        capture_slots(pl, &mut self.last_snapshot);
                    }
                });
                self.last_capture_at = Some(Instant::now());
            }
            return;
        }

        ctx.request_repaint();

        // Capture full-opacity snapshot of the incoming item once before fading it, so rapid
        // back-to-back clicks (A -> B -> C within 50ms) dissolve cleanly from B -> C!
        if self.last_snapshot.is_empty() {
            ctx.graphics(|g| {
                if let Some(pl) = g.get(layer_id) {
                    capture_slots(pl, &mut self.last_snapshot);
                }
            });
            self.last_capture_at = Some(Instant::now());
        }

        let (out_alpha, in_alpha) = Self::dissolve_alphas(t);

        ctx.graphics_mut(|g| {
            if let Some(pl) = g.get_mut(layer_id) {
                if in_alpha < 0.995 {
                    for &(start, end, _) in slots {
                        for idx in start.0..end.0 {
                            pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                                multiply_shape_opacity(&mut cs.shape, in_alpha);
                            });
                        }
                    }
                }

                if out_alpha > 0.01 && !self.outgoing.is_empty() {
                    for (slot_idx, orig) in &self.outgoing {
                        let Some(&(_, _, slot_clip)) = slots.get(*slot_idx) else {
                            continue;
                        };
                        let clip = orig.clip_rect.intersect(slot_clip);
                        if clip.is_positive() {
                            let mut shape = orig.shape.clone();
                            multiply_shape_opacity(&mut shape, out_alpha);
                            pl.add(clip, shape);
                        }
                    }
                }
            }
        });
    }
}

fn next_shape_idx(ctx: &egui::Context, layer_id: egui::LayerId) -> egui::layers::ShapeIdx {
    ctx.graphics(|g| {
        g.get(layer_id)
            .map(|pl| pl.next_idx())
            .unwrap_or(egui::layers::ShapeIdx(0))
    })
}

/// Builds the whole-card background & ornate Path of Exile notched gold border shapes for an
/// active Goal row (beveled corner L-brackets, 45-degree corner chamfer notches, and subtle
/// top/bottom gilded crest pips).
fn build_poe_goal_frame_shapes(
    rect: egui::Rect,
    is_selected: bool,
    is_hovered: bool,
    sel_blend: f32,
) -> egui::Shape {
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(22);

    let fill = if is_selected {
        lerp_color(BG_HOVER_BLUE, Color32::from_rgb(31, 29, 24), sel_blend)
    } else if is_hovered {
        BG_HOVER_BLUE
    } else {
        Color32::from_rgb(23, 22, 20)
    };
    let border_col = if is_selected {
        lerp_color(ACCENT_HOVER_BLUE, ACCENT_GOLD, sel_blend)
    } else if is_hovered {
        ACCENT_HOVER_BLUE
    } else {
        Color32::from_rgb(156, 124, 66)
    };
    let notch_col = if is_selected {
        lerp_color(
            Color32::from_rgb(232, 192, 112),
            Color32::from_rgb(246, 208, 128),
            sel_blend,
        )
    } else if is_hovered {
        Color32::from_rgb(232, 192, 112)
    } else {
        ACCENT_GOLD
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
fn build_list_card_frame_shapes(
    rect: egui::Rect,
    is_selected: bool,
    is_hovered: bool,
    sel_blend: f32,
) -> egui::Shape {
    let fill = if is_selected {
        lerp_color(BG_HOVER_BLUE, BG_HOVER, sel_blend)
    } else if is_hovered {
        BG_HOVER_BLUE
    } else {
        BG_CARD_ALT
    };
    let (stroke_w, border) = if is_selected {
        (
            1.25_f32,
            lerp_color(ACCENT_HOVER_BLUE, ACCENT_GOLD, sel_blend),
        )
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

#[derive(Debug, Clone)]
struct ScrollFeel {
    last_rect: egui::Rect,
    offset_y: f32,
    target_y: f32,
    max_y: f32,
    /// Target overscroll tension in `-1.0..=1.0` (`+` = pulling down past top, `-` = pulling up past bottom).
    stretch_target: f32,
    /// Critically-damped smoothed overscroll stretch chasing `stretch_target` (C1 continuous in & out).
    stretch: f32,
    /// Buffered arrival momentum when a fast flick overshoots a boundary while `offset_y` is still gliding there.
    pending_impact: f32,
    start_shape_idx: egui::layers::ShapeIdx,
    initialized: bool,
}

impl Default for ScrollFeel {
    fn default() -> Self {
        Self {
            last_rect: egui::Rect::NOTHING,
            offset_y: 0.0,
            target_y: 0.0,
            max_y: 0.0,
            stretch_target: 0.0,
            stretch: 0.0,
            pending_impact: 0.0,
            start_shape_idx: egui::layers::ShapeIdx(0),
            initialized: false,
        }
    }
}

/// Rigid uniform post-paint rubber-band Y-translation (`dy` px) for scroll-body shapes.
/// Moves EVERY shape inside the scroll body together with its own `clip_rect` by the EXACT same
/// offset so row backgrounds, colored tab strips, icons, text, checkboxes, and 7d sparklines
/// stay 100% pixel-locked with zero detachment, zero internal clipping, and zero header/scrollbar drift.
fn apply_rigid_overscroll_y(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    start_idx: egui::layers::ShapeIdx,
    content_clip: egui::Rect,
    dy: f32,
) {
    if dy.abs() <= 0.05 {
        return;
    }
    let clip_margin = ctx.style().visuals.clip_rect_margin + 1.5;
    let delta = Vec2::new(0.0, dy);
    ctx.graphics_mut(|g| {
        if let Some(pl) = g.get_mut(layer_id) {
            let end_idx = pl.next_idx().0;
            for idx in start_idx.0..end_idx {
                pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                    // Every scroll-body shape (including TableBuilder striped row backgrounds and
                    // per-row painter_at strips) has its vertical clip_rect bounded within
                    // `content_clip.y_range() +/- clip_rect_margin`, whereas table headers sit
                    // above `content_clip.min.y` and ScrollArea's scrollbar uses the outer card's
                    // taller clip_rect.
                    let in_body_y = cs.clip_rect.min.y >= content_clip.min.y - clip_margin
                        && cs.clip_rect.max.y <= content_clip.max.y + clip_margin
                        && cs.clip_rect.max.y > content_clip.min.y + 0.5
                        && cs.clip_rect.min.y < content_clip.max.y - 0.5;
                    if !in_body_y {
                        return;
                    }
                    // Defensive guard in case a scrollbar ever shares the exact vertical clip rect
                    let vr = cs.shape.visual_bounding_rect();
                    if matches!(cs.shape, egui::Shape::Rect(_))
                        && vr.is_finite()
                        && vr.min.x >= content_clip.max.x - 10.0
                        && vr.width() <= 14.0
                        && vr.height() >= 20.0
                    {
                        return;
                    }
                    let y_bounds = egui::Rect::from_min_max(
                        egui::pos2(cs.clip_rect.min.x, content_clip.min.y),
                        egui::pos2(cs.clip_rect.max.x, content_clip.max.y),
                    );
                    cs.shape.translate(delta);
                    cs.clip_rect = cs.clip_rect.translate(delta).intersect(y_bounds);
                });
            }
        }
    });
}

impl ScrollFeel {
    fn begin(&mut self, ctx: &egui::Context, layer_id: egui::LayerId) -> Option<f32> {
        self.start_shape_idx = ctx.graphics(|g| {
            g.get(layer_id)
                .map(|pl| pl.next_idx())
                .unwrap_or(egui::layers::ShapeIdx(0))
        });

        // Non-scrollable viewports (everything already fits cleanly): never scroll, stretch, or override offset!
        if !self.initialized || self.max_y <= 1.0 {
            self.offset_y = 0.0;
            self.target_y = 0.0;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            return None;
        }

        let (hover_pos, raw_dy, pointer_down, dt) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.raw_scroll_delta.y,
                i.pointer.any_down(),
                // Cap dt to 33ms so waking from 0%-CPU idle never produces a harsh first-frame jump
                i.stable_dt.clamp(0.001, 0.033),
            )
        });

        let hovered = hover_pos.is_some_and(|p| self.last_rect.contains(p));
        let mut animating = false;

        if !pointer_down && hovered {
            // Always clear egui's multi-frame smooth_scroll_delta while hovered so ScrollArea never
            // double-scrolls or fights ScrollFeel's own smooth offset on frames after a fast flick!
            ctx.input_mut(|i| i.smooth_scroll_delta.y = 0.0);

            if raw_dy.abs() > 0.01 {
                let unclamped = self.target_y - raw_dy;
                self.target_y = unclamped.clamp(0.0, self.max_y);

                let at_top = self.offset_y <= 2.0 && raw_dy > 0.0;
                let at_bot = self.offset_y >= self.max_y - 2.0 && raw_dy < 0.0;

                if at_top || at_bot {
                    // Asymptotic rubber-band resistance: scrolling really fast saturates smoothly
                    // toward +/-1.0 instead of slamming or jerking!
                    let dir = if raw_dy > 0.0 { 1.0_f32 } else { -1.0_f32 };
                    let headroom = (1.0 - self.stretch_target.abs()).max(0.04);
                    let impulse = (raw_dy.abs() / 170.0).clamp(0.03, 0.28) * headroom;
                    self.stretch_target = (self.stretch_target + dir * impulse).clamp(-1.0, 1.0);
                    self.pending_impact = 0.0;
                } else if unclamped < -1.0 {
                    // Fast upward flick while still approaching top: buffer soft arrival impact (no teleport!)
                    let excess = ((-unclamped) / 240.0).clamp(0.08, 0.55);
                    self.pending_impact = self.pending_impact.max(excess);
                } else if unclamped > self.max_y + 1.0 {
                    // Fast downward flick while still approaching bottom: buffer soft arrival impact (no teleport!)
                    let excess = ((unclamped - self.max_y) / 240.0).clamp(0.08, 0.55);
                    self.pending_impact = self.pending_impact.min(-excess);
                } else {
                    // Reversing/scrolling freely inside bounds: smoothly bleed any residual tension
                    self.stretch_target *= 0.25;
                    self.pending_impact = 0.0;
                }
                animating = true;
            }
        }

        // Tight, smooth scroll travel (zero runaway inertia, zero teleport)
        if !pointer_down {
            let diff = self.target_y - self.offset_y;
            if diff.abs() > 0.25 {
                let alpha = 1.0 - (-dt / 0.030).exp();
                self.offset_y = (self.offset_y + diff * alpha).clamp(0.0, self.max_y);
                animating = true;
            } else if diff.abs() > 0.0 {
                self.offset_y = self.target_y;
            }

            // Release buffered fast-flick energy softly once offset_y actually arrives at the edge
            let arrived_at_edge = (self.pending_impact > 0.01 && self.offset_y <= 2.0)
                || (self.pending_impact < -0.01 && self.offset_y >= self.max_y - 2.0);
            if arrived_at_edge {
                let headroom = (1.0 - self.stretch_target.abs()).max(0.04);
                self.stretch_target =
                    (self.stretch_target + self.pending_impact * headroom).clamp(-1.0, 1.0);
                self.pending_impact = 0.0;
                animating = true;
            }
        }

        // Two-stage critically-damped elastic stretch (C1 smooth ramp-in AND smooth spring-back)
        if self.stretch_target.abs() > 0.001 {
            self.stretch_target *= (-dt / 0.068).exp();
            if self.stretch_target.abs() <= 0.001 {
                self.stretch_target = 0.0;
            }
        }
        if (self.stretch_target - self.stretch).abs() > 0.001 || self.stretch.abs() > 0.001 {
            let tau = if self.stretch_target.abs() > self.stretch.abs() {
                0.034
            } else {
                0.095
            };
            let alpha = 1.0 - (-dt / tau).exp();
            self.stretch += (self.stretch_target - self.stretch) * alpha;
            if self.stretch.abs() <= 0.002 && self.stretch_target == 0.0 {
                self.stretch = 0.0;
            } else {
                animating = true;
            }
        }

        if animating {
            ctx.request_repaint();
        }

        (!pointer_down && (animating || hovered)).then_some(self.offset_y)
    }

    fn end<R>(
        &mut self,
        ctx: &egui::Context,
        out: &egui::scroll_area::ScrollAreaOutput<R>,
        painter: &egui::Painter,
    ) {
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        self.last_rect = out.inner_rect;
        self.max_y = (out.content_size.y - out.inner_rect.height()).max(0.0);

        if self.max_y <= 1.0 {
            self.offset_y = 0.0;
            self.target_y = 0.0;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            self.initialized = true;
            return;
        }

        if !self.initialized || pointer_down {
            self.offset_y = out.state.offset.y.clamp(0.0, self.max_y);
            self.target_y = self.offset_y;
            self.stretch_target = 0.0;
            self.stretch = 0.0;
            self.pending_impact = 0.0;
            self.initialized = true;
        } else {
            self.target_y = self.target_y.clamp(0.0, self.max_y);
            self.offset_y = self.offset_y.clamp(0.0, self.max_y);
        }

        // Pure post-paint rigid rubber-band overscroll + subtle translucent edge tension glow:
        // Moves every row background, colored tab strip, icon, text, checkbox, and sparkline
        // together with its clip_rect by the exact same dy (zero detachment, zero layout reflow!).
        let intensity = self.stretch.abs();
        if intensity > 0.002 && out.inner_rect.width() > 20.0 && out.inner_rect.height() > 20.0 {
            let layer_id = painter.layer_id();
            let content_clip = out.inner_rect;
            let dy = self.stretch * 14.0;
            apply_rigid_overscroll_y(ctx, layer_id, self.start_shape_idx, content_clip, dy);

            let alpha = (intensity * 85.0).clamp(0.0, 85.0) as u8;
            let glow = Color32::from_rgba_unmultiplied(212, 169, 91, alpha);
            let h = 1.5 + 2.0 * intensity;
            let edge_rect = if self.stretch > 0.0 {
                egui::Rect::from_min_size(content_clip.min, Vec2::new(content_clip.width(), h))
            } else {
                egui::Rect::from_min_size(
                    egui::pos2(content_clip.left(), content_clip.bottom() - h),
                    Vec2::new(content_clip.width(), h),
                )
            };
            painter.rect_filled(edge_rect, CornerRadius::same(1), glow);
        }
    }
}

impl PoeWealthApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        handle: TrackerHandle,
        window_geom: WindowGeometry,
    ) -> Self {
        install_crisp_fonts(&cc.egui_ctx);
        apply_obsidian_theme(&cc.egui_ctx);
        handle.set_repaint_ctx(cc.egui_ctx.clone());
        let icons = IconCache::new();
        icons.set_repaint_ctx(cc.egui_ctx.clone());

        let (draft_cfg, has_sess, init_onboard_seq, init_reset_seq) = {
            let g = handle.state.lock();
            (
                g.config.clone(),
                g.poesessid_configured,
                g.onboarding_jump_to_stash_seq,
                g.account_reset_seq,
            )
        };
        let initial_tab = if has_sess && !draft_cfg.account_name.is_empty() {
            NavTab::Overview
        } else {
            NavTab::Settings
        };

        let tab_order = NavTab::order_from_keys(&window_geom.tab_order);
        Self {
            handle,
            active_tab: initial_tab,
            chart_unit: CurrencyUnit::Divine,
            table_unit: CurrencyUnit::Divine,
            search_query: String::new(),
            filter_tab_id: None,
            filter_category: "All".to_string(),
            sort_col: SortColumn::Total,
            sort_desc: true,
            selected_snapshot_id: None,
            pending_scroll_to_snapshot_id: None,
            jumped_snapshot_highlight: None,
            snapshot_diff_tab: SnapshotDiffTab::ItemFlow,
            gear_upgrades_all_history: false,
            price_changes_show_filtered: false,
            goal_search_query: String::new(),
            goal_search_index: Vec::new(),
            goal_search_index_stamp: None,
            goal_search_last_query: String::new(),
            goal_search_matches: Vec::new(),
            goal_search_open: false,
            goal_search_anim_h: 0.0,
            goal_search_highlight: 0,
            goal_search_anchor: egui::Pos2::ZERO,
            goal_search_width: 264.0,
            goal_search_input_rect: egui::Rect::NOTHING,
            selected_goal_id: None,
            pending_select_goal: None,
            goal_chart_unit: CurrencyUnit::Divine,
            goal_tooltip_heights: HashMap::new(),
            copied_goal_toast: None,
            char_picker_open: false,
            char_picker_anchor: egui::Pos2::ZERO,
            char_trigger_rect: egui::Rect::NOTHING,
            char_ui: character_ui::CharacterTabUiState::default(),
            rates_picker_open: false,
            rates_picker_anchor: egui::Pos2::ZERO,
            rates_trigger_rect: egui::Rect::NOTHING,
            draft_cfg,
            draft_poesessid: String::new(),
            show_poesessid: false,
            settings_dirty: false,
            disconnect_confirm: false,
            settings_league_open: false,
            open_settings_league_next_frame: false,
            settings_league_rect: egui::Rect::NOTHING,
            settings_char_open: false,
            settings_char_rect: egui::Rect::NOTHING,
            last_onboarding_jump_seq: init_onboard_seq,
            last_account_reset_seq: init_reset_seq,
            changelog_open: false,
            changelog_tab: ChangelogTab::Changelog,
            changelog_tab_anim_start: Instant::now() - Duration::from_secs(1),
            changelog_tab_lip_from: None,
            changelog_tab_last_bounds: None,
            credits_open: false,
            privacy_open: false,
            policy_tab: PolicyTab::Privacy,
            policy_tab_anim_start: Instant::now() - Duration::from_secs(1),
            policy_tab_lip_from: None,
            policy_tab_last_bounds: None,
            modal_scroll_anims: HashMap::new(),
            window_geom,
            window_geom_dirty: false,
            last_window_change: Instant::now(),
            window_controls_rect: egui::Rect::NOTHING,
            icons,
            tab_order,
            tab_drag_tab: None,
            tab_drag_active: false,
            tab_drag_start_x: 0.0,
            tab_drag_grab_x: 0.0,
            tab_x_smooth: HashMap::new(),
            tab_anim_start: Instant::now() - Duration::from_secs(1),
            tab_lip_from: None,
            tab_last_bounds: None,
            goal_dissolve: PanelDissolve::default(),
            inv_dissolve: PanelDissolve::default(),
            snap_dissolve: PanelDissolve::default(),
            goal_top_h_smooth: None,
            goal_last_avail_h: 0.0,
            sync_bar_frac: 0.0,
            sync_bar_active: false,
            stash_hover_key: None,
            stash_hover_since: Instant::now(),
            stash_hover_pos: egui::Pos2::ZERO,
            stash_hover_size: Vec2::new(336.0, 220.0),
            stash_cache_stamp: None,
            stash_filtered_indices: Vec::new(),
            stash_filtered_sum: 0.0,
            stash_cat_items_ptr: 0,
            stash_cat_names: Vec::new(),
            scroll_feels: HashMap::new(),
            snap_scroll_range: 0..0,
            snap_scroll_changed_at: 0.0,
            snap_prefetched_range: None,
            snap_last_requested_id: None,
        }
    }

    fn track_window_geometry(&mut self, ctx: &egui::Context) {
        let (inner_rect, outer_rect, maximized, minimized, screen_rect) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.inner_rect,
                vp.outer_rect,
                vp.maximized.unwrap_or(false),
                vp.minimized.unwrap_or(false),
                i.screen_rect,
            )
        });
        if minimized {
            return;
        }

        let mut changed = false;
        if self.window_geom.maximized != maximized {
            self.window_geom.maximized = maximized;
            changed = true;
        }

        // Preserve the last non-maximized size and position so maximizing never clobbers restored geometry.
        if !maximized {
            let sz = inner_rect
                .map(|r| r.size())
                .unwrap_or_else(|| screen_rect.size());
            let w = sz.x.round().clamp(crate::config::MIN_WINDOW_WIDTH, 16384.0);
            let h =
                sz.y.round()
                    .clamp(crate::config::MIN_WINDOW_HEIGHT, 16384.0);
            if (w - self.window_geom.width).abs() >= 2.0
                || (h - self.window_geom.height).abs() >= 2.0
            {
                self.window_geom.width = w;
                self.window_geom.height = h;
                changed = true;
            }
            if let Some(outer) = outer_rect {
                let x = outer.min.x.round();
                let y = outer.min.y.round();
                let pos_changed = self.window_geom.x.is_none_or(|px| (px - x).abs() >= 2.0)
                    || self.window_geom.y.is_none_or(|py| (py - y).abs() >= 2.0);
                if pos_changed {
                    self.window_geom.x = Some(x);
                    self.window_geom.y = Some(y);
                    changed = true;
                }
            }
        }

        if changed {
            self.window_geom_dirty = true;
            self.last_window_change = Instant::now();
        }

        if self.window_geom_dirty {
            let elapsed = self.last_window_change.elapsed();
            if elapsed >= Duration::from_millis(600) {
                let _ = save_window_ini(&self.window_geom);
                self.window_geom_dirty = false;
            } else {
                ctx.request_repaint_after(Duration::from_millis(610).saturating_sub(elapsed));
            }
        }
    }

    fn font_semibold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("SemiBold".into()))
    }

    fn font_italic(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("Italic".into()))
    }

    fn font_mono(size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }

    fn font_mono_bold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("MonoBold".into()))
    }

    fn font_poe_bold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("PoeBold".into()))
    }

    fn font_poe_italic(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("PoeItalic".into()))
    }

    fn font_poe_smallcaps(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("PoeSmallCaps".into()))
    }
}

impl eframe::App for PoeWealthApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.track_window_geometry(ctx);
        self.icons.poll(ctx);

        let state = {
            let mut g = self.handle.state.lock();
            g.quota = self.handle.limiter.snapshot();
            let ts = self.handle.trade_search_limiter.snapshot();
            let tf = self.handle.trade_fetch_limiter.snapshot();
            g.trade_quota = if tf.waiting_secs > ts.waiting_secs {
                tf
            } else {
                ts
            };
            g.clone()
        };

        if state.account_reset_seq != self.last_account_reset_seq {
            self.last_account_reset_seq = state.account_reset_seq;
            self.last_onboarding_jump_seq = state.onboarding_jump_to_stash_seq;
            self.draft_cfg = state.config.clone();
            self.draft_poesessid.clear();
            self.settings_dirty = false;
            self.disconnect_confirm = false;
            self.search_query.clear();
            self.filter_tab_id = None;
            self.filter_category = "All".to_string();
            self.selected_snapshot_id = None;
            self.pending_scroll_to_snapshot_id = None;
            self.jumped_snapshot_highlight = None;
            self.snap_scroll_range = 0..0;
            self.snap_prefetched_range = None;
            self.snap_last_requested_id = None;
            self.selected_goal_id = None;
            self.char_ui = character_ui::CharacterTabUiState::default();
            self.char_picker_open = false;
            self.rates_picker_open = false;
            self.settings_league_open = false;
            self.open_settings_league_next_frame = false;
            self.settings_char_open = false;
            self.switch_tab(NavTab::Settings);
        } else if state.onboarding_jump_to_stash_seq != self.last_onboarding_jump_seq {
            self.last_onboarding_jump_seq = state.onboarding_jump_to_stash_seq;
            self.draft_cfg = state.config.clone();
            self.draft_poesessid.clear();
            self.settings_dirty = false;
            self.disconnect_confirm = false;
            self.search_query.clear();
            self.filter_tab_id = None;
            self.filter_category = "All".to_string();
            self.switch_tab(NavTab::Inventory);
        }

        if !self.settings_dirty {
            if self.draft_cfg != state.config {
                self.draft_cfg = state.config.clone();
            }
        } else if self.draft_cfg.account_name.is_empty() && !state.config.account_name.is_empty() {
            self.draft_cfg.account_name = state.config.account_name.clone();
        }

        // Repaint strictly on demand: native VSync while sync or Trade queries are active,
        // 250ms tick while counting down a rate-limit cooldown, 0% CPU/GPU when idle.
        let trade_active = state.is_trade_query_active();
        if state.busy_message.is_some()
            || state.sync_progress.is_some()
            || state.character_gear_loading
            || trade_active
        {
            ctx.request_repaint();
        } else if state.quota.waiting_secs > 0.0 || state.trade_quota.waiting_secs > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        self.render_top_panels(ctx, &state);

        // Subtle 140ms ease-out content settle when switching folder tabs
        let tab_t = (self.tab_anim_start.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
        let tab_ease = 1.0 - (1.0 - tab_t).powi(3);
        if tab_t < 1.0 {
            ctx.request_repaint();
        }
        let settle_px = ((1.0 - tab_ease) * 5.0).round() as i8;

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CANVAS).inner_margin(Margin {
                left: 20,
                right: 20,
                // Height-invariant vertical settle: top + bottom always stays 32px so
                // switching tabs glides smoothly without shrinking viewport height or
                // ever flashing a scrollbar.
                top: 16 + settle_px,
                bottom: 16 - settle_px,
            }))
            .show(ctx, |ui| match self.active_tab {
                NavTab::Overview => self.render_overview(ui, &state),
                NavTab::Snapshots => self.render_snapshots(ui, &state),
                NavTab::Inventory => self.render_inventory(ui, &state),
                NavTab::Goals => self.render_goals(ui, &state),
                NavTab::Character => self.render_character(ui, &state),
                NavTab::Settings => self.render_settings(ui, &state),
            });

        // Render Goals search dropdown AFTER CentralPanel so keystrokes update anchor & matches
        // on the exact same frame with zero 1-frame lag!
        if self.goal_search_open && self.active_tab == NavTab::Goals {
            self.render_goal_search_popup(ctx, &state);
        } else if self.active_tab != NavTab::Goals {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
        }
        if self.active_tab != NavTab::Inventory {
            self.stash_hover_key = None;
        }
        if self.active_tab != NavTab::Settings {
            self.settings_league_open = false;
            self.open_settings_league_next_frame = false;
            self.settings_char_open = false;
        } else {
            if self.open_settings_league_next_frame && !ctx.input(|i| i.pointer.primary_clicked()) {
                self.open_settings_league_next_frame = false;
                self.settings_league_open = true;
                self.settings_char_open = false;
            }
            if self.settings_league_open {
                self.render_settings_league_popup(ctx, &state);
            }
            if self.settings_char_open {
                self.render_settings_char_popup(ctx, &state);
            }
        }

        // Interactive Changelog, Credits & Privacy Policy modals
        if self.changelog_open {
            self.render_changelog_modal(ctx);
        }
        if self.credits_open {
            self.render_credits_modal(ctx);
        }
        if self.privacy_open {
            self.render_privacy_modal(ctx);
        }

        // Custom frameless window chrome: 1px outer frame hairline + 8-direction Wayland resize handles
        self.handle_frameless_window_chrome(ctx);
    }

    #[cfg(target_os = "windows")]
    fn on_exit(&mut self) {
        let _ = save_window_ini(&self.window_geom);
    }

    #[cfg(not(target_os = "windows"))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = save_window_ini(&self.window_geom);
    }
}

impl PoeWealthApp {
    fn switch_tab(&mut self, next: NavTab) {
        if self.active_tab != next {
            self.tab_lip_from = self.tab_last_bounds;
            self.active_tab = next;
            self.tab_anim_start = Instant::now();
        }
    }

    fn jump_to_snapshot_from_chart(&mut self, state: &TrackerState, hist_idx: usize) {
        let snap_opt = if state.snapshots.len() == state.net_worth_history.len() {
            state.snapshots.get(hist_idx)
        } else {
            state
                .net_worth_history
                .get(hist_idx)
                .and_then(|pt| state.snapshots.iter().find(|s| s.timestamp == pt.timestamp))
        };
        let Some(snap) = snap_opt else {
            return;
        };
        self.selected_snapshot_id = Some(snap.id);
        self.pending_scroll_to_snapshot_id = Some(snap.id);
        self.jumped_snapshot_highlight = Some((snap.id, Instant::now()));
        self.snap_dissolve.sync_key(snap.id);
        if snap.archive_tier > 0 && !state.archived_detail_cache.contains(snap.id) {
            self.snap_last_requested_id = Some(snap.id);
            self.handle
                .request_archived_snapshots(vec![(snap.id, snap.archive_tier)]);
        }

        let fc = snap.effective_flow_count();
        let pc = snap.effective_price_count();
        let has_filtered = state
            .filtered_spikes_by_snapshot
            .get(&snap.id)
            .is_some_and(|v| !v.is_empty());
        if fc > 0 {
            self.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
        } else if pc > 0 {
            self.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
            self.price_changes_show_filtered = false;
        } else if has_filtered {
            self.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
            self.price_changes_show_filtered = true;
        } else if !snap.gear_events.is_empty() {
            self.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
            self.gear_upgrades_all_history = false;
        } else {
            self.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
        }
        self.switch_tab(NavTab::Snapshots);
    }

    fn render_top_panels(&mut self, ctx: &egui::Context, state: &TrackerState) {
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

        if self.char_picker_open {
            self.render_char_picker_popup(ctx, state);
        }
        if self.rates_picker_open && self.active_tab == NavTab::Overview {
            self.render_currency_rates_popup(ctx, state);
        } else if self.active_tab != NavTab::Overview {
            self.rates_picker_open = false;
        }
    }

    /// Shared compact character selector list used by both the header Character picker and Settings Character picker.
    #[allow(clippy::too_many_arguments)]
    fn render_character_picker_list(
        ui: &mut egui::Ui,
        state: &TrackerState,
        target_league: &str,
        current_char_name: &str,
        scroll_id: &str,
        max_visible: usize,
        row_h: f32,
        row_rounding: u8,
        empty_width: f32,
        empty_league_label: &str,
    ) -> (Option<String>, bool) {
        Self::apply_compact_popup_scroll_style(ui);
        let mut league_chars: Vec<&crate::poe_api::CharacterSummary> = state
            .characters
            .iter()
            .filter(|c| c.league.eq_ignore_ascii_case(target_league))
            .collect();
        league_chars.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.name.cmp(&b.name)));

        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;

        if league_chars.is_empty() {
            let (row_r, resp) =
                ui.allocate_exact_size(Vec2::new(empty_width, row_h), egui::Sense::click());
            if resp.hovered() && (state.characters.is_empty() || row_rounding >= 4) {
                ui.painter().rect_filled(
                    row_r,
                    CornerRadius::same(row_rounding),
                    Color32::from_rgba_unmultiplied(212, 169, 91, 20),
                );
            }
            let label = if state.characters.is_empty() {
                "Load characters from GGG"
            } else {
                empty_league_label
            };
            ui.painter().text(
                egui::pos2(row_r.left() + 8.0, row_r.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                FontId::proportional(11.5),
                if state.characters.is_empty() {
                    ACCENT_GOLD
                } else {
                    TEXT_MUTED
                },
            );
            if resp.clicked() && state.characters.is_empty() {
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
                            Color32::from_rgba_unmultiplied(212, 169, 91, 28),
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

                    let name_col = if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY };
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
    fn render_char_picker_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.char_picker_open = false;
            return;
        }

        let popup_w = 232.0_f32;
        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;

        let area_resp = egui::Area::new(egui::Id::new("char_picker_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.char_picker_anchor)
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
                        let (picked, fetch) = Self::render_character_picker_list(
                            ui,
                            state,
                            &state.config.league,
                            &state.config.character_name,
                            "char_picker_list_scroll",
                            5,
                            28.0,
                            4,
                            popup_w,
                            "No characters in this league",
                        );
                        picked_char = picked;
                        request_fetch = fetch;
                    });
            });

        if let Some(chosen) = picked_char {
            self.char_picker_open = false;
            if chosen != state.config.character_name {
                self.draft_cfg.character_name = chosen.clone();
                self.handle.send(TrackerCommand::SelectCharacter(chosen));
            }
        } else if request_fetch {
            self.char_picker_open = false;
            self.handle.send(TrackerCommand::FetchCharacters);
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

    /// Builds a flat, deduplicated, value-sorted search index once per `poe.ninja` price refresh
    /// so per-keystroke Goal item search executes in <0.5ms with zero per-item String allocations.
    fn ensure_goal_search_index(&mut self, prices: &crate::pricing::PriceTable) {
        let stamp = (prices.fetched_at, prices.total_entries);
        if self.goal_search_index_stamp == Some(stamp)
            && (!self.goal_search_index.is_empty() || prices.total_entries == 0)
        {
            return;
        }
        let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
        let mut items: Vec<GoalSearchItem> = Vec::with_capacity(prices.total_entries.min(60_000));
        for entries in prices.by_name.values() {
            for e in entries {
                if e.category == "BaseType" {
                    continue;
                }
                if !seen.insert((e.name.as_str(), e.variant.as_str(), e.category.as_str())) {
                    continue;
                }
                let name_lower = e.name.to_lowercase();
                let variant_lower = e.variant.to_lowercase();
                let icon = prices
                    .currency_icons
                    .get(&e.name.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default();
                items.push(GoalSearchItem {
                    name: e.name.clone(),
                    variant: e.variant.clone(),
                    category: e.category.clone(),
                    name_lower,
                    variant_lower,
                    icon,
                    chaos: e.chaos,
                });
            }
        }
        items.sort_by(|a, b| {
            b.chaos
                .total_cmp(&a.chaos)
                .then_with(|| a.name.cmp(&b.name))
        });
        self.goal_search_index = items;
        self.goal_search_index_stamp = Some(stamp);
        // Force match list refresh on next keystroke / frame if query is active
        self.goal_search_last_query.clear();
        if !self.goal_search_query.is_empty() {
            self.update_goal_search_matches();
        }
    }

    /// Recomputes top matching item indices strictly when `goal_search_query` changes (per keystroke).
    /// Supports instant 1-character queries and multi-token queries (e.g. `mageblood 4`).
    fn update_goal_search_matches(&mut self) {
        if self.goal_search_query == self.goal_search_last_query {
            return;
        }
        self.goal_search_last_query = self.goal_search_query.clone();
        self.goal_search_matches.clear();
        self.goal_search_highlight = 0;

        let q = self.goal_search_query.trim().to_lowercase();
        if q.is_empty() {
            return;
        }
        const MAX_RESULTS: usize = 24;
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let mut tier0: Vec<usize> = Vec::with_capacity(MAX_RESULTS);
        let mut tier1: Vec<usize> = Vec::with_capacity(MAX_RESULTS);
        let mut tier2: Vec<usize> = Vec::with_capacity(MAX_RESULTS);

        for (idx, item) in self.goal_search_index.iter().enumerate() {
            if tokens.len() == 1 {
                let tok = tokens[0];
                if item.name_lower.starts_with(tok) {
                    if tier0.len() < MAX_RESULTS {
                        tier0.push(idx);
                    }
                } else if item.name_lower.contains(tok) {
                    if tier1.len() < MAX_RESULTS {
                        tier1.push(idx);
                    }
                } else if !item.variant_lower.is_empty()
                    && item.variant_lower.contains(tok)
                    && tier2.len() < MAX_RESULTS
                {
                    tier2.push(idx);
                }
            } else {
                let all_match = tokens
                    .iter()
                    .all(|tok| item.name_lower.contains(tok) || item.variant_lower.contains(tok));
                if all_match {
                    if item.name_lower.starts_with(tokens[0]) {
                        if tier0.len() < MAX_RESULTS {
                            tier0.push(idx);
                        }
                    } else if tier1.len() < MAX_RESULTS {
                        tier1.push(idx);
                    }
                }
            }
            if tier0.len() >= MAX_RESULTS {
                break;
            }
        }

        self.goal_search_matches.extend(tier0);
        for idx in tier1 {
            if self.goal_search_matches.len() >= MAX_RESULTS {
                break;
            }
            self.goal_search_matches.push(idx);
        }
        for idx in tier2 {
            if self.goal_search_matches.len() >= MAX_RESULTS {
                break;
            }
            self.goal_search_matches.push(idx);
        }
    }

    fn select_goal_search_match(&mut self, index_in_catalog: usize) {
        if let Some(entry) = self.goal_search_index.get(index_in_catalog).cloned() {
            self.pending_select_goal = Some((entry.name.clone(), entry.variant.clone()));
            self.handle.send(TrackerCommand::AddTrackedGoal {
                name: entry.name,
                variant: entry.variant,
                raw_category: entry.category,
            });
        }
        self.goal_search_query.clear();
        self.goal_search_last_query.clear();
        self.goal_search_matches.clear();
        self.goal_search_highlight = 0;
        self.goal_search_open = false;
        self.goal_search_anim_h = 0.0;
    }

    /// Smoothly animated, borderless floating search dropdown for Goals item tracking, styled
    /// identically to the top-left Character Picker (no borders/arrows, soft drop shadow, thin
    /// semi-transparent scrollbar shown strictly when > 5 matches exist).
    fn render_goal_search_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        self.ensure_goal_search_index(&state.prices);
        self.update_goal_search_matches();

        if self.goal_search_query.trim().is_empty() {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
            return;
        }

        let (esc, down, up, enter, dt, screen_rect) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::Enter),
                i.stable_dt.clamp(0.001, 0.05),
                i.screen_rect,
            )
        });
        if esc {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
            return;
        }
        if !self.goal_search_matches.is_empty() {
            if down {
                self.goal_search_highlight =
                    (self.goal_search_highlight + 1) % self.goal_search_matches.len();
            } else if up {
                self.goal_search_highlight = if self.goal_search_highlight == 0 {
                    self.goal_search_matches.len() - 1
                } else {
                    self.goal_search_highlight - 1
                };
            } else if enter {
                let hi = self
                    .goal_search_highlight
                    .min(self.goal_search_matches.len() - 1);
                let cat_idx = self.goal_search_matches[hi];
                self.select_goal_search_match(cat_idx);
                return;
            }
        }

        const MAX_VISIBLE: usize = 5;
        const ROW_H: f32 = 34.0;
        let match_count = self.goal_search_matches.len();
        let needs_scroll = match_count > MAX_VISIBLE;
        let target_h = if match_count == 0 {
            ROW_H
        } else {
            match_count.clamp(1, MAX_VISIBLE) as f32 * ROW_H
        };

        // Smooth ease-out height glide (~110ms) as results open, narrow, or expand per keystroke
        if self.goal_search_anim_h <= 1.0 {
            self.goal_search_anim_h = ROW_H.min(target_h);
            ctx.request_repaint();
        }
        let diff = target_h - self.goal_search_anim_h;
        if diff.abs() > 0.5 {
            let alpha = 1.0 - (-dt / 0.045).exp();
            self.goal_search_anim_h += diff * alpha;
            ctx.request_repaint();
        } else {
            self.goal_search_anim_h = target_h;
        }
        let list_h = self.goal_search_anim_h.max(ROW_H * 0.5);

        let popup_w = self.goal_search_width.max(276.0);
        let anchor_x = self
            .goal_search_anchor
            .x
            .min((screen_rect.right() - popup_w - 18.0).max(8.0));
        let anchor_y = self
            .goal_search_anchor
            .y
            .min((screen_rect.bottom() - list_h - 18.0).max(8.0));

        let div_rate = state.divine_chaos();
        let match_indices = self.goal_search_matches.clone();
        let highlight_pos = self
            .goal_search_highlight
            .min(match_indices.len().saturating_sub(1));
        let mut picked_catalog_idx: Option<usize> = None;
        let mut hovered_row_pos: Option<usize> = None;

        let area_resp = egui::Area::new(egui::Id::new("goal_search_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(anchor_x, anchor_y))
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

                        // Identical thin semi-transparent scrollbar in its own dedicated right gutter (zero text overlap)
                        {
                            let sc = &mut ui.style_mut().spacing.scroll;
                            sc.floating = true;
                            sc.bar_width = 5.0;
                            sc.floating_width = 4.0;
                            sc.floating_allocated_width = 12.0;
                            sc.bar_inner_margin = 5.0;
                            sc.bar_outer_margin = 2.0;
                            sc.handle_min_length = 20.0;
                            sc.foreground_color = true;
                            sc.dormant_background_opacity = 0.0;
                            sc.active_background_opacity = 0.0;
                            sc.interact_background_opacity = 0.25;
                            sc.dormant_handle_opacity = 0.45;
                            sc.active_handle_opacity = 0.72;
                            sc.interact_handle_opacity = 0.96;

                            let vis = ui.visuals_mut();
                            vis.extreme_bg_color = Color32::TRANSPARENT;
                            vis.widgets.inactive.bg_fill =
                                Color32::from_rgba_unmultiplied(148, 160, 180, 72);
                            vis.widgets.inactive.bg_stroke = Stroke::NONE;
                            vis.widgets.hovered.bg_fill =
                                Color32::from_rgba_unmultiplied(212, 169, 91, 140);
                            vis.widgets.hovered.bg_stroke = Stroke::NONE;
                            vis.widgets.active.bg_fill =
                                Color32::from_rgba_unmultiplied(212, 169, 91, 195);
                            vis.widgets.active.bg_stroke = Stroke::NONE;
                        }

                        if match_indices.is_empty() {
                            let (row_r, _) = ui.allocate_exact_size(
                                Vec2::new(popup_w, list_h),
                                egui::Sense::hover(),
                            );
                            ui.painter_at(row_r).text(
                                egui::pos2(row_r.left() + 8.0, row_r.center().y),
                                egui::Align2::LEFT_CENTER,
                                "No matching league items found",
                                FontId::proportional(11.5),
                                TEXT_MUTED,
                            );
                        } else {
                            let vis_mode = if needs_scroll {
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                            } else {
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                            };
                            egui::ScrollArea::vertical()
                                .id_salt("goal_search_floating_scroll")
                                .min_scrolled_height(list_h)
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .scroll_bar_visibility(vis_mode)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    let row_w = ui.available_width().max(120.0);
                                    for (pos_i, &cat_idx) in match_indices.iter().enumerate() {
                                        let Some(entry) = self.goal_search_index.get(cat_idx)
                                        else {
                                            continue;
                                        };
                                        let is_hi = pos_i == highlight_pos;
                                        let (row_r, resp) = ui.allocate_exact_size(
                                            Vec2::new(row_w, ROW_H),
                                            egui::Sense::click(),
                                        );
                                        if resp.hovered() {
                                            hovered_row_pos = Some(pos_i);
                                        }
                                        if is_hi {
                                            ui.painter().rect_filled(
                                                row_r,
                                                CornerRadius::same(4),
                                                Color32::from_rgba_unmultiplied(212, 169, 91, 26),
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(
                                                row_r,
                                                CornerRadius::same(4),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                                            );
                                        }

                                        let mut text_left = row_r.left() + 8.0;
                                        if !entry.icon.is_empty() {
                                            let icon_r = egui::Rect::from_center_size(
                                                egui::pos2(text_left + 9.0, row_r.center().y),
                                                Vec2::splat(18.0),
                                            );
                                            self.icons.paint_icon_in_rect(
                                                ui.painter(),
                                                icon_r,
                                                &entry.icon,
                                            );
                                            text_left += 24.0;
                                        }

                                        let price_str = format_chaos_or_div(entry.chaos, div_rate);
                                        let price_g = ui.painter().layout_no_wrap(
                                            price_str,
                                            Self::font_mono_bold(11.0),
                                            ACCENT_GOLD,
                                        );
                                        let price_x = row_r.right() - 8.0 - price_g.size().x;
                                        let name_max_w = (price_x - text_left - 8.0).max(60.0);

                                        let (item_rarity_col, _, _) =
                                            poe_rarity_palette(crate::goals::canonical_item_class(
                                                &entry.category,
                                                None,
                                            ));
                                        let mut name_job = egui::text::LayoutJob::single_section(
                                            entry.name.clone(),
                                            egui::TextFormat {
                                                font_id: if is_hi {
                                                    Self::font_semibold(11.5)
                                                } else {
                                                    FontId::proportional(11.5)
                                                },
                                                color: item_rarity_col,
                                                ..Default::default()
                                            },
                                        );
                                        name_job.wrap = egui::text::TextWrapping {
                                            max_width: name_max_w,
                                            max_rows: 1,
                                            break_anywhere: true,
                                            overflow_character: Some('.'),
                                        };
                                        let name_g = ui.painter().layout_job(name_job);

                                        let sub_txt = if entry.variant.is_empty() {
                                            entry.category.clone()
                                        } else {
                                            format!("{}  |  {}", entry.variant, entry.category)
                                        };
                                        let mut sub_job = egui::text::LayoutJob::single_section(
                                            sub_txt,
                                            egui::TextFormat {
                                                font_id: FontId::proportional(9.5),
                                                color: TEXT_MUTED,
                                                ..Default::default()
                                            },
                                        );
                                        sub_job.wrap = egui::text::TextWrapping {
                                            max_width: name_max_w,
                                            max_rows: 1,
                                            break_anywhere: true,
                                            overflow_character: Some('.'),
                                        };
                                        let sub_g = ui.painter().layout_job(sub_job);

                                        let p = ui.painter_at(row_r);
                                        let text_h = name_g.size().y + sub_g.size().y;
                                        let top_y = row_r.center().y - text_h * 0.5;
                                        p.galley(
                                            egui::pos2(text_left, top_y),
                                            name_g,
                                            TEXT_PRIMARY,
                                        );
                                        p.galley(
                                            egui::pos2(text_left, top_y + 14.5),
                                            sub_g,
                                            TEXT_MUTED,
                                        );
                                        p.galley(
                                            egui::pos2(
                                                price_x,
                                                row_r.center().y - price_g.size().y * 0.5,
                                            ),
                                            price_g,
                                            ACCENT_GOLD,
                                        );

                                        if resp.clicked() {
                                            picked_catalog_idx = Some(cat_idx);
                                        }
                                    }
                                });
                        }
                    });
            });

        if let Some(h_pos) = hovered_row_pos {
            self.goal_search_highlight = h_pos;
        }
        if let Some(cat_idx) = picked_catalog_idx {
            self.select_goal_search_match(cat_idx);
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos)
                            && !self.goal_search_input_rect.contains(pos)
                    })
            });
            if clicked_outside {
                self.goal_search_open = false;
                self.goal_search_anim_h = 0.0;
            }
        }
    }

    /// Configurable 1-3 pair icon-based Currency Rates KPI card (exact 104px height matching peer KPI cards).
    fn render_currency_rates_card(&mut self, ui: &mut egui::Ui, state: &TrackerState, width: f32) {
        let pairs: Vec<CurrencyRatePair> = if state.config.currency_rate_pairs.is_empty() {
            default_currency_rate_pairs()
        } else {
            state
                .config
                .currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        let count = pairs.len().clamp(1, 3);
        let mut toggle_open = false;
        let mut edit_rect = egui::Rect::NOTHING;
        let mut card_right = 0.0_f32;
        let mut card_bottom = 0.0_f32;

        column_card(ui, width, 104.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let inner_w = ui.available_width();
            let card_rect_approx = ui.max_rect();
            card_right = card_rect_approx.right() + 14.0;
            card_bottom = ui.cursor().top() + 74.0 + 16.0;

            // Header row: eyebrow + subtle clickable Edit trigger (exact 16px)
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 16.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new("CURRENCY RATES")
                            .font(Self::font_semibold(10.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let lbl = if self.rates_picker_open {
                            "Done"
                        } else {
                            "Edit"
                        };
                        let font = FontId::proportional(10.5);
                        let galley =
                            ui.painter()
                                .layout_no_wrap(lbl.to_string(), font.clone(), TEXT_MUTED);
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(galley.size().x + 4.0, 16.0),
                            egui::Sense::click(),
                        );
                        let active_vis = self.rates_picker_open || resp.hovered();
                        let col = if active_vis { ACCENT_GOLD } else { TEXT_MUTED };
                        ui.painter()
                            .text(r.center(), egui::Align2::CENTER_CENTER, lbl, font, col);
                        if active_vis {
                            ui.painter().line_segment(
                                [
                                    egui::pos2(r.left() + 2.0, r.bottom() - 1.0),
                                    egui::pos2(r.right() - 2.0, r.bottom() - 1.0),
                                ],
                                Stroke::new(1.0_f32, col),
                            );
                        }
                        edit_rect = r;
                        if resp.clicked() {
                            toggle_open = true;
                        }
                        resp.on_hover_text("Configure 1 to 3 currency conversion pairs");
                    });
                },
            );

            ui.add_space(5.0);

            // Side-by-side icon-driven conversion columns (exact 53px -> 16 + 5 + 53 = 74px inner = 104px outer!)
            let sep_w = if count > 1 { 7.0 } else { 0.0 };
            let slot_w = ((inner_w - sep_w * (count - 1) as f32) / count as f32)
                .floor()
                .max(38.0);
            let slot_h = 53.0;
            let (base_sz, arrow_w, quote_sz, val_font_sz) = if count == 1 {
                (25.0_f32, 14.0_f32, 25.0_f32, 18.5_f32)
            } else if slot_w >= 82.0 {
                (23.0, 11.0, 23.0, 15.5)
            } else if slot_w >= 56.0 {
                (21.0, 9.5, 21.0, 15.0)
            } else {
                (17.5, 8.0, 17.5, 13.0)
            };

            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, slot_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (idx, pair) in pairs.iter().enumerate() {
                        if idx > 0 {
                            let (sr, _) = ui.allocate_exact_size(
                                Vec2::new(sep_w, slot_h),
                                egui::Sense::hover(),
                            );
                            ui.painter().line_segment(
                                [
                                    egui::pos2(sr.center().x, sr.top() + 6.0),
                                    egui::pos2(sr.center().x, sr.bottom() - 6.0),
                                ],
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                            );
                        }

                        let (slot, resp) =
                            ui.allocate_exact_size(Vec2::new(slot_w, slot_h), egui::Sense::hover());
                        let p = ui.painter_at(slot);
                        if resp.hovered() {
                            p.rect_filled(
                                slot.shrink2(Vec2::new(1.0, 1.0)),
                                CornerRadius::same(4),
                                Color32::from_rgba_unmultiplied(212, 169, 91, 16),
                            );
                        }

                        // Row 1: [Base Icon] -> [Quote Icon]
                        let icon_y = slot.top() + base_sz * 0.5 + 1.5;
                        let total_ic_w = base_sz + arrow_w + quote_sz;
                        let start_x = slot.center().x - total_ic_w * 0.5;
                        let base_r = egui::Rect::from_center_size(
                            egui::pos2(start_x + base_sz * 0.5, icon_y),
                            Vec2::splat(base_sz),
                        );
                        let quote_r = egui::Rect::from_center_size(
                            egui::pos2(start_x + base_sz + arrow_w + quote_sz * 0.5, icon_y),
                            Vec2::splat(quote_sz),
                        );

                        let base_url = state.prices.currency_icon_url(&pair.base);
                        let quote_url = state.prices.currency_icon_url(&pair.quote);
                        self.icons.paint_icon_in_rect(&p, base_r, &base_url);
                        self.icons.paint_icon_in_rect(&p, quote_r, &quote_url);

                        // Crisp vector right-arrow between currency icons
                        let ax = start_x + base_sz + arrow_w * 0.5;
                        let half_len = (arrow_w * 0.28).clamp(2.0, 3.8);
                        let arr_col = if resp.hovered() {
                            ACCENT_GOLD
                        } else {
                            TEXT_MUTED
                        };
                        p.line_segment(
                            [
                                egui::pos2(ax - half_len, icon_y),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.2_f32, arr_col),
                        );
                        p.line_segment(
                            [
                                egui::pos2(ax + half_len - 2.3, icon_y - 2.2),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.2_f32, arr_col),
                        );
                        p.line_segment(
                            [
                                egui::pos2(ax + half_len - 2.3, icon_y + 2.2),
                                egui::pos2(ax + half_len, icon_y),
                            ],
                            Stroke::new(1.2_f32, arr_col),
                        );

                        // Row 2: Crisp formatted conversion value
                        let rate = state.prices.convert_currency(&pair.base, &pair.quote);
                        let val_txt = rate
                            .map(format_rate_value)
                            .unwrap_or_else(|| "--".to_string());
                        let val_col = if resp.hovered() {
                            ACCENT_GOLD
                        } else {
                            TEXT_PRIMARY
                        };
                        let mut job = egui::text::LayoutJob::single_section(
                            val_txt.clone(),
                            egui::TextFormat {
                                font_id: Self::font_mono_bold(val_font_sz),
                                color: val_col,
                                ..Default::default()
                            },
                        );
                        job.wrap = egui::text::TextWrapping {
                            max_width: (slot_w - 2.0).max(20.0),
                            max_rows: 1,
                            break_anywhere: true,
                            overflow_character: Some('.'),
                        };
                        let val_galley = p.layout_job(job);
                        let val_pos = egui::pos2(
                            slot.center().x - val_galley.size().x * 0.5,
                            slot.bottom() - val_galley.size().y - 2.0,
                        );
                        p.galley(val_pos, val_galley, val_col);

                        resp.on_hover_ui(|ui| {
                            if let Some(r) = rate {
                                ui.label(
                                    RichText::new(format!(
                                        "1 {} = {} {}",
                                        pair.base,
                                        format_rate_value(r),
                                        pair.quote
                                    ))
                                    .font(Self::font_semibold(11.5))
                                    .color(TEXT_PRIMARY),
                                );
                                if let Some(bc) = state.prices.currency_chaos(&pair.base) {
                                    if !pair.quote.eq_ignore_ascii_case("Chaos Orb") {
                                        ui.label(
                                            RichText::new(format!("{:.1} Chaos Orb", bc))
                                                .font(Self::font_mono(10.5))
                                                .color(TEXT_SECONDARY),
                                        );
                                    }
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "{} -> {} (awaiting live price)",
                                        pair.base, pair.quote
                                    ))
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_MUTED),
                                );
                            }
                        });
                    }
                },
            );
        });

        self.rates_trigger_rect = edit_rect;
        let popup_w = 436.0_f32;
        self.rates_picker_anchor = egui::pos2((card_right - popup_w).max(16.0), card_bottom + 4.0);
        if toggle_open {
            self.rates_picker_open = !self.rates_picker_open;
        }
    }

    /// Shared grid-aligned currency rate pair rows (`Base <-> Quote [x]`) for both the Overview popup and Settings card.
    #[allow(clippy::too_many_arguments)]
    fn render_currency_rate_pair_rows(
        ui: &mut egui::Ui,
        pairs: &mut Vec<CurrencyRatePair>,
        currency_names: &[String],
        id_prefix: &str,
        row_w: f32,
        gap_x: f32,
        swap_w: f32,
        del_w: f32,
        row_space_y: f32,
    ) -> bool {
        const ROW_H: f32 = 26.0;
        let cb_w = ((row_w - swap_w - del_w - gap_x * 3.0) * 0.5)
            .floor()
            .max(70.0);
        let mut changed = false;
        let mut remove_idx: Option<usize> = None;
        let total_pairs = pairs.len();

        for (idx, pair) in pairs.iter_mut().enumerate() {
            ui.allocate_ui_with_layout(
                Vec2::new(row_w, ROW_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap_x;
                    ui.spacing_mut().interact_size.y = ROW_H;
                    ui.spacing_mut().button_padding = Vec2::new(6.0, 0.0);

                    ui.allocate_ui_with_layout(
                        Vec2::new(cb_w, ROW_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(cb_w);
                            ui.set_max_width(cb_w);
                            egui::ComboBox::from_id_salt(format!("{id_prefix}_base_{idx}"))
                                .selected_text(&pair.base)
                                .width(cb_w)
                                .truncate()
                                .show_ui(ui, |ui| {
                                    for cname in currency_names {
                                        if ui
                                            .selectable_value(&mut pair.base, cname.clone(), cname)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        },
                    );

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("<->")
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_SECONDARY),
                            )
                            .corner_radius(CornerRadius::same(4))
                            .min_size(Vec2::new(swap_w, ROW_H)),
                        )
                        .on_hover_text("Swap conversion direction")
                        .clicked()
                    {
                        std::mem::swap(&mut pair.base, &mut pair.quote);
                        changed = true;
                    }

                    ui.allocate_ui_with_layout(
                        Vec2::new(cb_w, ROW_H),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(cb_w);
                            ui.set_max_width(cb_w);
                            egui::ComboBox::from_id_salt(format!("{id_prefix}_quote_{idx}"))
                                .selected_text(&pair.quote)
                                .width(cb_w)
                                .truncate()
                                .show_ui(ui, |ui| {
                                    for cname in currency_names {
                                        if ui
                                            .selectable_value(&mut pair.quote, cname.clone(), cname)
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                        },
                    );

                    if ui
                        .add_enabled(
                            total_pairs > 1,
                            egui::Button::new(
                                RichText::new("x").font(Self::font_mono_bold(11.0)).color(
                                    if total_pairs > 1 {
                                        TEXT_MUTED
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ),
                            )
                            .frame(false)
                            .min_size(Vec2::new(del_w, ROW_H)),
                        )
                        .on_hover_text("Remove pair")
                        .clicked()
                    {
                        remove_idx = Some(idx);
                    }
                },
            );
            ui.add_space(row_space_y);
        }

        if let Some(ri) = remove_idx {
            if pairs.len() > 1 {
                pairs.remove(ri);
                changed = true;
            }
        }
        changed
    }

    fn next_default_currency_pair(cur_len: usize) -> CurrencyRatePair {
        match cur_len {
            1 => CurrencyRatePair {
                base: "Mirror of Kalandra".to_string(),
                quote: "Divine Orb".to_string(),
            },
            _ => CurrencyRatePair {
                base: "Hinekora's Lock".to_string(),
                quote: "Divine Orb".to_string(),
            },
        }
    }

    fn collect_rate_pairs_and_names(state: &TrackerState) -> (Vec<CurrencyRatePair>, Vec<String>) {
        let pairs: Vec<CurrencyRatePair> = if state.config.currency_rate_pairs.is_empty() {
            default_currency_rate_pairs()
        } else {
            state
                .config
                .currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        let mut currency_names = state.prices.available_currency_names();
        for p in &pairs {
            if !currency_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&p.base))
            {
                currency_names.push(p.base.clone());
            }
            if !currency_names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&p.quote))
            {
                currency_names.push(p.quote.clone());
            }
        }
        (pairs, currency_names)
    }

    /// Floating Currency Rates configurator showing full currency names in grid-aligned dropdowns (up to 3 pairs).
    fn render_currency_rates_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.rates_picker_open = false;
            return;
        }

        let (mut pairs, currency_names) = Self::collect_rate_pairs_and_names(state);

        let popup_w = 436.0_f32;
        let inner_w = popup_w - 24.0;
        let mut changed = false;
        let mut close_now = false;

        let area_resp = egui::Area::new(egui::Id::new("currency_rates_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.rates_picker_anchor)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 252))
                    .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 180),
                    })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("CONFIGURE CURRENCY RATES (1-3)")
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Close").clicked() {
                                        close_now = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(8.0);

                        if Self::render_currency_rate_pair_rows(
                            ui,
                            &mut pairs,
                            &currency_names,
                            "rate_pop",
                            inner_w,
                            6.0,
                            32.0,
                            20.0,
                            5.0,
                        ) {
                            changed = true;
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if pairs.len() < 3 && ui.small_button("+ Add Pair").clicked() {
                                let next = Self::next_default_currency_pair(pairs.len());
                                pairs.push(next);
                                changed = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Reset Defaults").clicked() {
                                        pairs = default_currency_rate_pairs();
                                        changed = true;
                                    }
                                },
                            );
                        });
                    });
            });

        if changed {
            self.draft_cfg.currency_rate_pairs = pairs.clone();
            self.handle
                .send(TrackerCommand::UpdateCurrencyRatePairs(pairs));
        }
        if close_now {
            self.rates_picker_open = false;
            return;
        }

        // Dismiss on outside click only when no child ComboBox popup is currently open
        if !ctx.memory(|m| m.any_popup_open()) {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|pos| {
                        !area_resp.response.rect.contains(pos)
                            && !self.rates_trigger_rect.contains(pos)
                    })
            });
            if clicked_outside {
                self.rates_picker_open = false;
            }
        }
    }

    fn render_folder_tabs(&mut self, ui: &mut egui::Ui, _state: &TrackerState) {
        let full_rect = ui.max_rect();
        let shelf_y = full_rect.bottom();

        if self.tab_order.len() != crate::config::CANONICAL_TAB_KEYS.len() {
            self.tab_order = NavTab::order_from_keys(&self.window_geom.tab_order);
        }

        let order_snapshot = self.tab_order.clone();
        let tab_h = 34.0;
        let gap = 4.0;

        let mut clicked_tab: Option<NavTab> = None;
        let mut slots: Vec<(NavTab, egui::Rect, egui::Response)> =
            Vec::with_capacity(order_snapshot.len());

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            for &tab in &order_snapshot {
                let active = self.active_tab == tab;
                let font = if active {
                    Self::font_semibold(12.5)
                } else {
                    FontId::proportional(12.5)
                };
                let galley =
                    ui.painter()
                        .layout_no_wrap(tab.label().to_string(), font, TEXT_PRIMARY);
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
                    if let Some(cur_idx) = self.tab_order.iter().position(|&t| t == dragged) {
                        let dragged_w = slots
                            .iter()
                            .find(|(t, _, _)| *t == dragged)
                            .map(|(_, r, _)| r.width())
                            .unwrap_or(96.0);
                        let raw_drag_left = pos.x - self.tab_drag_grab_x;
                        let drag_left = raw_drag_left
                            .clamp(strip_left, (strip_right - dragged_w).max(strip_left));
                        let raw_drag_right = raw_drag_left + dragged_w;

                        // Compute current target slot rects from `self.tab_order`.
                        // Swap when the dragged tab's LEADING edge crosses a neighbor's center:
                        // works cleanly for 2nd -> 1st, pre-last -> last, and mismatched tab widths
                        // with natural zero-oscillation hysteresis!
                        let mut x_acc = strip_left;
                        let mut target_rects: Vec<(NavTab, f32, f32)> =
                            Vec::with_capacity(self.tab_order.len());
                        for &t in &self.tab_order {
                            let w = slots
                                .iter()
                                .find(|(st, _, _)| *st == t)
                                .map(|(_, r, _)| r.width())
                                .unwrap_or(96.0);
                            target_rects.push((t, x_acc, w));
                            x_acc += w + gap;
                        }

                        let mut swapped = false;
                        if cur_idx > 0 {
                            let (_, nl, nw) = target_rects[cur_idx - 1];
                            if raw_drag_left < nl + nw * 0.5 {
                                self.tab_order.swap(cur_idx, cur_idx - 1);
                                swapped = true;
                            }
                        }
                        if !swapped && cur_idx + 1 < self.tab_order.len() {
                            let (_, nl, nw) = target_rects[cur_idx + 1];
                            if raw_drag_right > nl + nw * 0.5 {
                                self.tab_order.swap(cur_idx, cur_idx + 1);
                                swapped = true;
                            }
                        }
                        if swapped {
                            self.window_geom.tab_order =
                                self.tab_order.iter().map(|t| t.key().to_string()).collect();
                            self.window_geom_dirty = true;
                            self.last_window_change = Instant::now();
                        }
                        active_drag_left = Some((dragged, drag_left, dragged_w));
                    }
                }
            }
        }

        // Compute target visual x for each tab in `self.tab_order` and smoothly ease non-dragged tabs
        let mut target_layout: Vec<(NavTab, f32, f32, bool)> =
            Vec::with_capacity(self.tab_order.len());
        let mut x_acc = strip_left;
        let mut any_gliding = false;
        let glide_alpha = 1.0 - (-dt / 0.045_f32).exp();
        for &tab in &self.tab_order {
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

        let paint_tab = |ui: &egui::Ui,
                         tab: NavTab,
                         x: f32,
                         w: f32,
                         hovered: bool,
                         is_dragged: bool|
         -> (f32, f32, f32) {
            paint_folder_tab_cap(
                ui,
                tab.label(),
                x,
                w,
                slot_top,
                shelf_y,
                self.active_tab == tab,
                hovered,
                is_dragged,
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
            let animating = paint_folder_shelf_hairline_and_lip(
                ui.painter(),
                full_rect.left() - 24.0,
                full_rect.right() + 24.0,
                shelf_y,
                (al, ar, at),
                self.tab_lip_from,
                self.tab_anim_start,
                active_drag_left.is_some(),
            );
            if animating {
                ui.ctx().request_repaint();
            }
            self.tab_last_bounds = Some((al, ar));
        }

        if let Some(next) = clicked_tab {
            self.switch_tab(next);
        }
    }

    /// Paints a crisp 1px outer border when unmaximized and handles 8-direction Wayland/X11
    /// perimeter resize drag gestures so the frameless window resizes natively from every edge.
    fn handle_frameless_window_chrome(&self, ctx: &egui::Context) {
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

    fn render_top_bar(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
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
        // Exact sum: 108 + 8 + 92 + 8 + 96 + 8 + 1 + 8 + (32+2+32+2+32) = 429.0px
        const RIGHT_BLOCK_W: f32 = 429.0;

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

        ui.allocate_ui_with_layout(
            Vec2::new(full_w, CONTENT_H),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // --- FAR LEFT: App Icon sized so its visible dark obsidian tile spans EXACTLY `CONTENT_H` (48x48, y=10..58) ---
                let (logo_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(CONTENT_H), egui::Sense::hover());
                // `paint_poe_wealth_logo` draws its rounded tile inside `[6..122]` of `128`,
                // so expanding by `CONTENT_H * (6 / 116)` aligns the visible tile edges 1:1 with Row 1 top & Row 2 bottom!
                paint_poe_wealth_logo(ui.painter(), logo_rect.expand(CONTENT_H * (6.0 / 116.0)));
                ui.add_space(12.0);

                // --- LEFT 2x2 TYPOGRAPHY BLOCK (pixel-aligned to Row 1 & Row 2) ---
                let active_league = if self.settings_dirty
                    && !self.draft_cfg.league.trim().is_empty()
                {
                    self.draft_cfg.league.trim().to_string()
                } else if !state.config.league.trim().is_empty() {
                    state.config.league.trim().to_string()
                } else {
                    "Select League".to_string()
                };
                let char_label = if !state.config.character_name.is_empty() {
                    state.config.character_name.as_str()
                } else {
                    "Select character"
                };

                let meta_txt = if !state.config.character_name.is_empty() {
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
                    match (lv > 0, !asc.is_empty()) {
                        (true, true) => format!("Lv. {lv}, {asc}"),
                        (true, false) => format!("Lv. {lv}"),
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
                    .min((full_w - CONTENT_H - 12.0 - RIGHT_BLOCK_W - 24.0).max(200.0));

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
                    ACCENT_GOLD
                } else if state.config.league.trim().is_empty() && !self.settings_dirty {
                    TEXT_MUTED
                } else {
                    TEXT_SECONDARY
                };
                let league_line_col = if league_hovered {
                    ACCENT_GOLD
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
                let mut league_tip = format!("Active League: {active_league}");
                if !state.prices.league.is_empty()
                    && !state.prices.league.eq_ignore_ascii_case(&active_league)
                {
                    league_tip.push_str(&format!(
                        "\nPricing reference: {} (poe.ninja)",
                        state.prices.league
                    ));
                }
                league_tip.push_str("\nClick to open League selector in Settings");
                league_resp.on_hover_text(league_tip);

                // Row 2 Col 1: Clickable underscored CharacterName cap-centered on `row2_cy`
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
                let char_txt_col = if char_active {
                    ACCENT_GOLD
                } else if state.config.character_name.is_empty() {
                    TEXT_MUTED
                } else {
                    TEXT_SECONDARY
                };
                let char_line_col = if char_active {
                    ACCENT_GOLD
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
                self.char_picker_anchor =
                    egui::pos2((char_hit_rect.left() - 8.0).max(12.0), char_hit_rect.bottom() + 4.0);
                if char_resp.clicked() {
                    self.char_picker_open = !self.char_picker_open;
                }
                char_resp.on_hover_text("Click to switch active character");

                // Row 2 Col 2: `Lv. XX, Ascendancy` cap-centered on `row2_cy` and aligned to `col2_x`
                if !meta_txt.is_empty() {
                    let meta_galley = ui.painter().layout_no_wrap(
                        meta_txt,
                        link_font,
                        TEXT_MUTED,
                    );
                    let meta_y = (row2_cy - link_cap_off).round();
                    ui.painter().galley(
                        egui::pos2(col2_x, meta_y),
                        meta_galley,
                        TEXT_MUTED,
                    );
                }

                // --- RIGHT 2-ROW COMMAND & STATUS BLOCK (pixel-aligned to Row 1 & Row 2) ---
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let block_w = RIGHT_BLOCK_W.min(ui.available_width().max(320.0));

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
                                                    ACCENT_GOLD.r(),
                                                    ACCENT_GOLD.g(),
                                                    ACCENT_GOLD.b(),
                                                    fill_alpha,
                                                ),
                                                Stroke::new(
                                                    1.0_f32,
                                                    Color32::from_rgba_unmultiplied(
                                                        ACCENT_GOLD.r(),
                                                        ACCENT_GOLD.g(),
                                                        ACCENT_GOLD.b(),
                                                        stroke_alpha,
                                                    ),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let fg = lerp_color(TEXT_SECONDARY, ACCENT_GOLD, ease);
                                        draw_icon(ui.painter(), rect, fg);
                                        let clicked = resp.on_hover_text(tip).clicked();
                                        (rect, clicked)
                                    };

                                    // 1. Close button (far right)
                                    let (close_r, close_clicked) = render_win_btn(
                                        ui,
                                        "win_ctrl_close_anim",
                                        "Close",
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
                                    let max_tip = if is_max { "Restore" } else { "Maximize" };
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
                                        "Minimize",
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
                                            ACCENT_GOLD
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

                                    // 4. Sync Stash button
                                    if sync_running {
                                        if render_action_btn(
                                            ui,
                                            "Stop Sync",
                                            96.0,
                                            true,
                                            ACCENT_RED,
                                            ACCENT_RED,
                                            Some("Stop the running stash sync"),
                                        ) {
                                            self.handle.cancel_stash_sync();
                                        }
                                    } else if needs_first_sync && !busy {
                                        let (t, focused) =
                                            ui.ctx().input(|i| (i.time, i.focused));
                                        let pulse = if focused {
                                            ui.ctx()
                                                .request_repaint_after(Duration::from_millis(50));
                                            (0.5 + 0.5 * (t * 3.0).sin()) as f32
                                        } else {
                                            0.5_f32
                                        };

                                        let (btn_rect, btn_resp) = ui.allocate_exact_size(
                                            Vec2::new(96.0, TOP_ROW_H),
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
                                            "Sync Stash".to_string(),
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
                                                "NO LOCAL SNAPSHOTS IN DATABASE".to_string(),
                                                Self::font_semibold(10.5),
                                                ACCENT_GOLD,
                                                inner_w,
                                            );
                                            let body_g = tp.layout(
                                                "There are no local snapshots in the database yet. Click Sync Stash to scan your selected tabs and record your first snapshot."
                                                    .to_string(),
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
                                        "Sync Stash",
                                        96.0,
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
                                        "Syncing..."
                                    } else {
                                        "Sync Char"
                                    };
                                    let char_tip = if !state.is_account_bound()
                                        || state.config.character_name.trim().is_empty()
                                    {
                                        "Sign in and select a character to sync equipped gear & jewels"
                                            .to_string()
                                    } else if let Some(ref snap) = state.character_gear {
                                        let ago = (Utc::now() - snap.fetched_at)
                                            .num_seconds()
                                            .max(0);
                                        let age_s = if ago < 60 {
                                            "just now".to_string()
                                        } else if ago < 3600 {
                                            format!("{}m ago", ago / 60)
                                        } else {
                                            format!("{}h ago", ago / 3600)
                                        };
                                        format!(
                                            "Fetch equipped gear, gems, flasks & passive jewels (last synced {age_s})"
                                        )
                                    } else {
                                        "Fetch equipped gear, gems, flasks & passive jewels from pathofexile.com"
                                            .to_string()
                                    };
                                    if render_action_btn(
                                        ui,
                                        char_btn_label,
                                        92.0,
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
                                        "Fetch latest poe.ninja prices for all tabs (auto-refresh off)"
                                            .to_string()
                                    } else if let Some(next_p) = state.next_price_refresh_at {
                                        let rem = next_p
                                            .signed_duration_since(Utc::now())
                                            .num_minutes()
                                            .max(1);
                                        format!(
                                            "Fetch latest poe.ninja prices for all tabs (auto every {}m, next ~{}m)",
                                            state.config.auto_price_refresh_mins, rem
                                        )
                                    } else {
                                        format!(
                                            "Fetch latest poe.ninja prices for all tabs (auto every {}m)",
                                            state.config.auto_price_refresh_mins
                                        )
                                    };
                                    if render_action_btn(
                                        ui,
                                        "Update Prices",
                                        108.0,
                                        !busy,
                                        ACCENT_GOLD,
                                        ACCENT_GOLD_DIM,
                                        Some(&price_tip),
                                    ) {
                                        self.handle
                                            .send(TrackerCommand::RefreshPrices { force: true });
                                    }
                                },
                            );

                            ui.add_space(ROW_GAP);

                            // --- Row 2 (`17px`): Status text + progress counter + [Quota]/[Trade] on EXACT same baseline (`row2_cy`) ---
                            let stash_pacing = state.quota.waiting_secs >= 0.8;
                            let trade_pacing = state.trade_quota.waiting_secs >= 0.8;
                            let trade_active = state.is_trade_query_active();
                            let is_pacing = stash_pacing || trade_pacing;
                            let show_bar = state.busy_message.is_some()
                                || state.sync_progress.is_some()
                                || state.character_gear_loading
                                || trade_active
                                || trade_pacing;

                            let (msg, col) = if let Some(busy_s) = &state.busy_message {
                                if stash_pacing {
                                    let reason = state
                                        .quota
                                        .pacing_reason
                                        .as_deref()
                                        .unwrap_or("GGG rate window");
                                    (
                                        format!(
                                            "{busy_s}  |  waiting {:.0}s for {reason}",
                                            state.quota.waiting_secs.ceil()
                                        ),
                                        ACCENT_AMBER,
                                    )
                                } else {
                                    (busy_s.clone(), ACCENT_GOLD)
                                }
                            } else if trade_pacing {
                                let reason = state
                                    .trade_quota
                                    .pacing_reason
                                    .as_deref()
                                    .unwrap_or("GGG Trade rate window");
                                let prefix = state
                                    .trade_busy_message
                                    .as_deref()
                                    .unwrap_or("GGG Trade API throttled");
                                (
                                    format!(
                                        "{prefix}  |  waiting {:.0}s for {reason}",
                                        state.trade_quota.waiting_secs.ceil()
                                    ),
                                    ACCENT_AMBER,
                                )
                            } else if trade_active {
                                let label = state
                                    .trade_busy_message
                                    .clone()
                                    .unwrap_or_else(|| "Querying GGG Trade API...".to_string());
                                (label, ACCENT_GOLD)
                            } else if state.character_gear_loading {
                                (
                                    format!(
                                        "Syncing character {}...",
                                        state.config.character_name
                                    ),
                                    ACCENT_GOLD,
                                )
                            } else if let Some(err_s) = &state.last_error {
                                (err_s.clone(), ACCENT_RED)
                            } else {
                                (state.status_banner.clone(), TEXT_SECONDARY)
                            };

                            let show_trade_quota = trade_pacing
                                || trade_active
                                || (self.active_tab == NavTab::Character
                                    && state.trade_quota.total_requests_sent > 0);
                            let (quota_bracket, quota_col) = if stash_pacing {
                                (
                                    format!(
                                        "[Quota wait {:.0}s]",
                                        state.quota.waiting_secs.ceil()
                                    ),
                                    ACCENT_AMBER,
                                )
                            } else if trade_pacing {
                                (
                                    format!(
                                        "[Trade wait {:.0}s]",
                                        state.trade_quota.waiting_secs.ceil()
                                    ),
                                    ACCENT_AMBER,
                                )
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
                                    (
                                        format!("[Trade {used}/{max}]"),
                                        if near_cap {
                                            ACCENT_AMBER
                                        } else if trade_active {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_MUTED
                                        },
                                    )
                                } else {
                                    ("[Trade safe]".to_string(), TEXT_MUTED)
                                }
                            } else if let Some(&(used, max, _)) = state.quota.rules.first() {
                                (
                                    format!("[Quota {used}/{max}]"),
                                    if show_bar { ACCENT_GREEN } else { TEXT_MUTED },
                                )
                            } else {
                                ("[Quota safe]".to_string(), TEXT_MUTED)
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
                                    RichText::new("GGG Stash API Rate-Limit Windows")
                                        .font(Self::font_semibold(11.0))
                                        .color(TEXT_PRIMARY),
                                );
                                for &(used, max, period) in &state.quota.rules {
                                    ui.label(
                                        RichText::new(format!(
                                            "{period}s window: {used}/{max}"
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_SECONDARY),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "Sent: {}   429s: {}",
                                        state.quota.total_requests_sent,
                                        state.quota.total_429s
                                    ))
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                                );
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("GGG Trade API Rate-Limit Windows")
                                        .font(Self::font_semibold(11.0))
                                        .color(ACCENT_GOLD),
                                );
                                for &(used, max, period) in &state.trade_quota.rules {
                                    ui.label(
                                        RichText::new(format!(
                                            "{period}s window: {used}/{max}"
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
                                    ui.label(
                                        RichText::new(format!(
                                            "Cooldown: {:.0}s ({why})",
                                            state.trade_quota.waiting_secs.ceil()
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(ACCENT_AMBER),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "Sent: {}   429s: {}",
                                        state.trade_quota.total_requests_sent,
                                        state.trade_quota.total_429s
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
                                ui.interact(
                                    msg_hit,
                                    ui.id().with("header_status_hover"),
                                    egui::Sense::hover(),
                                )
                                .on_hover_text(&msg);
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
                        },
                    );
                });
            },
        );
    }

    fn render_overview(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let div_rate = state.divine_chaos();
        let total_div = state.total_chaos / div_rate;
        let last_snap = state.snapshots.last();
        let last_delta_chaos = last_snap.map(|s| s.delta_chaos).unwrap_or(0.0);
        let last_div_rate = last_snap.map(|s| s.divine_chaos).unwrap_or(div_rate);
        let last_snap_val = if last_snap.is_some() {
            format_signed_chaos_or_div(last_delta_chaos, last_div_rate)
        } else {
            "+0.00 div".to_string()
        };
        let last_snap_col = if last_delta_chaos > 0.05 {
            ACCENT_GREEN
        } else if last_delta_chaos < -0.05 {
            ACCENT_RED
        } else {
            TEXT_PRIMARY
        };
        let last_watchdog = if state.snapshots.len() >= 2 {
            let n_snaps = state.snapshots.len();
            crate::tracker::analyze_snapshot_divergence(
                &state.snapshots[n_snaps - 2],
                &state.snapshots[n_snaps - 1],
                None,
            )
        } else {
            None
        };
        let (last_snap_age_hdr, last_snap_sub, last_snap_sub_tip): (
            Option<String>,
            String,
            Option<String>,
        ) = match last_snap {
            Some(s) => {
                // Keep the relative age readout fresh (~0% CPU: at most once every 30s)
                ui.ctx().request_repaint_after(Duration::from_secs(30));
                let age_hdr = format!("taken {}", format_relative_age(s.timestamp, Utc::now()));
                let sign = if s.delta_chaos >= 0.0 { "+" } else { "" };
                let alt_val = if s.delta_chaos.abs() >= last_div_rate.max(20.0) * 0.95 {
                    format!("{sign}{:.0} c", s.delta_chaos)
                } else {
                    format!("{sign}{:.2} div", s.delta_chaos / last_div_rate.max(20.0))
                };
                let flow_n = s.effective_flow_count();
                if s.duration_secs == 0 {
                    (Some(age_hdr), "Baseline snapshot".to_string(), None)
                } else if let Some(wd) = last_watchdog.as_ref().filter(|w| w.is_sign_inversion)
                {
                    (
                        Some(age_hdr),
                        wd.short_card_note.clone(),
                        Some(format!("{}\n{}", wd.summary_lines[0], wd.summary_lines[1])),
                    )
                } else if flow_n == 0 && s.delta_chaos < -0.05 {
                    (
                        Some(age_hdr),
                        format!("{alt_val} · Loss purely from price changes"),
                        Some(
                            "No items were lost. This value decrease is entirely from market price shifts on held items."
                                .to_string(),
                        ),
                    )
                } else if flow_n == 0 && s.delta_chaos > 0.05 {
                    (
                        Some(age_hdr),
                        format!("{alt_val} · Gain purely from price changes"),
                        Some(
                            "No item stacks changed. This value increase is entirely from market price shifts on held items."
                                .to_string(),
                        ),
                    )
                } else if flow_n > 0 {
                    let word = if flow_n == 1 {
                        "item change"
                    } else {
                        "item changes"
                    };
                    (Some(age_hdr), format!("{alt_val} · {flow_n} {word}"), None)
                } else {
                    (Some(age_hdr), format!("{alt_val} · No changes"), None)
                }
            }
            None => (None, "No snapshots yet".to_string(), None),
        };
        let div_hr = state.session_div_per_hour();
        let chaos_hr = state.session_chaos_per_hour();

        let outer_avail_w = ui.available_width().max(320.0);
        let outer_avail_h = ui.available_height();
        ui.vertical(|ui| {
            let content_top_y = ui.cursor().top();
            let avail_w = outer_avail_w.min(ui.available_width()).floor();
            let gap = 12.0;

                // 4 KPI Cards: 4-across on normal/wide screens, 2x2 grid when narrow
                let net_worth_sub = format!(
                    "{:.0} c  |  {} valued stacks",
                    state.total_chaos,
                    state.items.len()
                );
                let build_approx = (state.build_approx_chaos > 0.0).then_some(BuildApproxCardInfo {
                    total_chaos: state.build_approx_chaos,
                    div_rate,
                    priced: state.build_approx_priced,
                    total: state.build_approx_total,
                    gear_chaos: state.build_gear_chaos,
                    gear_priced: state.build_gear_priced,
                    gear_total: state.build_gear_total,
                    gems_chaos: state.build_gems_chaos,
                    gems_priced: state.build_gems_priced,
                    gems_total: state.build_gems_total,
                });
                if avail_w >= 720.0 {
                    let card_w = ((avail_w - gap * 3.0) / 4.0).floor();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;

                        render_net_worth_kpi_card(
                            ui,
                            card_w,
                            &format!("{total_div:.2} div"),
                            &net_worth_sub,
                            build_approx,
                        );
                        render_last_snapshot_kpi_card(
                            ui,
                            &mut self.icons,
                            state,
                            card_w,
                            last_snap_age_hdr.as_deref(),
                            &last_snap_val,
                            last_snap_col,
                            &last_snap_sub,
                            last_snap_sub_tip.as_deref(),
                            last_watchdog.as_ref(),
                        );
                        render_kpi_card(
                            ui,
                            card_w,
                            "FARMING RATE",
                            &format!("{div_hr:.2} div/hr"),
                            TEXT_PRIMARY,
                            &format!("{chaos_hr:.0} c/hr  (normalized 1h)"),
                        );
                        self.render_currency_rates_card(ui, state, card_w);
                    });
                } else {
                    let card_w = ((avail_w - gap) / 2.0).floor();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        render_net_worth_kpi_card(
                            ui,
                            card_w,
                            &format!("{total_div:.2} div"),
                            &net_worth_sub,
                            build_approx,
                        );
                        render_last_snapshot_kpi_card(
                            ui,
                            &mut self.icons,
                            state,
                            card_w,
                            last_snap_age_hdr.as_deref(),
                            &last_snap_val,
                            last_snap_col,
                            &last_snap_sub,
                            last_snap_sub_tip.as_deref(),
                            last_watchdog.as_ref(),
                        );
                    });
                    ui.add_space(gap);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        render_kpi_card(
                            ui,
                            card_w,
                            "FARMING RATE",
                            &format!("{div_hr:.2} div/hr"),
                            TEXT_PRIMARY,
                            &format!("{chaos_hr:.0} c/hr  (normalized 1h)"),
                        );
                        self.render_currency_rates_card(ui, state, card_w);
                    });
                }

                if !state.pending_price_spikes.is_empty() {
                    ui.add_space(10.0);
                    self.render_pending_price_spike_strip(ui, state, avail_w, div_rate);
                    ui.add_space(10.0);
                } else {
                    ui.add_space(16.0);
                }

                // Middle Split: Equal 50/50 cards with identical deterministic height
                let compact_mid = !state.pending_price_spikes.is_empty() && outer_avail_h < 760.0;
                let mid_card_h: f32 = if compact_mid { 248.0 } else { 318.0 };
                let chart_inner_h: f32 = (mid_card_h - 64.0).max(160.0);
                let alloc_take: usize = if compact_mid { 5 } else { 7 };
                let split_gap = 14.0;
                let render_chart_card = |ui: &mut egui::Ui,
                                         w: f32,
                                         chart_unit: &mut CurrencyUnit,
                                         clicked_dot_slot: &mut Option<usize>| {
                    column_card(ui, w, mid_card_h, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("NET WORTH HISTORY")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .selectable_label(
                                            *chart_unit == CurrencyUnit::Chaos,
                                            RichText::new("Chaos").font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        *chart_unit = CurrencyUnit::Chaos;
                                    }
                                    if ui
                                        .selectable_label(
                                            *chart_unit == CurrencyUnit::Divine,
                                            RichText::new("Divine").font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        *chart_unit = CurrencyUnit::Divine;
                                    }
                                },
                            );
                        });
                        ui.add_space(10.0);

                        if state.net_worth_history.is_empty() {
                            ui.add_space(if compact_mid { 64.0 } else { 96.0 });
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(
                                        "No stash snapshots recorded yet. Click Sync Stash to begin tracking.",
                                    )
                                    .color(TEXT_MUTED),
                                );
                            });
                        } else if let Some(dot_idx) = render_net_worth_chart(
                            ui,
                            &state.net_worth_history,
                            *chart_unit == CurrencyUnit::Divine,
                            chart_inner_h,
                        ) {
                            *clicked_dot_slot = Some(dot_idx);
                        }
                    });
                };

                let render_alloc_card = |ui: &mut egui::Ui, w: f32| {
                    column_card(ui, w, mid_card_h, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.set_min_height(22.0);
                            ui.label(
                                RichText::new("ASSET ALLOCATION")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(10.0);

                        if state.category_totals.is_empty() {
                            ui.add_space(if compact_mid { 64.0 } else { 96.0 });
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Category breakdown appears after your first sync.")
                                        .color(TEXT_MUTED),
                                );
                            });
                        } else {
                            let denom = state.total_chaos.max(1.0);
                            let rows: Vec<_> = state.category_totals.iter().take(alloc_take).collect();
                            for (idx, (cat, chaos)) in rows.iter().enumerate() {
                                let share = (*chaos / denom).clamp(0.0, 1.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{:.0}%", share * 100.0))
                                                    .font(Self::font_mono(11.0))
                                                    .color(TEXT_MUTED),
                                            );
                                            ui.add_space(8.0);
                                            ui.label(
                                                RichText::new(format_chaos_or_div(
                                                    *chaos, div_rate,
                                                ))
                                                .font(Self::font_mono(11.5))
                                                .color(ACCENT_GOLD),
                                            );
                                            ui.add_space(8.0);
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(cat)
                                                                .font(FontId::proportional(12.0))
                                                                .color(TEXT_PRIMARY),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                let (bar_r, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 4.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    bar_r,
                                    CornerRadius::same(2),
                                    BORDER_SUBTLE,
                                );
                                ui.painter().rect_filled(
                                    egui::Rect::from_min_size(
                                        bar_r.min,
                                        Vec2::new((bar_r.width() * share as f32).max(2.0), 4.0),
                                    ),
                                    CornerRadius::same(2),
                                    category_color(cat),
                                );
                                if idx + 1 < rows.len() {
                                    ui.add_space(10.0);
                                }
                            }
                        }
                    });
                };

                let mut clicked_chart_dot: Option<usize> = None;
                // Equal 50/50 split between Net Worth History and Asset Allocation
                if avail_w >= 720.0 {
                    let half_w = ((avail_w - split_gap) * 0.5).floor();
                    let right_half_w = (avail_w - split_gap - half_w).floor();
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = split_gap;
                        render_chart_card(ui, half_w, &mut self.chart_unit, &mut clicked_chart_dot);
                        render_alloc_card(ui, right_half_w);
                    });
                } else {
                    render_chart_card(ui, avail_w, &mut self.chart_unit, &mut clicked_chart_dot);
                    ui.add_space(14.0);
                    render_alloc_card(ui, avail_w);
                }
                if let Some(dot_idx) = clicked_chart_dot {
                    self.jump_to_snapshot_from_chart(state, dot_idx);
                }

                ui.add_space(16.0);

                // Top Holdings Card: dynamically stretches downward to fill remaining window height.
                // Completely independent of Stash & Bag tab checkboxes AND excludes live Backpack
                // stacks so withdrawing currency from stash never duplicates rows here!
                let stash_holdings: Vec<&PricedItemRow> = state
                    .items
                    .iter()
                    .filter(|r| r.source_tab != "Backpack")
                    .collect();
                let used_above_h = (ui.cursor().top() - content_top_y).max(0.0);
                let remaining_h = (outer_avail_h - used_above_h).floor().max(180.0);
                column_card(ui, avail_w, remaining_h, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("TOP HOLDINGS ({})", stash_holdings.len()))
                                .font(Self::font_semibold(10.5))
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(
                                    RichText::new("View All Items")
                                        .font(FontId::proportional(11.5))
                                        .color(ACCENT_GOLD),
                                )
                                .clicked()
                            {
                                self.switch_tab(NavTab::Inventory);
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if stash_holdings.is_empty() {
                        ui.label(
                            RichText::new("No priced items loaded yet.").color(TEXT_MUTED),
                        );
                    } else {
                        // Compute exact remaining vertical space inside `column_card` and subtract
                        // the table header (24px) + spacing (10px) so rows never clip or push the
                        // card past `remaining_h`.
                        let card_inner_rem =
                            (ui.max_rect().bottom() - ui.cursor().top()).max(110.0);
                        let table_h = (card_inner_rem - 34.0).floor().max(76.0);
                        self.render_compact_top_table(ui, &stash_holdings, div_rate, table_h);
                    }
                });
        });
    }

    fn render_compact_top_table(
        &mut self,
        ui: &mut egui::Ui,
        rows: &[&PricedItemRow],
        div_rate: f64,
        table_h: f32,
    ) {
        let override_offset = self
            .scroll_feels
            .entry("top_holdings")
            .or_default()
            .begin(ui.ctx(), ui.layer_id());
        let row_h = 30.0;

        let mut body_out: Option<egui::scroll_area::ScrollAreaOutput<()>> = None;
        egui::ScrollArea::horizontal()
            .id_salt("top_holdings_hscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut tb = TableBuilder::new(ui)
                    .striped(true)
                    .resizable(false)
                    .max_scroll_height(table_h)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
                if let Some(off) = override_offset {
                    tb = tb.vertical_scroll_offset(off);
                }
                let out = tb
                    .column(Column::remainder().at_least(170.0))
                    .column(Column::exact(92.0))
                    .column(Column::exact(96.0))
                    .column(Column::exact(52.0))
                    .column(Column::exact(84.0))
                    .column(Column::exact(92.0))
                    .column(Column::exact(122.0))
                    .header(24.0, |mut h| {
                        for title in [
                            "ITEM",
                            "CATEGORY",
                            "SOURCE",
                            "QTY",
                            "UNIT",
                            "TOTAL",
                            "LAST 7 DAYS",
                        ] {
                            h.col(|ui| {
                                ui.label(
                                    RichText::new(title)
                                        .font(Self::font_semibold(10.0))
                                        .color(TEXT_MUTED),
                                );
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h, rows.len(), |mut r| {
                            let row = rows[r.index()];
                            r.col(|ui| {
                                self.icons.paint_icon(ui, &row.icon, 22.0);
                                ui.add_space(6.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.name)
                                            .font(FontId::proportional(12.5))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.category)
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&row.source_tab)
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .truncate(),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format!("{}", row.quantity))
                                        .font(Self::font_mono(12.0))
                                        .color(TEXT_PRIMARY),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format_chaos_or_div(row.unit_chaos, div_rate))
                                        .font(Self::font_mono(11.5))
                                        .color(TEXT_SECONDARY),
                                );
                            });
                            r.col(|ui| {
                                ui.label(
                                    RichText::new(format_chaos_or_div(row.total_chaos, div_rate))
                                        .font(Self::font_mono_bold(12.0))
                                        .color(ACCENT_GOLD),
                                );
                            });
                            r.col(|ui| {
                                render_trend_7d(ui, &row.sparkline, row.change_7d_pct);
                            });
                        });
                    });
                body_out = Some(out);
            });
        if let Some(out) = body_out {
            self.scroll_feels
                .entry("top_holdings")
                .or_default()
                .end(ui.ctx(), &out, ui.painter());
        }
    }

    fn render_snapshots(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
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
            let snap_btn_size = Vec2::new(112.0, 24.0);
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
                let (rect, resp) = ui.allocate_exact_size(snap_btn_size, sense);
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
                let fg = if enabled { fg_enabled } else { TEXT_MUTED };
                let p = ui.painter();
                p.rect(
                    rect,
                    CornerRadius::same(4),
                    fill,
                    Stroke::new(1.0_f32, stroke_col),
                    egui::StrokeKind::Inside,
                );
                let galley = p.layout_no_wrap(label.to_string(), btn_font.clone(), fg);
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
                Vec2::new(ui.available_width(), snap_btn_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new("FULL-ECONOMY SNAPSHOTS")
                            .font(Self::font_semibold(10.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if sync_running {
                            if paint_snap_btn(
                                ui,
                                "Stop Sync",
                                true,
                                ACCENT_RED,
                                ACCENT_RED,
                                Some("Stop the running stash sync"),
                            ) {
                                self.handle.cancel_stash_sync();
                            }
                        } else if paint_snap_btn(
                            ui,
                            "Take Snapshot",
                            !busy,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some("Sync tracked stash tabs and record a full-economy snapshot"),
                        ) {
                            self.handle.send(TrackerCommand::RefreshTrackedStash);
                        }

                        if paint_snap_btn(
                            ui,
                            "Reset Session",
                            true,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some("Reset active session baseline and normalized 1h div/hr rate"),
                        ) {
                            self.handle.send(TrackerCommand::ResetSession);
                        }

                        if paint_snap_btn(
                            ui,
                            "Compact DB",
                            true,
                            ACCENT_GOLD,
                            ACCENT_GOLD_DIM,
                            Some("Promote aged snapshots to compressed archives (7d / 30d / 180d+) and VACUUM all SQLite tiers"),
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
                        ui.label(
                            RichText::new(format!("SQLite DB: {db_mb:.2} MB"))
                                .font(Self::font_mono(11.0))
                                .color(TEXT_SECONDARY),
                        )
                        .on_hover_text(format!(
                            "Hot DB (<7d): {hot_mb:.2} MB ({hot_snaps} snapshots, {} hot delta rows)\nCompressed Archives (7d / 30d / 180d+): {arch_mb:.2} MB ({} archived snapshots, {} in RAM cache)",
                            state.db_stats.total_delta_rows,
                            state.db_stats.archived_snapshots,
                            state.archived_detail_cache.len(),
                        ));
                    });
                },
            );
            ui.add_space(5.0);
            let last_delta = state.snapshots.last().map(|s| s.delta_chaos).unwrap_or(0.0);
            let next_str = if state.config.auto_snapshot_mins == 0 {
                "Auto: manual".to_string()
            } else if let Some(next_at) = state.next_auto_snapshot_at {
                let rem_mins = next_at
                    .signed_duration_since(Utc::now())
                    .num_minutes()
                    .max(1);
                format!(
                    "Auto: every {}m (next ~{}m)",
                    state.config.auto_snapshot_mins, rem_mins
                )
            } else {
                format!("Auto: every {}m", state.config.auto_snapshot_mins)
            };
            let summary = format!(
                "Snapshots: {}   |   Last: {}   |   Best Gain: {}   |   Rate: {:.2} div/hr   |   {}",
                total_snaps,
                format_signed_chaos_or_div(last_delta, div_rate),
                format_signed_chaos_or_div(best_delta, div_rate),
                state.session_div_per_hour(),
                next_str,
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
                        RichText::new("No economy snapshots recorded yet")
                            .font(Self::font_semibold(14.0))
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(6.0);
                    let empty_hint = if state.config.auto_snapshot_mins > 0 {
                        format!(
                            "Click Take Snapshot above (or wait for the automatic {}-minute sync) to record your full stash valuation and per-item economy diffs.",
                            state.config.auto_snapshot_mins
                        )
                    } else {
                        "Click Take Snapshot above to record your full stash valuation and per-item economy diffs.".to_string()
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
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SNAPSHOTS (NEWEST FIRST)")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("<7d hot · 7d / 30d / 180d archives")
                                .font(FontId::proportional(10.0))
                                .color(TEXT_MUTED),
                        )
                        .on_hover_text(
                            "Lossless 4-tier storage: <7d hot in poe-wealth.db, 7-30d in poe-wealth-7d.db (L3), 30-180d in poe-wealth-30d.db (L6), and 180d+ in poe-wealth-180d.db (L9). Full item & price details are never pruned.",
                        );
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
                            "base".to_string()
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
                                        let ts_col_w = p
                                            .layout_no_wrap(
                                                "0000-00-00 00:00".to_string(),
                                                Self::font_mono(10.5),
                                                TEXT_MUTED,
                                            )
                                            .size()
                                            .x
                                            + 8.0;
                                        let span_col_w = p
                                            .layout_no_wrap(
                                                "99.9h".to_string(),
                                                Self::font_mono(10.0),
                                                TEXT_MUTED,
                                            )
                                            .size()
                                            .x
                                            + 8.0;
                                        let method_col_w = p
                                            .layout_no_wrap(
                                                "manual".to_string(),
                                                Self::font_mono(10.0),
                                                TEXT_MUTED,
                                            )
                                            .size()
                                            .x
                                            + 10.0;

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
                                            p.rect_filled(
                                                fx_r,
                                                CornerRadius::same(3),
                                                Color32::from_rgb(29, 24, 16),
                                            );
                                            p.rect_stroke(
                                                fx_r,
                                                CornerRadius::same(3),
                                                Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
                                                egui::StrokeKind::Inside,
                                            );
                                            p.text(
                                                fx_r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "FX",
                                                Self::font_semibold(8.5),
                                                ACCENT_AMBER,
                                            );
                                        }
                                        p.galley(
                                            egui::pos2(delta_x, cy - delta_g.size().y * 0.5),
                                            delta_g,
                                            delta_col,
                                        );

                                        if main_resp.clicked() {
                                            row_clicked = true;
                                        }
                                        if let Some(ref wd) = row_watchdog {
                                            main_resp.on_hover_ui(|ui| {
                                                render_fx_watchdog_tooltip(
                                                    &mut self.icons,
                                                    ui,
                                                    state,
                                                    wd,
                                                );
                                            });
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
                                        del_resp.on_hover_text(
                                            "Delete this snapshot from SQLite history",
                                        );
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
                if let Some(sid) = delete_snap_id {
                    self.handle.send(TrackerCommand::DeleteSnapshot(sid));
                }
            });

            // Right Card: Full-Economy Item Diff Breakdown (stationary card & eyebrow, 240ms inner dissolve)
            let mut snap_slots: Vec<(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)> =
                Vec::with_capacity(2);
            column_card(ui, right_w, list_h, |ui| {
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

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("ECONOMY DIFF BREAKDOWN")
                                .font(Self::font_semibold(10.5))
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let del_btn = egui::Button::new(
                                    RichText::new("Delete")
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
                                if ui
                                    .add(del_btn)
                                    .on_hover_text("Delete this snapshot from SQLite history")
                                    .clicked()
                                {
                                    self.handle.send(TrackerCommand::DeleteSnapshot(snap.id));
                                }
                                ui.add_space(8.0);
                                let ds = next_shape_idx(ui.ctx(), ui.layer_id());
                                let delta_lbl_resp = ui.label(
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
                                );
                                if let Some(ref wd) = sel_watchdog {
                                    delta_lbl_resp.on_hover_ui(|ui| {
                                        render_fx_watchdog_tooltip(&mut self.icons, ui, state, wd);
                                    });
                                    ui.add_space(6.0);
                                    let fx_btn = egui::Button::new(
                                        RichText::new("FX")
                                            .font(Self::font_semibold(9.5))
                                            .color(ACCENT_AMBER),
                                    )
                                    .fill(Color32::from_rgb(29, 24, 16))
                                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                                    .corner_radius(CornerRadius::same(3))
                                    .min_size(Vec2::new(24.0, 18.0));
                                    ui.add(fx_btn).on_hover_ui(|ui| {
                                        render_fx_watchdog_tooltip(&mut self.icons, ui, state, wd);
                                    });
                                }
                                let de = next_shape_idx(ui.ctx(), ui.layer_id());
                                snap_slots.push((ds, de, c0));
                            },
                        );
                    });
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
                        "baseline".to_string()
                    } else if snap.duration_secs < 3600 {
                        format!("{}m span", (snap.duration_secs / 60).max(1))
                    } else {
                        format!("{:.1}h span", snap.duration_secs as f64 / 3600.0)
                    };
                    let build_lbl = if snap.build_character.is_empty() {
                        "Build".to_string()
                    } else {
                        format!("Build ({})", snap.build_character)
                    };
                    let build_meta = if snap.build_chaos > 0.0 {
                        let b_val = format_chaos_or_div(snap.build_chaos, snap.divine_chaos);
                        if snap.build_delta_chaos.abs() >= 1.0 {
                            format!(
                                "  |  {build_lbl}: ~{b_val} ({})",
                                format_signed_chaos_or_div(
                                    snap.build_delta_chaos,
                                    snap.divine_chaos
                                )
                            )
                        } else {
                            format!("  |  {build_lbl}: ~{b_val}")
                        }
                    } else {
                        String::new()
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{}  |  Net Worth: {}  |  {} item changes ({}){build_meta}",
                                local_t.format("%Y-%m-%d %H:%M"),
                                format_chaos_or_div(snap.total_chaos, snap.divine_chaos),
                                eff_flow_count,
                                span_lbl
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

                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::ItemFlow,
                            format!("Item Flow ({eff_flow_count})"),
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
                        }
                        let filtered_cnt = state
                            .filtered_spikes_by_snapshot
                            .get(&snap.id)
                            .map(Vec::len)
                            .unwrap_or(0);
                        let price_tab_lbl = if filtered_cnt > 0 {
                            format!("Price Changes ({eff_price_count} · {filtered_cnt} filtered)")
                        } else {
                            format!("Price Changes ({eff_price_count})")
                        };
                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::PriceChanges,
                            price_tab_lbl,
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
                        }
                        if render_sub_tab(
                            ui,
                            self.snapshot_diff_tab == SnapshotDiffTab::GearUpgrades,
                            format!("Gear Upgrades ({})", snap.gear_events.len()),
                        ) {
                            self.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match self.snapshot_diff_tab {
                                SnapshotDiffTab::ItemFlow | SnapshotDiffTab::PriceChanges => {
                                    if archive_loading {
                                        ui.label(
                                            RichText::new("Archive...")
                                                .font(Self::font_mono(10.5))
                                                .color(TEXT_MUTED),
                                        );
                                    } else {
                                        let (active_val, active_lbl) = match self.snapshot_diff_tab
                                        {
                                            SnapshotDiffTab::ItemFlow => (item_flow_chaos, "Flow"),
                                            SnapshotDiffTab::PriceChanges => {
                                                (shown_price_shift, "Shift")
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
                                        ui.label(
                                            RichText::new(format!(
                                                "{active_lbl}: {}",
                                                format_signed_chaos_or_div(
                                                    active_val,
                                                    snap.divine_chaos
                                                )
                                            ))
                                            .font(Self::font_mono(10.5))
                                            .color(col),
                                        );
                                    }
                                }
                                SnapshotDiffTab::GearUpgrades => {
                                    let char_prefix = if snap.build_character.is_empty() {
                                        String::new()
                                    } else {
                                        format!("{} · ", snap.build_character)
                                    };
                                    if snap.build_delta_chaos.abs() >= 1.0 {
                                        let col = if snap.build_delta_chaos > 0.0 {
                                            ACCENT_GREEN
                                        } else {
                                            ACCENT_RED
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{char_prefix}Build Δ: {}",
                                                format_signed_chaos_or_div(
                                                    snap.build_delta_chaos,
                                                    snap.divine_chaos
                                                )
                                            ))
                                            .font(Self::font_mono(10.5))
                                            .color(col),
                                        );
                                    } else if snap.build_chaos > 0.0 {
                                        ui.label(
                                            RichText::new(format!(
                                                "{char_prefix}Build: ~{}",
                                                format_chaos_or_div(
                                                    snap.build_chaos,
                                                    snap.divine_chaos
                                                )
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
                                        RichText::new("Decompressing archived snapshot details...")
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            } else if deltas.is_empty() {
                                let empty_msg = if snap.duration_secs == 0 {
                                    format!(
                                        "Baseline snapshot captured ({} across {} valued stacks). Your next snapshot will diff every gained and spent item against this economy state.",
                                        format_chaos_or_div(snap.total_chaos, snap.divine_chaos),
                                        snap.item_count
                                    )
                                } else if snap.delta_chaos.abs() >= 1.0 {
                                    format!(
                                        "No item stack quantity changes recorded for this snapshot. The {} net worth change came purely from market price changes on held items (open Price Changes to inspect).",
                                        format_signed_chaos_or_div(
                                            snap.delta_chaos,
                                            snap.divine_chaos
                                        )
                                    )
                                } else {
                                    "No item stack changes above your minimum item threshold recorded for this snapshot."
                                        .to_string()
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
                                let diff_out = sa.show(ui, |ui| {
                                    for item in deltas {
                                        ui.horizontal(|ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(2.0);
                                                    let is_spent = item.quantity < 0;
                                                    ui.label(
                                                        RichText::new(format_signed_chaos_or_div(
                                                            item.total_chaos,
                                                            snap.divine_chaos,
                                                        ))
                                                        .font(Self::font_mono_bold(12.0))
                                                        .color(if is_spent {
                                                            ACCENT_RED
                                                        } else {
                                                            ACCENT_GOLD
                                                        }),
                                                    );
                                                    ui.add_space(8.0);
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            self.icons
                                                                .paint_icon(ui, &item.icon, 20.0);
                                                            ui.add_space(4.0);
                                                            let qty_txt = if item.quantity > 0 {
                                                                format!("+{}x", item.quantity)
                                                            } else {
                                                                format!("{}x", item.quantity)
                                                            };
                                                            ui.label(
                                                                RichText::new(qty_txt)
                                                                    .font(Self::font_mono(11.5))
                                                                    .color(if is_spent {
                                                                        ACCENT_RED
                                                                    } else {
                                                                        ACCENT_GREEN
                                                                    }),
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&item.name)
                                                                        .font(FontId::proportional(
                                                                            12.5,
                                                                        ))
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
                                    }
                                });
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
                                        RichText::new("Decompressing archived snapshot details...")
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

                                    if render_price_pill(
                                        ui,
                                        !self.price_changes_show_filtered,
                                        false,
                                        format!("Market Shifts ({eff_price_count})"),
                                    ) {
                                        self.price_changes_show_filtered = false;
                                    }
                                    if render_price_pill(
                                        ui,
                                        self.price_changes_show_filtered,
                                        !snap_filtered.is_empty(),
                                        format!("Filtered Spikes ({})", snap_filtered.len()),
                                    ) {
                                        self.price_changes_show_filtered = true;
                                    }

                                    if !snap_filtered.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Avoided: +{}",
                                                        format_chaos_or_div(
                                                            total_avoided_chaos,
                                                            snap.divine_chaos
                                                        )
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
                                            "vendor_cap" => "capped via 3:1 vendor rule",
                                            "card_cap" => "capped via card turn-in reward",
                                            "quarantined" => "held pending 7-day check",
                                            "rejected" => "kept at historic price",
                                            "reverted" => "scrubbed from snapshot history",
                                            _ => "clamped to safe ceiling",
                                        };
                                        format!(
                                            "Spotted speculative API price on {} ({} -> {}, {action_txt})",
                                            sp.name,
                                            format_chaos_or_div(
                                                sp.raw_unit_chaos,
                                                snap.divine_chaos
                                            ),
                                            format_chaos_or_div(
                                                sp.safe_unit_chaos,
                                                snap.divine_chaos
                                            ),
                                        )
                                    } else {
                                        format!(
                                            "Spotted {} speculative API price spikes (+{} bloat avoided)",
                                            snap_filtered.len(),
                                            format_chaos_or_div(
                                                total_avoided_chaos,
                                                snap.divine_chaos
                                            )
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
                                                            RichText::new("Inspect ->")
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
                                                RichText::new(
                                                    "No speculative or anomalous API price spikes were spotted on held items for this snapshot.",
                                                )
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
                                                            "3:1 VENDOR CAP",
                                                            ACCENT_GOLD,
                                                            Color32::from_rgb(29, 24, 16),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "card_cap" => (
                                                            "CARD TURN-IN CAP",
                                                            ACCENT_GOLD,
                                                            Color32::from_rgb(29, 24, 16),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "quarantined" => (
                                                            "QUARANTINED",
                                                            ACCENT_AMBER,
                                                            Color32::from_rgb(31, 23, 15),
                                                            ACCENT_GOLD_DIM,
                                                        ),
                                                        "rejected" => (
                                                            "EXCLUDED",
                                                            TEXT_SECONDARY,
                                                            Color32::from_rgb(22, 26, 35),
                                                            BORDER_STRONG,
                                                        ),
                                                        "reverted" => (
                                                            "REVERTED",
                                                            ACCENT_GREEN,
                                                            Color32::from_rgb(16, 28, 23),
                                                            Color32::from_rgb(44, 92, 70),
                                                        ),
                                                        _ => (
                                                            "FILTERED",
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
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "+{} avoided",
                                                                    format_chaos_or_div(
                                                                        sp.avoided_chaos,
                                                                        snap.divine_chaos
                                                                    )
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
                                                                    ui.add_space(4.0);
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "{}x",
                                                                            sp.quantity
                                                                        ))
                                                                        .font(Self::font_mono(11.0))
                                                                        .color(TEXT_MUTED),
                                                                    );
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
                                        "Baseline snapshot: subsequent snapshots record per-item market price changes on all held stacks.".to_string()
                                    } else if is_legacy_unrecorded_price_only
                                        && market_shift_chaos.abs() >= 1.0
                                    {
                                        format!(
                                            "Net market price shift was {}, but per-item price rows were not yet recorded for this earlier snapshot. All new snapshots track every held item's price change automatically.",
                                            format_signed_chaos_or_div(
                                                market_shift_chaos,
                                                snap.divine_chaos
                                            )
                                        )
                                    } else if eff_flow_count > 0
                                        && market_shift_chaos.abs() >= 1.0
                                    {
                                        format!(
                                            "No market price changes on held items for this snapshot (poe.ninja prices did not update between snapshots). The {} difference between total net worth delta and the Item Flow list comes from small stack changes below your minimum item threshold.",
                                            format_signed_chaos_or_div(
                                                market_shift_chaos,
                                                snap.divine_chaos
                                            )
                                        )
                                    } else {
                                        "No significant market price shifts on held items for this snapshot.".to_string()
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
                                    let p_out = sa.show(ui, |ui| {
                                        for item in price_deltas {
                                            let div_floor = snap.divine_chaos.max(20.0);
                                            let can_revert_spike = !item
                                                .name
                                                .eq_ignore_ascii_case("Divine Orb")
                                                && !item.name.eq_ignore_ascii_case("Chaos Orb")
                                                && item.total_chaos >= div_floor * 1.5
                                                && (item.prev_unit_chaos <= 0.01
                                                    || item.curr_unit_chaos
                                                        >= item.prev_unit_chaos * 1.5);
                                            ui.horizontal(|ui| {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.add_space(2.0);
                                                        if can_revert_spike {
                                                            let rev_btn = egui::Button::new(
                                                                RichText::new("Revert Spike")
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
                                                                .on_hover_text(
                                                                    "Remove this bogus price spike from this snapshot, subsequent tainted snapshots, and your rolling baseline",
                                                                )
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
                                                        ui.add_space(10.0);
                                                        let range_txt = format_price_change_pair(
                                                            &item.name,
                                                            item.prev_unit_chaos,
                                                            item.curr_unit_chaos,
                                                            snap.divine_chaos,
                                                        );
                                                        ui.label(
                                                            RichText::new(range_txt)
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
                                                                    ui, &item.icon, 20.0,
                                                                );
                                                                ui.add_space(4.0);
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{}x",
                                                                        item.quantity
                                                                    ))
                                                                    .font(Self::font_mono(11.0))
                                                                    .color(TEXT_MUTED),
                                                                );
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        RichText::new(&item.name)
                                                                            .font(FontId::proportional(
                                                                                12.5,
                                                                            ))
                                                                            .color(if is_drop {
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
                                        }
                                    });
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
                                if render_scope_pill(
                                    ui,
                                    !self.gear_upgrades_all_history,
                                    format!("This Snapshot ({})", snap_events.len()),
                                ) {
                                    self.gear_upgrades_all_history = false;
                                }
                                if render_scope_pill(
                                    ui,
                                    self.gear_upgrades_all_history,
                                    format!("All History ({})", all_events.len()),
                                ) {
                                    self.gear_upgrades_all_history = true;
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if state.char_snapshot_queued {
                                            let q_txt = if state.queued_gear_snapshot_events > 0 {
                                                format!(
                                                    "{} queued -> next snapshot",
                                                    state.queued_gear_snapshot_events
                                                )
                                            } else {
                                                "Char sync queued -> next snapshot".to_string()
                                            };
                                            ui.label(
                                                RichText::new(q_txt)
                                                    .font(Self::font_mono(10.0))
                                                    .color(Color32::from_rgb(138, 206, 178)),
                                            );
                                        } else if snap.gear_chaos > 0.0 || snap.gems_chaos > 0.0 {
                                            ui.label(
                                                RichText::new(format!(
                                                    "Gear ~{} · Gems ~{}",
                                                    format_chaos_or_div(
                                                        snap.gear_chaos,
                                                        snap.divine_chaos
                                                    ),
                                                    format_chaos_or_div(
                                                        snap.gems_chaos,
                                                        snap.divine_chaos
                                                    )
                                                ))
                                                .font(Self::font_mono(10.0))
                                                .color(TEXT_MUTED),
                                            );
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);

                            let active_events: &[crate::db::CharacterGearEvent] =
                                if self.gear_upgrades_all_history {
                                    all_events.as_slice()
                                } else {
                                    snap_events.as_slice()
                                };
                            let gear_diff_h = (diff_h - 30.0).max(100.0);

                            if active_events.is_empty() {
                                let empty_msg = if self.gear_upgrades_all_history {
                                    "No build upgrades recorded in this league yet. Run Sync Char on the Character tab after swapping gear or skill gems; detected upgrades queue automatically into the next global snapshot."
                                        .to_string()
                                } else if !all_events.is_empty() {
                                    format!(
                                        "No gear or gem upgrades were committed in this snapshot ({} total event{} recorded across league history, open All History to inspect).",
                                        all_events.len(),
                                        if all_events.len() == 1 { "" } else { "s" }
                                    )
                                } else {
                                    "No gear or gem upgrades recorded for this snapshot. Run Sync Char after upgrading gear or gems to queue changes into the next global snapshot."
                                        .to_string()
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
                                            let initial = if is_gem { "G" } else { "I" };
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
                                                    ("Unequipped".to_string(), TEXT_MUTED)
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
                                                    ("Equipped".to_string(), TEXT_MUTED)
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
                                            (
                                                format!("Paid {}", format_chaos_or_div(pc, ev_div)),
                                                Color32::from_rgb(138, 200, 178),
                                            )
                                        } else if ev.paid_currency.as_deref() == Some("self_found")
                                        {
                                            ("Self-Found".to_string(), TEXT_MUTED)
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
                                                "GEM",
                                            )
                                        } else {
                                            (
                                                Color32::from_rgb(38, 30, 18),
                                                ACCENT_GOLD_DIM,
                                                ACCENT_GOLD,
                                                "GEAR",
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
                                            title_txt.push_str(" · Queued");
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
                                                    "Upgraded roll".to_string()
                                                } else {
                                                    format!("Replaced {}", ev.old_name)
                                                }
                                            }
                                            "equipped" => "Equipped".to_string(),
                                            "unequipped" => "Unequipped".to_string(),
                                            _ => "Updated".to_string(),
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
    fn render_pending_price_spike_strip(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        outer_w: f32,
        div_rate: f64,
    ) {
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
                                              size: Vec2,
                                              fg_col: Color32,
                                              border_col: Color32,
                                              hover_border: Color32,
                                              tip: &str|
                         -> bool {
                            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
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
                            let galley = p.layout_no_wrap(
                                label.to_string(),
                                Self::font_semibold(11.0),
                                fg_col,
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
                                    "Keep Historic",
                                    Vec2::new(100.0, 26.0),
                                    TEXT_PRIMARY,
                                    BORDER_STRONG,
                                    ACCENT_RED,
                                    "Reject this spike as a wash-trade or outlier, keep clamped to historic price, and dismiss alert",
                                ) {
                                    action_decision = Some((spike.item_key.clone(), false));
                                }

                                if paint_gate_btn(
                                    ui,
                                    "Confirm Organic",
                                    Vec2::new(116.0, 26.0),
                                    ACCENT_GOLD,
                                    ACCENT_GOLD_DIM,
                                    ACCENT_GOLD,
                                    "Confirm this 7-day price growth is genuine and unlock it in Net Worth, Stash, and future Snapshots",
                                ) {
                                    action_decision = Some((spike.item_key.clone(), true));
                                }

                                if inner_w >= 680.0 {
                                    ui.add_space(4.0);
                                    render_spike_verification_graph(ui, spike, div_rate);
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
                                                let line1 = format!(
                                                    "SUSPICIOUS GROWTH{queue_tag}  ·  {}× {}{var_tag} ({}) · Is this spike organic?",
                                                    spike.quantity, spike.name, spike.category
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
                                                let line2 = format!(
                                                    "Historic: {hist_s} -> poe.ninja: {spiked_s} (+{jump_s} held out of Net Worth, div/hr & Snapshots) · {}",
                                                    spike.reason_summary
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

    fn render_inventory(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let div_rate = state.divine_chaos();
        let avail_w = (ui.available_width() - 2.0).max(320.0);
        let avail_h = ui.available_height().max(320.0);

        let playable_tabs: Vec<&crate::poe_api::StashTabMeta> = state
            .stash_tabs
            .iter()
            .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
            .collect();

        let items_ptr = std::sync::Arc::as_ptr(&state.items) as usize;
        if self.stash_cat_items_ptr != items_ptr {
            let mut names: Vec<String> = state
                .items
                .iter()
                .map(|r| r.category.clone())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            names.sort();
            self.stash_cat_names = names;
            self.stash_cat_items_ptr = items_ptr;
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
                    let tabs_out = sa.show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let row_w = (ui.available_width() - 2.0).max(110.0);
                        let strip_w = (row_w - 26.0).max(86.0);
                        let strip_h = 25.0;

                        for tab in &playable_tabs {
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
                    });
                    self.scroll_feels
                        .entry("tracked_tabs")
                        .or_default()
                        .end(ui.ctx(), &tabs_out, ui.painter());
                }
            });

            // Compute/reuse cached Stash filtered item indices so 60-240 Hz scroll & hover frames
            // skip O(N) string scans and O(N log N) sorting whenever inputs haven't changed!
            let cur_stamp = (
                items_ptr,
                self.filter_tab_id.clone(),
                self.filter_category.clone(),
                self.search_query.clone(),
                self.sort_col,
                self.sort_desc,
            );
            if self.stash_cache_stamp.as_ref() != Some(&cur_stamp) {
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
                self.stash_cache_stamp = Some(cur_stamp);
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
                        let table_h = (table_card_h - 68.0).max(160.0);

                        let inv_ctx = ui.ctx().clone();
                        let inv_layer = ui.layer_id();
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
                        egui::ScrollArea::horizontal()
                            .id_salt("inventory_table_hscroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut tb = TableBuilder::new(ui)
                                    .striped(true)
                                    .resizable(false)
                                    .max_scroll_height(table_h)
                                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
                                if let Some(off) = inv_offset {
                                    tb = tb.vertical_scroll_offset(off);
                                }
                                let out = tb
                                    .column(Column::remainder().at_least(160.0))
                                    .column(Column::exact(88.0))
                                    .column(Column::exact(92.0))
                                    .column(Column::exact(50.0))
                                    .column(Column::exact(82.0))
                                    .column(Column::exact(90.0))
                                    .column(Column::exact(122.0))
                                    .header(26.0, |mut h| {
                                        for (col_id, label) in cols {
                                            h.col(|ui| {
                                                let active = self.sort_col == col_id;
                                                let suffix = if active {
                                                    if self.sort_desc { " v" } else { " ^" }
                                                } else {
                                                    ""
                                                };
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(format!(
                                                                "{label}{suffix}"
                                                            ))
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
                                            });
                                        }
                                    })
                                    .body(|body| {
                                        let bs = next_shape_idx(&inv_ctx, inv_layer);
                                        let row_count = self.stash_filtered_indices.len();
                                        body.rows(inv_row_h, row_count, |mut row_ui| {
                                            let row =
                                                &state.items[self.stash_filtered_indices[row_ui.index()]];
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
                                        });
                                        let be = next_shape_idx(&inv_ctx, inv_layer);
                                        body_range = Some((bs, be));
                                    });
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
                        );
                        }
                    });
                    self.inv_dissolve
                        .apply(ui.ctx(), ui.layer_id(), &inv_slots);
                },
            );
        });
    }

    /// Shows an authentic Path of Exile floating tooltip strictly after hovering & holding
    /// the pointer over an item's icon or name in the Stash table for at least 3 seconds.
    fn update_and_render_stash_hover_tooltip(
        &mut self,
        ctx: &egui::Context,
        state: &TrackerState,
        hovered: Option<(String, &PricedItemRow, egui::Pos2)>,
        div_rate: f64,
    ) {
        const HOLD_DELAY: Duration = Duration::from_secs(3);
        const FADE_IN_SECS: f32 = 0.16;

        let Some((key, row, pos)) = hovered else {
            self.stash_hover_key = None;
            return;
        };

        if self.stash_hover_key.as_deref() != Some(key.as_str()) {
            self.stash_hover_key = Some(key);
            self.stash_hover_since = Instant::now();
            self.stash_hover_pos = pos;
        }

        let is_div_card = row.effective_item_class() == 6;
        let card_art_url = divination_card_art_url(row);

        let held = self.stash_hover_since.elapsed();
        if held < HOLD_DELAY {
            // Warm Divination Card frame, separator, and artwork during the 3s hold for zero pop-in!
            if is_div_card {
                let _ = self.icons.get_or_request(POE_DIV_CARD_FRAME_URL);
                let _ = self.icons.get_or_request(POE_DIV_CARD_SEP_URL);
                if let Some(ref art_url) = card_art_url {
                    let _ = self.icons.get_or_request(art_url);
                }
            }
            // Passive single timer wakeup — 0% CPU while waiting for the 3-second hold!
            self.stash_hover_pos = pos;
            ctx.request_repaint_after(HOLD_DELAY.saturating_sub(held));
            return;
        }

        let fade_t = ((held - HOLD_DELAY).as_secs_f32() / FADE_IN_SECS).clamp(0.0, 1.0);
        if fade_t < 1.0 {
            ctx.request_repaint();
        }
        let alpha = 1.0 - (1.0 - fade_t).powi(3);

        // Position beside the hovered item icon/name without ever clipping off screen
        let screen = ctx.screen_rect();
        let (card_w, card_h, total_w) = if is_div_card {
            let h = (screen.height() - 90.0).clamp(320.0, 442.0);
            let w = (h * (440.0 / 668.0))
                .round()
                .min((screen.width() - 24.0).max(210.0));
            (w, (w * (668.0 / 440.0)).round(), w)
        } else {
            let w = 340.0_f32.min((screen.width() - 24.0).max(220.0));
            (w, 0.0, w)
        };
        let est_h = if is_div_card {
            (card_h + 52.0).min(screen.height() - 20.0)
        } else {
            self.stash_hover_size
                .y
                .clamp(120.0, (screen.height() - 24.0).max(120.0))
        };
        let mut x = self.stash_hover_pos.x + 22.0;
        if x + total_w > screen.right() - 10.0 {
            x = (self.stash_hover_pos.x - total_w - 18.0).max(screen.left() + 10.0);
        }
        let max_y = (screen.bottom() - est_h - 10.0).max(screen.top() + 10.0);
        let y = (self.stash_hover_pos.y - 24.0).clamp(screen.top() + 10.0, max_y);

        let area_resp = egui::Area::new(egui::Id::new("stash_item_hover_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x, y))
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_width(total_w);
                ui.set_max_width(total_w);
                let start_idx = next_shape_idx(ctx, ui.layer_id());
                if is_div_card {
                    let art_url = card_art_url.as_deref().unwrap_or("");
                    self.render_full_divination_card_tooltip(
                        ui, state, row, art_url, div_rate, card_w, card_h,
                    );
                } else {
                    self.render_stash_item_tooltip_plate(ui, state, row, div_rate, total_w, false);
                }
                if alpha < 0.995 {
                    let layer_id = ui.layer_id();
                    ctx.graphics_mut(|g| {
                        if let Some(pl) = g.get_mut(layer_id) {
                            let end_idx = pl.next_idx().0;
                            for idx in start_idx.0..end_idx {
                                pl.mutate_shape(egui::layers::ShapeIdx(idx), |cs| {
                                    multiply_shape_opacity(&mut cs.shape, alpha);
                                });
                            }
                        }
                    });
                }
            });
        let measured = area_resp.response.rect.size();
        if measured.x > 60.0 && measured.y > 40.0 {
            self.stash_hover_size = measured;
        }
    }

    /// Renders a full authentic in-game Path of Exile Divination Card (`440x668` official ornate
    /// frame, card art inside the beveled window, inked title ribbon, stack count crest, colored
    /// reward text, official separator, and italic bronze flavour text) with a compact valuation
    /// footer neatly tucked underneath.
    #[allow(clippy::too_many_arguments)]
    fn render_full_divination_card_tooltip(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        row: &PricedItemRow,
        art_url: &str,
        div_rate: f64,
        card_w: f32,
        card_h: f32,
    ) {
        let goal_fallback = (row.tooltip.explicit_mods.is_empty()
            && row.tooltip.flavour_text.is_empty())
        .then(|| {
            state
                .goals
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(&row.name))
        })
        .flatten();

        let stack_text = row
            .tooltip
            .properties
            .iter()
            .find_map(|p| {
                p.strip_prefix("Stack Size:")
                    .or_else(|| p.strip_prefix("stack size:"))
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}", row.quantity));

        let explicit_mods: Vec<String> = if !row.tooltip.explicit_mods.is_empty() {
            row.tooltip.explicit_mods.clone()
        } else if let Some(g) = goal_fallback {
            g.explicit_mods.clone()
        } else {
            Vec::new()
        };
        let flavour_lines: Vec<String> = if !row.tooltip.flavour_text.is_empty() {
            row.tooltip.flavour_text.clone()
        } else if let Some(g) = goal_fallback.filter(|g| !g.flavour_text.is_empty()) {
            vec![g.flavour_text.clone()]
        } else {
            Vec::new()
        };

        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let s = card_w / 440.0;

        ui.vertical(|ui| {
            ui.set_min_width(card_w);
            ui.set_max_width(card_w);
            ui.spacing_mut().item_spacing.y = 5.0;

            let (card_rect, _) =
                ui.allocate_exact_size(Vec2::new(card_w, card_h), egui::Sense::hover());
            let sub = |x: f32, y: f32, w: f32, h: f32| -> egui::Rect {
                egui::Rect::from_min_size(
                    egui::pos2(card_rect.left() + x * s, card_rect.top() + y * s),
                    Vec2::new(w * s, h * s),
                )
            };

            // Soft ambient drop shadow behind the ornate card
            ui.painter().rect_filled(
                card_rect.translate(Vec2::new(0.0, 5.0)).expand(2.0),
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(0, 0, 0, 130),
            );

            // 1. Card artwork inside GGG's official `26, 56, 390x280` art recess
            let art_rect = sub(26.0, 56.0, 390.0, 280.0);
            ui.painter()
                .rect_filled(art_rect, CornerRadius::ZERO, Color32::from_rgb(22, 22, 24));
            if !art_url.is_empty() {
                if let Some(tex) = self.icons.get_or_request(art_url) {
                    ui.painter_at(art_rect)
                        .image(tex.id(), art_rect, uv, Color32::WHITE);
                }
            }

            // 2. Official in-game Divination Card ornate frame (`440x668` alpha cutout)
            if let Some(frame_tex) = self.icons.get_or_request(POE_DIV_CARD_FRAME_URL) {
                ui.painter()
                    .image(frame_tex.id(), card_rect, uv, Color32::WHITE);
            } else {
                // Clean offline vector fallback preserving exact PoE card structure
                let lower_bg = sub(10.0, 326.0, 420.0, 332.0);
                ui.painter().rect_filled(
                    lower_bg,
                    CornerRadius::same(2),
                    Color32::from_rgb(16, 15, 18),
                );
                let ribbon = sub(16.0, 14.0, 408.0, 42.0);
                ui.painter().rect_filled(
                    ribbon,
                    CornerRadius::same(2),
                    Color32::from_rgb(198, 186, 160),
                );
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(3),
                    Stroke::new(2.0_f32, Color32::from_rgb(122, 108, 86)),
                    egui::StrokeKind::Inside,
                );
                let stack_bg = sub(42.0, 309.0, 70.0, 38.0);
                ui.painter().rect(
                    stack_bg,
                    CornerRadius::same(2),
                    Color32::from_rgb(14, 14, 18),
                    Stroke::new(1.2_f32, Color32::from_rgb(142, 126, 98)),
                    egui::StrokeKind::Inside,
                );
            }

            // 3. Card Title inked on the top parchment ribbon (`top: 14, h: 42`)
            let header_rect = sub(34.0, 14.0, 372.0, 42.0);
            let mut title_job = egui::text::LayoutJob::single_section(
                row.name.clone(),
                egui::TextFormat {
                    font_id: Self::font_poe_smallcaps((19.5 * s).clamp(11.0, 14.5)),
                    color: Color32::from_rgb(12, 10, 8),
                    ..Default::default()
                },
            );
            title_job.halign = egui::Align::Center;
            title_job.wrap.max_width = header_rect.width();
            let title_g = ui.painter().layout_job(title_job);
            ui.painter_at(header_rect).galley(
                egui::pos2(
                    header_rect.center().x,
                    header_rect.center().y - title_g.size().y * 0.5,
                ),
                title_g,
                Color32::from_rgb(12, 10, 8),
            );

            // 4. Stack Size crest badge (`left: 42, top: 309, 70x38`)
            let stack_rect = sub(42.0, 309.0, 70.0, 38.0);
            let mut stack_job = egui::text::LayoutJob::single_section(
                stack_text,
                egui::TextFormat {
                    font_id: Self::font_poe_smallcaps((15.5 * s).clamp(9.5, 12.0)),
                    color: Color32::WHITE,
                    ..Default::default()
                },
            );
            stack_job.halign = egui::Align::Center;
            let stack_g = ui.painter().layout_job(stack_job);
            ui.painter_at(stack_rect).galley(
                egui::pos2(
                    stack_rect.center().x,
                    stack_rect.center().y - stack_g.size().y * 0.5,
                ),
                stack_g,
                Color32::WHITE,
            );

            // 5. Lower Card Face (`left: 36, top: 350, 368x282`): Reward + Separator + Flavour
            let face_rect = sub(36.0, 350.0, 368.0, 282.0);
            let face_max_w = (face_rect.width() - 12.0).max(100.0);
            let flavour_joined = flavour_lines.join("\n");
            let has_reward = !row.tooltip.card_reward_raw.is_empty() || !explicit_mods.is_empty();
            let has_flavour = !flavour_joined.is_empty();
            let sep_h = (3.0 * s).max(2.0);

            let build_face_galleys = |font_scale: f32| {
                let reward_font =
                    Self::font_poe_smallcaps((16.5 * s * font_scale).clamp(9.5, 13.0));
                let flavour_font = Self::font_poe_italic((15.5 * s * font_scale).clamp(9.0, 12.5));

                let reward_g = has_reward.then(|| {
                    let mut job = egui::text::LayoutJob {
                        halign: egui::Align::Center,
                        ..Default::default()
                    };
                    job.wrap.max_width = face_max_w;
                    if !row.tooltip.card_reward_raw.is_empty() {
                        for (idx, raw_line) in row.tooltip.card_reward_raw.iter().enumerate() {
                            if idx > 0 {
                                job.append(
                                    "\n",
                                    0.0,
                                    egui::TextFormat {
                                        font_id: reward_font.clone(),
                                        color: Color32::from_rgb(199, 114, 52),
                                        ..Default::default()
                                    },
                                );
                            }
                            append_poe_markup_line(
                                &mut job,
                                raw_line,
                                &reward_font,
                                Color32::from_rgb(199, 114, 52),
                            );
                        }
                    } else {
                        for (idx, line) in explicit_mods.iter().enumerate() {
                            if idx > 0 {
                                job.append(
                                    "\n",
                                    0.0,
                                    egui::TextFormat {
                                        font_id: reward_font.clone(),
                                        color: Color32::from_rgb(199, 114, 52),
                                        ..Default::default()
                                    },
                                );
                            }
                            let col = infer_div_card_line_color(line);
                            job.append(
                                line,
                                0.0,
                                egui::TextFormat {
                                    font_id: reward_font.clone(),
                                    color: col,
                                    ..Default::default()
                                },
                            );
                        }
                    }
                    ui.painter().layout_job(job)
                });

                let flavour_g = has_flavour.then(|| {
                    let mut job = egui::text::LayoutJob::single_section(
                        flavour_joined.clone(),
                        egui::TextFormat {
                            font_id: flavour_font,
                            color: Color32::from_rgb(175, 96, 37),
                            ..Default::default()
                        },
                    );
                    job.halign = egui::Align::Center;
                    job.wrap.max_width = face_max_w;
                    ui.painter().layout_job(job)
                });
                (reward_g, flavour_g)
            };

            // Auto-fit font scale slightly for rare ultra-verbose cards so nothing ever clips the stone frame
            let mut chosen = build_face_galleys(1.0);
            for scale_try in [0.88_f32, 0.78_f32] {
                let rh = chosen.0.as_ref().map(|g| g.size().y).unwrap_or(0.0);
                let fh = chosen.1.as_ref().map(|g| g.size().y).unwrap_or(0.0);
                let needed = rh
                    + fh
                    + if has_reward && has_flavour {
                        sep_h + 24.0
                    } else {
                        8.0
                    };
                if needed <= face_rect.height() - 10.0 {
                    break;
                }
                chosen = build_face_galleys(scale_try);
            }

            let (reward_g, flavour_g) = chosen;
            let rh = reward_g.as_ref().map(|g| g.size().y).unwrap_or(0.0);
            let fh = flavour_g.as_ref().map(|g| g.size().y).unwrap_or(0.0);
            let show_sep = has_reward && has_flavour;
            let gap = if show_sep {
                ((face_rect.height() - rh - fh - sep_h) / 3.8).clamp(8.0, 24.0)
            } else {
                0.0
            };
            let content_h = rh + fh + if show_sep { sep_h + gap * 2.0 } else { 0.0 };
            let mut cur_y = face_rect.top() + ((face_rect.height() - content_h) * 0.46).max(6.0);
            let fp = ui.painter_at(face_rect);

            if let Some(rg) = reward_g {
                fp.galley(
                    egui::pos2(face_rect.center().x, cur_y),
                    rg,
                    Color32::from_rgb(199, 114, 52),
                );
                cur_y += rh;
            }
            if show_sep {
                cur_y += gap;
                let sep_w = (256.0 * s).min(face_rect.width() - 16.0);
                let sep_r = egui::Rect::from_center_size(
                    egui::pos2(face_rect.center().x, cur_y + sep_h * 0.5),
                    Vec2::new(sep_w, sep_h),
                );
                if let Some(sep_tex) = self.icons.get_or_request(POE_DIV_CARD_SEP_URL) {
                    fp.image(sep_tex.id(), sep_r, uv, Color32::WHITE);
                } else {
                    fp.line_segment(
                        [
                            egui::pos2(sep_r.left(), sep_r.center().y),
                            egui::pos2(sep_r.right(), sep_r.center().y),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(180, 160, 120, 140)),
                    );
                }
                cur_y += sep_h + gap;
            }
            if let Some(fg) = flavour_g {
                fp.galley(
                    egui::pos2(face_rect.center().x, cur_y),
                    fg,
                    Color32::from_rgb(175, 96, 37),
                );
            }

            // 6. Compact obsidian valuation footer tucked directly beneath the card
            let unit_s = format_chaos_or_div(row.unit_chaos, div_rate);
            let total_s = format_chaos_or_div(row.total_chaos, div_rate);
            let trend_s = row
                .change_7d_pct
                .map(|p| {
                    if p >= 0.0 {
                        format!("  |  7d +{p:.0}%")
                    } else {
                        format!("  |  7d {p:.0}%")
                    }
                })
                .unwrap_or_default();

            egui::Frame::new()
                .fill(Color32::from_rgb(8, 10, 14))
                .corner_radius(CornerRadius::same(2))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(120, 112, 92, 165),
                ))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 16,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 175),
                })
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width((card_w - 22.0).max(100.0));
                    ui.set_max_width((card_w - 22.0).max(100.0));
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.5;
                        ui.label(
                            RichText::new(format!(
                                "Unit {unit_s}  |  Total ({}x) {total_s}{trend_s}",
                                row.quantity
                            ))
                            .font(Self::font_mono(10.0))
                            .color(ACCENT_GOLD),
                        );
                        ui.label(
                            RichText::new(format!("Tab: {}  |  {}", row.source_tab, row.category))
                                .font(FontId::proportional(9.5))
                                .color(TEXT_MUTED),
                        );
                    });
                });
        });
    }

    /// Renders an authentic in-game Path of Exile hover tooltip plate for a Stash item:
    /// official 3-piece GGG rarity header artwork, tapered ornate separators, `Fontin-SmallCaps`
    /// typography, live GGG item properties/requirements/mods/flavour (with clean fallbacks),
    /// and a restrained valuation footer.
    fn render_stash_item_tooltip_plate(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        row: &PricedItemRow,
        div_rate: f64,
        plate_w: f32,
        has_side_card_art: bool,
    ) {
        let item_class = row.effective_item_class();
        let (title_col, border_col, header_bg) = poe_rarity_palette(item_class);
        let poe_mod_blue = Color32::from_rgb(136, 136, 255);
        let poe_gem_desc_col = Color32::from_rgb(112, 198, 190);
        let poe_enchant_col = Color32::from_rgb(180, 180, 255);
        let poe_fractured_col = Color32::from_rgb(162, 145, 98);
        let poe_crafted_col = Color32::from_rgb(184, 218, 242);
        let poe_flavour_col = Color32::from_rgb(175, 96, 37);
        let poe_corrupt_col = Color32::from_rgb(210, 48, 48);
        let poe_bg = Color32::from_rgb(6, 7, 10);

        // Borrow rich cached poedb details from Goals when live mods haven't been synced yet
        let goal_fallback = (row.tooltip.explicit_mods.is_empty()
            && row.tooltip.implicit_mods.is_empty())
        .then(|| {
            state
                .goals
                .iter()
                .find(|g| g.name.eq_ignore_ascii_case(&row.name))
        })
        .flatten();

        let mut prop_lines: Vec<crate::poe_api::StyledTooltipLine> =
            if !row.tooltip.styled_properties.is_empty() {
                row.tooltip.styled_properties.clone()
            } else if !row.tooltip.properties.is_empty() {
                row.tooltip
                    .properties
                    .iter()
                    .map(|p| crate::poe_api::style_plain_property_line(p))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else if let Some(g) = goal_fallback {
                g.properties
                    .iter()
                    .map(|p| crate::poe_api::style_plain_property_line(p))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else {
                Vec::new()
            };
        let legacy_ilvl_line = extract_ilvl_from_styled_props(&mut prop_lines);

        if prop_lines.is_empty() {
            if item_class == 15 {
                prop_lines.push(crate::poe_api::style_plain_property_line("Viscera"));
            }
            if matches!(item_class, 5 | 6) || row.quantity > 1 {
                prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                    "Stack Size: {}",
                    row.quantity
                )));
            }
            if let Some(lv) = row.gem_level {
                prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                    "Level: {lv}"
                )));
                let q = row.gem_quality.unwrap_or(0);
                if q > 0 {
                    prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                        "Quality: +{q}%"
                    )));
                } else {
                    prop_lines.push(crate::poe_api::style_plain_property_line("Quality: 0%"));
                }
            }
            if let Some(tier) = row.map_tier {
                prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                    "Map Tier: {tier}"
                )));
            }
            if let Some(ref hint) = row.map_hint {
                prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                    "Influence / Type: {hint}"
                )));
            }
            if row.links >= 4 {
                prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                    "Sockets: {}-Link",
                    row.links
                )));
            }
        } else if item_class == 4 {
            if let Some(q) = row.gem_quality.filter(|&q| q > 0) {
                if !prop_lines.iter().any(|p| {
                    crate::poe_api::styled_line_to_plain(p)
                        .to_ascii_lowercase()
                        .starts_with("quality")
                }) {
                    prop_lines.push(crate::poe_api::style_plain_property_line(&format!(
                        "Quality: +{q}%"
                    )));
                }
            }
        }

        let ilvl_line: Option<crate::poe_api::StyledTooltipLine> =
            if row.ilvl > 0 && !matches!(item_class, 4..=6) {
                Some(crate::poe_api::style_plain_property_line(&format!(
                    "Item Level: {}",
                    row.ilvl
                )))
            } else {
                legacy_ilvl_line
            };

        let req_lines: Vec<crate::poe_api::StyledTooltipLine> =
            if !row.tooltip.styled_requirements.is_empty() {
                row.tooltip.styled_requirements.clone()
            } else if !row.tooltip.requirements.is_empty() {
                row.tooltip
                    .requirements
                    .iter()
                    .map(|r| crate::poe_api::style_plain_requirement_line(r))
                    .filter(|l| !l.is_empty())
                    .collect()
            } else if let Some(lv) = goal_fallback.and_then(|g| g.level_required) {
                vec![crate::poe_api::style_plain_requirement_line(&format!(
                    "Requires Level {lv}"
                ))]
            } else {
                Vec::new()
            };
        let enchant_mods = &row.tooltip.enchant_mods;
        let implicit_mods: Vec<String> = if !row.tooltip.implicit_mods.is_empty() {
            row.tooltip.implicit_mods.clone()
        } else if item_class == 15 && !row.variant_label.is_empty() {
            row.variant_label
                .split(" / ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        } else if let Some(g) = goal_fallback {
            g.implicit_mods.clone()
        } else {
            Vec::new()
        };
        let fractured_mods = &row.tooltip.fractured_mods;
        let explicit_mods: &[String] = if !row.tooltip.explicit_mods.is_empty() {
            &row.tooltip.explicit_mods
        } else if let Some(g) = goal_fallback {
            &g.explicit_mods
        } else {
            &[]
        };
        let crafted_mods = &row.tooltip.crafted_mods;
        let flavour_lines: Vec<String> = if !row.tooltip.flavour_text.is_empty() {
            row.tooltip.flavour_text.clone()
        } else if let Some(g) = goal_fallback.filter(|g| !g.flavour_text.is_empty()) {
            vec![g.flavour_text.clone()]
        } else {
            Vec::new()
        };
        let descr_text: String = if !row.tooltip.descr_text.is_empty() {
            row.tooltip.descr_text.clone()
        } else if item_class == 15 && row.tooltip.implicit_mods.is_empty() {
            if !row.variant_label.is_empty() {
                "Mod template from poe.ninja. Sync Stash to inspect exact rolled values."
                    .to_string()
            } else {
                "Multiple possible implicit mods. Sync Stash to inspect this item's rolled mod."
                    .to_string()
            }
        } else if let Some(g) = goal_fallback.filter(|g| !g.description.is_empty()) {
            g.description.clone()
        } else {
            String::new()
        };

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
                Color32::from_rgba_unmultiplied(
                    border_col.r(),
                    border_col.g(),
                    border_col.b(),
                    210,
                ),
            ))
            .shadow(egui::Shadow {
                offset: [0, 8],
                blur: 22,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 190),
            })
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);

                let header_title = if !row.tooltip.display_title_override.is_empty() {
                    row.tooltip.display_title_override.as_str()
                } else {
                    row.name.as_str()
                };
                let sub_base = if !row.tooltip.display_title_override.is_empty() {
                    ""
                } else if !row.base_type.is_empty()
                    && !row.base_type.eq_ignore_ascii_case(header_title)
                {
                    row.base_type.as_str()
                } else {
                    ""
                };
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

                let name_g =
                    layout_centered(ui, header_title, Self::font_poe_smallcaps(15.5), title_col);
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

                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 24.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.5;

                            if !row.icon.is_empty() && !has_side_card_art {
                                let (art_r, _) = ui.allocate_exact_size(
                                    Vec2::new(50.0, 34.0),
                                    egui::Sense::hover(),
                                );
                                self.icons
                                    .paint_icon_in_rect(ui.painter(), art_r, &row.icon);
                                ui.add_space(3.0);
                            }

                            let mut has_section = false;
                            if !prop_lines.is_empty() {
                                for prop in &prop_lines {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            prop,
                                            Self::font_poe_smallcaps(12.0),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if ilvl_line.is_some() || !req_lines.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if let Some(ref ilvl) = ilvl_line {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            ilvl,
                                            Self::font_poe_smallcaps(12.0),
                                        ))
                                        .wrap(),
                                    );
                                }
                                for req in &req_lines {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            req,
                                            Self::font_poe_smallcaps(12.0),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !row.tooltip.sec_descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(crate::poe_api::strip_poe_markup(
                                            &row.tooltip.sec_descr_text,
                                        ))
                                        .font(Self::font_poe_smallcaps(12.0))
                                        .color(poe_gem_desc_col),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            if !enchant_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in enchant_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_enchant_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !implicit_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &implicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !row.tooltip.utility_mods.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &row.tooltip.utility_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            let veiled_mods = &row.tooltip.veiled_mods;
                            let crucible_mods = &row.tooltip.crucible_mods;
                            if !fractured_mods.is_empty()
                                || !explicit_mods.is_empty()
                                || !crafted_mods.is_empty()
                                || !veiled_mods.is_empty()
                                || !crucible_mods.is_empty()
                            {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in fractured_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_fractured_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in explicit_mods {
                                    let clean_m = crate::poe_api::strip_poe_markup(m);
                                    let line_col = if item_class == 6 {
                                        if clean_m.eq_ignore_ascii_case("Corrupted") {
                                            poe_corrupt_col
                                        } else {
                                            Color32::from_rgb(199, 114, 52)
                                        }
                                    } else {
                                        poe_mod_blue
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(clean_m)
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(line_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in crafted_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(poe_crafted_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in veiled_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(Color32::from_rgb(129, 199, 132)),
                                        )
                                        .wrap(),
                                    );
                                }
                                for m in crucible_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(12.5))
                                                .color(Color32::from_rgb(255, 130, 62)),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_section = true;
                            }

                            if !row.tooltip.hybrid_title.is_empty()
                                && (!row.tooltip.styled_hybrid_properties.is_empty()
                                    || !row.tooltip.hybrid_properties.is_empty()
                                    || !row.tooltip.hybrid_sec_descr.is_empty()
                                    || !row.tooltip.hybrid_explicit_mods.is_empty())
                            {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(crate::poe_api::strip_poe_markup(
                                        &row.tooltip.hybrid_title,
                                    ))
                                    .font(Self::font_poe_smallcaps(13.5))
                                    .color(title_col),
                                );
                                let h_props: Vec<crate::poe_api::StyledTooltipLine> =
                                    if !row.tooltip.styled_hybrid_properties.is_empty() {
                                        row.tooltip.styled_hybrid_properties.clone()
                                    } else {
                                        row.tooltip
                                            .hybrid_properties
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
                                                Self::font_poe_smallcaps(11.5),
                                            ))
                                            .wrap(),
                                        );
                                    }
                                }
                                if !row.tooltip.hybrid_sec_descr.is_empty() {
                                    paint_sep(ui, &mut self.icons);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(
                                                &row.tooltip.hybrid_sec_descr,
                                            ))
                                            .font(Self::font_poe_smallcaps(11.5))
                                            .color(poe_gem_desc_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                if !row.tooltip.hybrid_explicit_mods.is_empty() {
                                    paint_sep(ui, &mut self.icons);
                                    for hm in &row.tooltip.hybrid_explicit_mods {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(crate::poe_api::strip_poe_markup(hm))
                                                    .font(Self::font_poe_smallcaps(12.5))
                                                    .color(poe_mod_blue),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }
                                has_section = true;
                            }

                            if !row.identified || row.corrupted {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if !row.identified {
                                    ui.label(
                                        RichText::new("Unidentified")
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(poe_corrupt_col),
                                    );
                                }
                                if row.tooltip.twice_corrupted {
                                    ui.label(
                                        RichText::new("Twice Corrupted")
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(poe_corrupt_col),
                                    );
                                } else if row.corrupted {
                                    ui.label(
                                        RichText::new("Corrupted")
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(poe_corrupt_col),
                                    );
                                }
                                has_section = true;
                            }

                            if !flavour_lines.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for fl in &flavour_lines {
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

                            if !descr_text.is_empty() {
                                if has_section {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&descr_text)
                                            .font(Self::font_poe_italic(11.5))
                                            .color(Color32::from_rgb(154, 154, 162)),
                                    )
                                    .wrap(),
                                );
                                has_section = true;
                            }

                            // Restrained market valuation footer
                            if has_section {
                                paint_sep(ui, &mut self.icons);
                            }
                            let unit_s = format_chaos_or_div(row.unit_chaos, div_rate);
                            let total_s = format_chaos_or_div(row.total_chaos, div_rate);
                            let trend_s = row
                                .change_7d_pct
                                .map(|p| {
                                    if p >= 0.0 {
                                        format!("  |  7d +{p:.0}%")
                                    } else {
                                        format!("  |  7d {p:.0}%")
                                    }
                                })
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!(
                                    "Unit {unit_s}  |  Total ({}x) {total_s}{trend_s}",
                                    row.quantity
                                ))
                                .font(Self::font_mono(10.5))
                                .color(ACCENT_GOLD),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Tab: {}  |  {}",
                                    row.source_tab, row.category
                                ))
                                .font(FontId::proportional(10.0))
                                .color(TEXT_MUTED),
                            );
                        });
                    });
            });
    }

    fn render_goals(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let div_rate = state.divine_chaos();
        let avail_w = (ui.available_width() - 2.0).max(320.0);
        let avail_h = ui.available_height().max(320.0);

        // Auto-focus a newly added item as soon as SQLite persists it
        if let Some((ref pname, ref pvar)) = self.pending_select_goal {
            if let Some(found) = state.goals.iter().find(|g| {
                g.name.eq_ignore_ascii_case(pname) && g.variant.eq_ignore_ascii_case(pvar)
            }) {
                self.selected_goal_id = Some(found.id);
                self.goal_dissolve.sync_key(found.id);
                self.pending_select_goal = None;
            }
        }

        let gap = 14.0;
        let split_gap = 12.0;
        let left_w = 296.0_f32.min((avail_w * 0.34).floor()).max(236.0);
        let right_w = (avail_w - left_w - gap).floor().max(320.0);
        let top_left_w = ((right_w - split_gap) * 0.5).floor().max(200.0);
        let top_right_w = (right_w - split_gap - top_left_w).floor().max(200.0);
        let tooltip_w_bucket = ((top_right_w - 30.0).max(120.0) / 16.0).round() as u32;

        let selected_goal_preview: Option<&TrackedGoal> = self
            .selected_goal_id
            .and_then(|id| state.goals.iter().find(|g| g.id == id))
            .or_else(|| state.goals.iter().find(|g| g.is_active_goal))
            .or_else(|| state.goals.first());

        // Dynamic vertical split filling 100% of avail_h (zero bottom dead space):
        // - Top cards (`Goal Tracking` + `Item Tooltip`) automatically grow to fit tall items like Gems
        //   up to `avail_h - split_gap - min_chart_card_h`, while staying compact for short currencies.
        // - `Historic Price` smoothly fills whatever vertical space remains underneath.
        let min_chart_card_h = 196.0_f32.min((avail_h - split_gap) * 0.36).max(168.0);
        let max_top_h = (avail_h - split_gap - min_chart_card_h).max(220.0);
        let min_top_h = ((avail_h - split_gap) * 0.44)
            .clamp(220.0, 388.0)
            .min(max_top_h);
        let est_tooltip_h = selected_goal_preview
            .map(|g| {
                self.goal_tooltip_heights
                    .get(&(g.id, tooltip_w_bucket))
                    .copied()
                    .unwrap_or_else(|| estimate_tooltip_natural_height(g))
            })
            .unwrap_or(280.0);
        let desired_top_h = (est_tooltip_h + 64.0).ceil();
        let target_top_card_h = desired_top_h.clamp(min_top_h, max_top_h).floor();
        // Smoothly glide the horizontal divider between short currencies and tall gems while
        // snapping instantaneously on window resize / maximize so layout stays crisp.
        if (avail_h - self.goal_last_avail_h).abs() > 2.0 || self.goal_top_h_smooth.is_none() {
            self.goal_top_h_smooth = Some(target_top_card_h);
            self.goal_last_avail_h = avail_h;
        } else if let Some(cur_h) = self.goal_top_h_smooth {
            let diff = target_top_card_h - cur_h;
            if diff.abs() <= 0.75 {
                self.goal_top_h_smooth = Some(target_top_card_h);
            } else {
                let dt = ui.ctx().input(|i| i.stable_dt.clamp(0.001, 0.033));
                let alpha = 1.0 - (-dt / 0.058).exp();
                let next_h = (cur_h + diff * alpha).clamp(min_top_h, max_top_h);
                self.goal_top_h_smooth = Some(next_h);
                ui.ctx().request_repaint();
            }
        }
        let top_card_h = self
            .goal_top_h_smooth
            .unwrap_or(target_top_card_h)
            .clamp(min_top_h, max_top_h)
            .floor();
        let bottom_h = (avail_h - split_gap - top_card_h).max(168.0).floor();
        let col_h = avail_h.floor();

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left column: Economy Search + Persistent Tracked Items List (full height, zero bottom gap)
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // 1. Search & Track Card (pre-indexed instant per-keystroke local search + animated borderless dropdown)
                    self.ensure_goal_search_index(&state.prices);
                    column_card(ui, left_w, 0.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("TRACK AN ITEM")
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{} priced", state.prices.total_entries))
                                            .font(Self::font_mono(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });
                        ui.add_space(6.0);

                        let search_w = ui.available_width();
                        let search_out = render_search_input_with_actions(
                            ui,
                            "goal_search_input",
                            &mut self.goal_search_query,
                            "Search item (e.g. Mageblood)...",
                            search_w,
                            28.0,
                        );

                        self.goal_search_input_rect = search_out.outer_rect;
                        self.goal_search_anchor = egui::pos2(
                            search_out.outer_rect.left(),
                            search_out.outer_rect.bottom() + 4.0,
                        );
                        self.goal_search_width = search_out.outer_rect.width().max(264.0);

                        if search_out.changed {
                            self.update_goal_search_matches();
                            self.goal_search_open = !self.goal_search_query.trim().is_empty();
                            if !self.goal_search_open {
                                self.goal_search_anim_h = 0.0;
                            } else {
                                ui.ctx().request_repaint();
                            }
                        } else if search_out.has_focus && !self.goal_search_query.trim().is_empty()
                        {
                            self.update_goal_search_matches();
                            self.goal_search_open = true;
                        } else if self.goal_search_query.trim().is_empty() {
                            self.goal_search_open = false;
                            self.goal_search_anim_h = 0.0;
                        }
                    });

                    ui.add_space(12.0);

                    // 2. Persistent Tracked Items List Card
                    let list_card_h = ui.available_height().max(180.0);
                    column_card(ui, left_w, list_card_h, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("TRACKED LIST ({})", state.goals.len()))
                                    .font(Self::font_semibold(10.0))
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(8.0);

                        if state.goals.is_empty() {
                            ui.add_space(28.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "No items tracked yet. Search any item above to add it and track price history, PoE stats, and farming ETA.",
                                    )
                                    .font(FontId::proportional(11.5))
                                    .color(TEXT_MUTED),
                                )
                                .wrap(),
                            );
                        } else {
                            let goals_offset = self
                                .scroll_feels
                                .entry("goals_list")
                                .or_default()
                                .begin(ui.ctx(), ui.layer_id());
                            let inner_h = (list_card_h - 62.0).max(100.0);
                            let mut sa = egui::ScrollArea::vertical()
                                .id_salt("goals_list_scroll")
                                .auto_shrink([false, false])
                                .max_height(inner_h);
                            if let Some(off) = goals_offset {
                                sa = sa.vertical_scroll_offset(off);
                            }
                            let selected_effective = self
                                .selected_goal_id
                                .filter(|id| state.goals.iter().any(|g| g.id == *id))
                                .or_else(|| {
                                    state
                                        .goals
                                        .iter()
                                        .find(|g| g.is_active_goal)
                                        .or_else(|| state.goals.first())
                                        .map(|g| g.id)
                                });
                            if let Some(eff_id) = selected_effective {
                                self.goal_dissolve.sync_key(eff_id);
                            }

                            let mut delete_goal_id: Option<i64> = None;
                            let out = sa.show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                let sel_blend = self.goal_dissolve.selection_blend(ui.ctx());
                                for goal in state.goals.iter() {
                                    let is_sel = selected_effective == Some(goal.id);
                                    let live_unit = state
                                        .lookup_goal_price(goal)
                                        .map(|e| e.chaos)
                                        .filter(|&v| v > 0.0)
                                        .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
                                        .or_else(|| goal.history.last().map(|p| p.chaos_value))
                                        .unwrap_or(0.0);
                                    let live_total = live_unit * goal.target_qty.max(1) as f64;
                                    let (rarity_col, _, _) =
                                        poe_rarity_palette(goal.effective_item_class());

                                    let bg_idx = ui.painter().add(egui::Shape::Noop);
                                    let frame_resp = egui::Frame::new()
                                        .fill(Color32::TRANSPARENT)
                                        .corner_radius(CornerRadius::same(3))
                                        .stroke(Stroke::NONE)
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            let inner_row_w = ui.available_width();
                                            let del_w = 20.0_f32;
                                            let click_w = (inner_row_w - del_w - 4.0).max(80.0);
                                            let row_h = 34.0_f32;
                                            let mut row_hovered = false;
                                            let mut row_clicked = false;

                                            // Non-overlapping sibling rects: left rect selects goal, right rect deletes it!
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(inner_row_w, row_h),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    let (main_r, main_resp) =
                                                        ui.allocate_exact_size(
                                                            Vec2::new(click_w, row_h),
                                                            egui::Sense::click(),
                                                        );
                                                    if main_resp.hovered() {
                                                        row_hovered = true;
                                                    }

                                                    // Left icon centered vertically
                                                    let icon_r = egui::Rect::from_center_size(
                                                        egui::pos2(
                                                            main_r.left() + 13.0,
                                                            main_r.center().y,
                                                        ),
                                                        Vec2::splat(26.0),
                                                    );
                                                    self.icons.paint_icon_in_rect(
                                                        ui.painter(),
                                                        icon_r,
                                                        &goal.icon,
                                                    );

                                                    let text_left = main_r.left() + 32.0;
                                                    let top_cy = main_r.top() + 9.5;
                                                    let bot_cy = main_r.bottom() - 8.5;
                                                    let p = ui.painter_at(main_r);

                                                    // Top line: right-aligned gold total price + left-aligned rarity-colored name
                                                    let price_g = p.layout_no_wrap(
                                                        format_chaos_or_div(live_total, div_rate),
                                                        Self::font_mono_bold(11.0),
                                                        ACCENT_GOLD,
                                                    );
                                                    let price_x =
                                                        main_r.right() - price_g.size().x - 2.0;
                                                    let name_max_w =
                                                        (price_x - text_left - 6.0).max(40.0);

                                                    let mut name_job =
                                                        egui::text::LayoutJob::single_section(
                                                            goal.name.clone(),
                                                            egui::TextFormat {
                                                                font_id: if is_sel {
                                                                    Self::font_semibold(12.0)
                                                                } else {
                                                                    FontId::proportional(12.0)
                                                                },
                                                                color: rarity_col,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    name_job.wrap = egui::text::TextWrapping {
                                                        max_width: name_max_w,
                                                        max_rows: 1,
                                                        break_anywhere: true,
                                                        overflow_character: Some('.'),
                                                    };
                                                    let name_g = p.layout_job(name_job);
                                                    p.galley(
                                                        egui::pos2(
                                                            text_left,
                                                            top_cy - name_g.size().y * 0.5,
                                                        ),
                                                        name_g,
                                                        rarity_col,
                                                    );
                                                    p.galley(
                                                        egui::pos2(
                                                            price_x,
                                                            top_cy - price_g.size().y * 0.5,
                                                        ),
                                                        price_g,
                                                        ACCENT_GOLD,
                                                    );

                                                    // Bottom line: single shared-baseline LayoutJob combining GOAL / ALERT / subtitle
                                                    // so monospace badges and proportional category text sit on the exact same baseline!
                                                    let mut sub_parts: Vec<String> = Vec::new();
                                                    if goal.target_qty > 1 {
                                                        sub_parts
                                                            .push(format!("{}x", goal.target_qty));
                                                    }
                                                    if !goal.variant.is_empty() {
                                                        sub_parts.push(goal.variant.clone());
                                                    } else if !goal.base_type.is_empty()
                                                        && !goal
                                                            .base_type
                                                            .eq_ignore_ascii_case(&goal.name)
                                                    {
                                                        sub_parts.push(goal.base_type.clone());
                                                    }

                                                    let mut bot_job = egui::text::LayoutJob::default();
                                                    let mut has_prefix = false;
                                                    if goal.is_active_goal {
                                                        bot_job.append(
                                                            "GOAL",
                                                            0.0,
                                                            egui::TextFormat {
                                                                font_id: Self::font_mono_bold(9.5),
                                                                color: ACCENT_GOLD,
                                                                ..Default::default()
                                                            },
                                                        );
                                                        has_prefix = true;
                                                    }
                                                    if goal.notify_on_reach {
                                                        bot_job.append(
                                                            "ALERT",
                                                            if has_prefix { 8.0 } else { 0.0 },
                                                            egui::TextFormat {
                                                                font_id: Self::font_mono_bold(9.5),
                                                                color: ACCENT_GREEN,
                                                                ..Default::default()
                                                            },
                                                        );
                                                        has_prefix = true;
                                                    }
                                                    if !sub_parts.is_empty() {
                                                        bot_job.append(
                                                            &sub_parts.join("  |  "),
                                                            if has_prefix { 8.0 } else { 0.0 },
                                                            egui::TextFormat {
                                                                font_id: FontId::proportional(10.0),
                                                                color: TEXT_MUTED,
                                                                ..Default::default()
                                                            },
                                                        );
                                                    }
                                                    if !bot_job.sections.is_empty() {
                                                        let bot_max_w =
                                                            (main_r.right() - text_left - 2.0)
                                                                .max(24.0);
                                                        bot_job.wrap = egui::text::TextWrapping {
                                                            max_width: bot_max_w,
                                                            max_rows: 1,
                                                            break_anywhere: true,
                                                            overflow_character: Some('.'),
                                                        };
                                                        let bot_g = p.layout_job(bot_job);
                                                        p.galley(
                                                            egui::pos2(
                                                                text_left,
                                                                bot_cy - bot_g.size().y * 0.5,
                                                            ),
                                                            bot_g,
                                                            TEXT_MUTED,
                                                        );
                                                    }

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
                                                            del_r.shrink2(Vec2::new(1.0, 7.0)),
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
                                                        Self::font_mono_bold(11.0),
                                                        if del_resp.hovered() {
                                                            ACCENT_RED
                                                        } else {
                                                            TEXT_MUTED
                                                        },
                                                    );
                                                    if del_resp.clicked() {
                                                        delete_goal_id = Some(goal.id);
                                                    }
                                                    del_resp
                                                        .on_hover_text("Remove from tracked list");
                                                },
                                            );
                                            (row_hovered, row_clicked)
                                        });

                                    let card_rect = frame_resp.response.rect;
                                    let (row_hovered, row_clicked) = frame_resp.inner;
                                    if row_clicked {
                                        self.selected_goal_id = Some(goal.id);
                                        self.goal_dissolve.sync_key(goal.id);
                                    }
                                    let is_visual_sel = is_sel || row_clicked;
                                    let row_blend = if row_clicked { 0.0 } else { sel_blend };
                                    let frame_shape = if goal.is_active_goal {
                                        build_poe_goal_frame_shapes(
                                            card_rect,
                                            is_visual_sel,
                                            row_hovered,
                                            row_blend,
                                        )
                                    } else {
                                        build_list_card_frame_shapes(
                                            card_rect,
                                            is_visual_sel,
                                            row_hovered,
                                            row_blend,
                                        )
                                    };
                                    ui.painter().set(bg_idx, frame_shape);
                                }
                            });
                            if let Some(gid) = delete_goal_id {
                                if self.selected_goal_id == Some(gid) {
                                    self.selected_goal_id = None;
                                }
                                self.handle.send(TrackerCommand::RemoveTrackedGoal(gid));
                            }
                            self.scroll_feels
                                .entry("goals_list")
                                .or_default()
                                .end(ui.ctx(), &out, ui.painter());
                        }
                    });
                },
            );

            // Right column: 3-card layout — [Goal Tracking | Item Tooltip] equal-size on top,
            // compact Historic Price card stretching underneath both (stationary cards, 165ms cross-dissolve).
            let mut goal_slots: Vec<(egui::layers::ShapeIdx, egui::layers::ShapeIdx, egui::Rect)> =
                Vec::with_capacity(3);
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    let selected_goal: Option<&TrackedGoal> = self
                        .selected_goal_id
                        .and_then(|id| state.goals.iter().find(|g| g.id == id))
                        .or_else(|| state.goals.iter().find(|g| g.is_active_goal))
                        .or_else(|| state.goals.first());

                    let Some(goal) = selected_goal else {
                        column_card(ui, right_w, col_h, |ui| {
                            ui.add_space((col_h * 0.30).max(40.0));
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Goal Tracking & Economy Inspector")
                                        .font(Self::font_poe_smallcaps(18.0))
                                        .color(ACCENT_GOLD),
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            "Search for any Path of Exile item on the left to inspect its live price, historic price curve, and authentic PoE stats, then set it as your active goal to estimate remaining farming time from your SQLite snapshots.",
                                        )
                                        .font(FontId::proportional(12.0))
                                        .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                        return;
                    };

                    let price_entry = state.lookup_goal_price(goal);
                    let unit_chaos = price_entry
                        .map(|e| e.chaos)
                        .filter(|&v| v > 0.0)
                        .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
                        .or_else(|| goal.history.last().map(|p| p.chaos_value))
                        .unwrap_or(0.0);
                    let target_chaos = unit_chaos * goal.target_qty.max(1) as f64;
                    let change_7d = price_entry.and_then(|e| e.change_7d_pct);
                    let eta = estimate_goal_eta(
                        target_chaos,
                        state.total_chaos,
                        &state.net_worth_history,
                        state.session_chaos_per_hour(),
                    );
                    let (rarity_col, _, _) = poe_rarity_palette(goal.effective_item_class());

                    // TOP ROW: Goal Tracking Card (left) + Authentic Item Tooltip Card (right), exact same dynamic height!
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = split_gap;

                        // Top-Left Card: Vertically stacked Goal Tracking (header strip stays rock-solid; content dissolves)
                        column_card(ui, top_left_w, top_card_h, |ui| {
                            let c0 = ui.clip_rect();
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let inner_w = ui.available_width();
                            let inner_h = (top_card_h - 30.0).max(180.0);

                            // Control Strip: Eyebrow + uniform 24px controls (`-`, `1x`, `+`, `Set Goal`/`ACTIVE`, `Sync`, `Bell`)
                            const CTRL_H: f32 = 24.0;
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, CTRL_H),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().interact_size.y = CTRL_H;
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.spacing_mut().button_padding = Vec2::new(7.0, 0.0);

                                    // Bell Notification Toggle (exact 24x24, left-click toggle, right-click test)
                                    let (bell_rect, bell_resp) = ui.allocate_exact_size(
                                        Vec2::new(CTRL_H, CTRL_H),
                                        egui::Sense::click(),
                                    );
                                    paint_bell_button(
                                        ui.painter(),
                                        bell_rect,
                                        goal.notify_on_reach,
                                        bell_resp.hovered(),
                                    );
                                    if bell_resp.clicked() {
                                        self.handle
                                            .send(TrackerCommand::ToggleGoalNotify(goal.id));
                                    } else if bell_resp.secondary_clicked() {
                                        self.handle
                                            .send(TrackerCommand::TestGoalNotification(goal.id));
                                    }
                                    bell_resp.on_hover_text(if goal.notify_on_reach {
                                        "Goal alert ARMED (GNOME urgent notification + chime).\nClick to mute  |  Right-click to send test alert."
                                    } else {
                                        "Goal alert OFF (click to notify when budget covers target).\nRight-click to send test alert."
                                    });

                                    // Refresh details button (exact 24px tall)
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Sync")
                                                    .font(FontId::proportional(10.5))
                                                    .color(TEXT_SECONDARY),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(42.0, CTRL_H)),
                                        )
                                        .on_hover_text("Refresh price history and item stats")
                                        .clicked()
                                    {
                                        self.handle
                                            .send(TrackerCommand::RefreshGoalDetails(goal.id));
                                    }

                                    // Active Goal badge / button (exact 24px tall)
                                    if goal.is_active_goal {
                                        let (badge_r, _) = ui.allocate_exact_size(
                                            Vec2::new(54.0, CTRL_H),
                                            egui::Sense::hover(),
                                        );
                                        let p = ui.painter();
                                        p.rect_filled(
                                            badge_r,
                                            CornerRadius::same(4),
                                            Color32::from_rgba_unmultiplied(212, 169, 91, 24),
                                        );
                                        p.rect_stroke(
                                            badge_r,
                                            CornerRadius::same(4),
                                            Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
                                            egui::StrokeKind::Inside,
                                        );
                                        p.text(
                                            badge_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "ACTIVE",
                                            Self::font_mono_bold(9.5),
                                            ACCENT_GOLD,
                                        );
                                    } else if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Set Goal")
                                                    .font(Self::font_semibold(10.5))
                                                    .color(ACCENT_GOLD),
                                            )
                                            .fill(BG_CARD_ALT)
                                            .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(62.0, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        self.handle
                                            .send(TrackerCommand::SetActiveGoal(goal.id));
                                    }

                                    // Uniform square 24x24 Qty stepper (`- 1x +`)
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("+").font(Self::font_mono_bold(11.0)),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(CTRL_H, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        self.handle.send(TrackerCommand::SetGoalQuantity {
                                            id: goal.id,
                                            qty: goal.target_qty.saturating_add(1),
                                        });
                                    }
                                    ui.label(
                                        RichText::new(format!("{}x", goal.target_qty))
                                            .font(Self::font_mono_bold(10.5))
                                            .color(TEXT_PRIMARY),
                                    );
                                    if ui
                                        .add_enabled(
                                            goal.target_qty > 1,
                                            egui::Button::new(
                                                RichText::new("-").font(Self::font_mono_bold(11.0)),
                                            )
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(CTRL_H, CTRL_H)),
                                        )
                                        .clicked()
                                    {
                                        self.handle.send(TrackerCommand::SetGoalQuantity {
                                            id: goal.id,
                                            qty: goal.target_qty.saturating_sub(1).max(1),
                                        });
                                    }

                                    ui.add_space(4.0);
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            let hdr_lbl = if inner_w < 300.0 {
                                                "GOAL"
                                            } else {
                                                "GOAL TRACKING"
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(hdr_lbl)
                                                        .font(Self::font_semibold(10.0))
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );

                            ui.add_space(10.0);
                            let s0 = next_shape_idx(ui.ctx(), ui.layer_id());

                            // Stack 1: Icon + Name + Properties (left) <-> "Can buy now" / Estimated Farming Time (right)
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, 48.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    self.icons.paint_icon(ui, &goal.icon, 36.0);
                                    ui.add_space(8.0);

                                    let eta_col_w = (inner_w * 0.36).clamp(100.0, 160.0);
                                    let name_col_w = (inner_w - 44.0 - eta_col_w - 8.0).max(70.0);

                                    // Item Name (Fontin SmallCaps) & concise properties
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(name_col_w, 48.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_min_width(name_col_w);
                                            ui.set_max_width(name_col_w);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.add_space(2.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&goal.name)
                                                        .font(Self::font_poe_smallcaps(16.0))
                                                        .color(rarity_col),
                                                )
                                                .truncate(),
                                            );
                                            let mut props: Vec<String> = Vec::new();
                                            if !goal.variant.is_empty() {
                                                props.push(goal.variant.clone());
                                            } else if !goal.base_type.is_empty()
                                                && !goal.base_type.eq_ignore_ascii_case(&goal.name)
                                            {
                                                props.push(goal.base_type.clone());
                                            } else if let Some(p0) = goal.properties.first() {
                                                props.push(p0.clone());
                                            }
                                            if let Some(pct) = change_7d {
                                                if pct.abs() >= 0.5 {
                                                    let s = if pct > 0.0 { "+" } else { "" };
                                                    props.push(format!("7d {s}{pct:.0}%"));
                                                }
                                            }
                                            let prop_str = if props.is_empty() {
                                                goal.raw_category.clone()
                                            } else {
                                                props.join("  |  ")
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(prop_str)
                                                        .font(FontId::proportional(11.0))
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // Right side: "Can buy now" OR Estimated Farming Time + rate basis
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(eta_col_w, 48.0),
                                        egui::Layout::top_down(egui::Align::RIGHT),
                                        |ui| {
                                            ui.set_min_width(eta_col_w);
                                            ui.set_max_width(eta_col_w);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            ui.add_space(2.0);
                                            let (eta_main, eta_col) = match eta.eta_hours {
                                                Some(h) if h <= 0.01 => {
                                                    ("Can buy now".to_string(), ACCENT_GREEN)
                                                }
                                                Some(h) => {
                                                    (format!("Est. {}", format_eta_hours(h)), ACCENT_GOLD)
                                                }
                                                None => ("ETA pending".to_string(), TEXT_MUTED),
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(eta_main)
                                                        .font(Self::font_mono_bold(13.0))
                                                        .color(eta_col),
                                                )
                                                .truncate(),
                                            );
                                            let eta_sub = if eta.remaining_chaos <= 0.5 {
                                                "Ready to trade".to_string()
                                            } else if let Some(c_hr) = eta.chaos_per_hour {
                                                format!("{:.1} div/hr", c_hr / div_rate)
                                            } else {
                                                "Sync 2+ snapshots".to_string()
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(eta_sub)
                                                        .font(FontId::proportional(10.5))
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );

                            ui.add_space(12.0);

                            // Stack 2: Budget / Target Cost <-> Surplus or Remaining
                            egui::Frame::new()
                                .fill(BG_CARD_ALT)
                                .corner_radius(CornerRadius::same(3))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    let box_w = (inner_w - 22.0).max(120.0);
                                    ui.set_min_width(box_w);
                                    ui.set_max_width(box_w);
                                    let left_m_w = (box_w * 0.58).floor().max(80.0);
                                    let right_m_w = (box_w - left_m_w - 8.0).max(60.0);

                                    ui.allocate_ui_with_layout(
                                        Vec2::new(box_w, 40.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(left_m_w, 40.0),
                                                egui::Layout::top_down(egui::Align::LEFT),
                                                |ui| {
                                                    ui.set_min_width(left_m_w);
                                                    ui.set_max_width(left_m_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new("BUDGET / TARGET COST")
                                                                .font(Self::font_semibold(9.5))
                                                                .color(TEXT_MUTED),
                                                        )
                                                        .truncate(),
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "{} / {}",
                                                                format_chaos_or_div(
                                                                    state.total_chaos,
                                                                    div_rate
                                                                ),
                                                                format_chaos_or_div(
                                                                    target_chaos,
                                                                    div_rate
                                                                )
                                                            ))
                                                            .font(Self::font_mono_bold(12.5))
                                                            .color(TEXT_PRIMARY),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );

                                            ui.add_space(8.0);

                                            ui.allocate_ui_with_layout(
                                                Vec2::new(right_m_w, 40.0),
                                                egui::Layout::top_down(egui::Align::RIGHT),
                                                |ui| {
                                                    ui.set_min_width(right_m_w);
                                                    ui.set_max_width(right_m_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let (lbl, val, col) = if eta.remaining_chaos <= 0.5
                                                    {
                                                        let surplus =
                                                            (state.total_chaos - target_chaos)
                                                                .max(0.0);
                                                        (
                                                            "SURPLUS",
                                                            format!(
                                                                "+{}",
                                                                format_chaos_or_div(
                                                                    surplus, div_rate
                                                                )
                                                            ),
                                                            ACCENT_GREEN,
                                                        )
                                                    } else {
                                                        (
                                                            "REMAINING",
                                                            format_chaos_or_div(
                                                                eta.remaining_chaos,
                                                                div_rate,
                                                            ),
                                                            ACCENT_GOLD,
                                                        )
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(lbl)
                                                                .font(Self::font_semibold(9.5))
                                                                .color(TEXT_MUTED),
                                                        )
                                                        .truncate(),
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(val)
                                                                .font(Self::font_mono_bold(12.5))
                                                                .color(col),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });

                            // 7-Day Trend Graph expands smoothly into all remaining middle vertical space
                            let used_before_trend = 24.0 + 10.0 + 48.0 + 12.0 + 58.0;
                            let progress_reserve = 30.0;
                            let avail_mid_h = (inner_h - used_before_trend - progress_reserve).floor();

                            let trend_pts: Vec<f32> = price_entry
                                .filter(|e| e.sparkline.len() >= 2)
                                .map(|e| e.sparkline.clone())
                                .unwrap_or_else(|| {
                                    let tail: Vec<&GoalHistoryPoint> = goal
                                        .history
                                        .iter()
                                        .rev()
                                        .take(7)
                                        .collect::<Vec<_>>()
                                        .into_iter()
                                        .rev()
                                        .collect();
                                    if tail.len() >= 2 {
                                        let base = tail[0].chaos_value.max(0.01);
                                        tail.iter()
                                            .map(|p| (((p.chaos_value - base) / base) * 100.0) as f32)
                                            .collect()
                                    } else {
                                        Vec::new()
                                    }
                                });

                            if avail_mid_h >= 72.0 && trend_pts.len() >= 2 {
                                ui.add_space(10.0);
                                let trend_box_h = (avail_mid_h - 20.0).clamp(64.0, 260.0).floor();
                                render_goal_7d_mini_chart(
                                    ui,
                                    inner_w,
                                    trend_box_h,
                                    &trend_pts,
                                    change_7d,
                                );
                                let leftover = (avail_mid_h - 10.0 - trend_box_h).max(8.0);
                                ui.add_space(leftover);
                            } else {
                                ui.add_space(avail_mid_h.max(8.0));
                            }

                            // Stack 3: Progress Bar with Percentage
                            ui.horizontal(|ui| {
                                ui.set_min_height(15.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&eta.basis_label)
                                            .font(FontId::proportional(10.0))
                                            .color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let pct_text = format!("{:.1}%", eta.progress_frac * 100.0);
                                        ui.label(
                                            RichText::new(pct_text)
                                                .font(Self::font_mono_bold(11.0))
                                                .color(if eta.progress_frac >= 0.999 {
                                                    ACCENT_GREEN
                                                } else {
                                                    ACCENT_GOLD
                                                }),
                                        );
                                    },
                                );
                            });
                            ui.add_space(5.0);
                            let (bar_r, _) = ui.allocate_exact_size(
                                Vec2::new(inner_w, 9.0),
                                egui::Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(bar_r, CornerRadius::same(4), BG_INPUT);
                            p.rect_stroke(
                                bar_r,
                                CornerRadius::same(4),
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                                egui::StrokeKind::Inside,
                            );
                            let fill_w = (bar_r.width() * eta.progress_frac).clamp(
                                if eta.progress_frac > 0.0 { 4.0 } else { 0.0 },
                                bar_r.width(),
                            );
                            if fill_w > 0.0 {
                                let fill_col = if eta.progress_frac >= 0.999 {
                                    ACCENT_GREEN
                                } else {
                                    ACCENT_GOLD
                                };
                                p.rect_filled(
                                    egui::Rect::from_min_size(
                                        bar_r.min,
                                        Vec2::new(fill_w, bar_r.height()),
                                    ),
                                    CornerRadius::same(4),
                                    fill_col,
                                );
                            }
                            let e0 = next_shape_idx(ui.ctx(), ui.layer_id());
                            goal_slots.push((s0, e0, c0));
                        });

                        // Top-Right Card: Authentic Path of Exile Item Tooltip (eyebrow & Copy Name stay solid; tooltip dissolves)
                        column_card(ui, top_right_w, top_card_h, |ui| {
                            let c1 = ui.clip_rect();
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let tip_inner_w = ui.available_width();
                            ui.allocate_ui_with_layout(
                                Vec2::new(tip_inner_w, 24.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().interact_size.y = 24.0;
                                    ui.spacing_mut().button_padding = Vec2::new(8.0, 0.0);
                                    ui.label(
                                        RichText::new("ITEM TOOLTIP")
                                            .font(Self::font_semibold(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let just_copied = self
                                                .copied_goal_toast
                                                .is_some_and(|(cid, t)| {
                                                    cid == goal.id
                                                        && t.elapsed() < Duration::from_millis(1500)
                                                });
                                            if just_copied {
                                                ui.ctx().request_repaint_after(
                                                    Duration::from_millis(250),
                                                );
                                            }
                                            let copy_lbl = if just_copied {
                                                "Copied"
                                            } else {
                                                "Copy Name"
                                            };
                                            let copy_btn = egui::Button::new(
                                                RichText::new(copy_lbl)
                                                    .font(FontId::proportional(10.5))
                                                    .color(if just_copied {
                                                        ACCENT_GREEN
                                                    } else {
                                                        TEXT_SECONDARY
                                                    }),
                                            )
                                            .fill(BG_CARD_ALT)
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if just_copied {
                                                    ACCENT_GREEN
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .min_size(Vec2::new(68.0, 22.0));
                                            if ui
                                                .add(copy_btn)
                                                .on_hover_text(
                                                    "Copy exact item name to clipboard",
                                                )
                                                .clicked()
                                            {
                                                ui.ctx().copy_text(goal.name.clone());
                                                self.copied_goal_toast =
                                                    Some((goal.id, Instant::now()));
                                            }

                                            if goal.listing_count > 0 {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} listed",
                                                        goal.listing_count
                                                    ))
                                                    .font(Self::font_mono(10.5))
                                                    .color(TEXT_MUTED),
                                                );
                                            }
                                        },
                                    );
                                },
                            );
                            ui.add_space(6.0);
                            let s1 = next_shape_idx(ui.ctx(), ui.layer_id());

                            let scroll_h = (top_card_h - 30.0 - 24.0 - 6.0).max(110.0);
                            let tip_offset = self
                                .scroll_feels
                                .entry("goal_tooltip")
                                .or_default()
                                .begin(ui.ctx(), ui.layer_id());
                            let mut sa = egui::ScrollArea::vertical()
                                .id_salt("goal_tooltip_scroll")
                                .auto_shrink([false, false])
                                .max_height(scroll_h);
                            if let Some(off) = tip_offset {
                                sa = sa.vertical_scroll_offset(off);
                            }
                            let tip_out = sa.show(ui, |ui| {
                                self.render_poe_item_tooltip(
                                    ui,
                                    goal,
                                    unit_chaos,
                                    div_rate,
                                    change_7d,
                                );
                            });
                            let measured_h = tip_out.content_size.y;
                            if measured_h > 40.0 {
                                let key = (goal.id, tooltip_w_bucket);
                                let prev = self.goal_tooltip_heights.insert(key, measured_h);
                                if prev.is_none_or(|p| (p - measured_h).abs() > 2.0) {
                                    ui.ctx().request_repaint();
                                }
                            }
                            self.scroll_feels
                                .entry("goal_tooltip")
                                .or_default()
                                .end(ui.ctx(), &tip_out, ui.painter());
                            let e1 = next_shape_idx(ui.ctx(), ui.layer_id());
                            goal_slots.push((s1, e1, c1));
                        });
                    });

                    ui.add_space(split_gap);

                    // BOTTOM ROW: Compact Historic Price Chart (eyebrow & unit toggle stay solid; stats & curve dissolve)
                    column_card(ui, right_w, bottom_h, |ui| {
                        let c2 = ui.clip_rect();
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.set_min_height(24.0);
                            ui.label(
                                RichText::new("HISTORIC PRICE")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .selectable_label(
                                            self.goal_chart_unit == CurrencyUnit::Chaos,
                                            RichText::new("Chaos").font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        self.goal_chart_unit = CurrencyUnit::Chaos;
                                    }
                                    if ui
                                        .selectable_label(
                                            self.goal_chart_unit == CurrencyUnit::Divine,
                                            RichText::new("Divine").font(Self::font_mono(11.0)),
                                        )
                                        .clicked()
                                    {
                                        self.goal_chart_unit = CurrencyUnit::Divine;
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        let s2 = next_shape_idx(ui.ctx(), ui.layer_id());

                        let (low_c, high_c, span_pct) = if goal.history.is_empty() {
                            (unit_chaos, unit_chaos, change_7d)
                        } else {
                            let lo = goal
                                .history
                                .iter()
                                .map(|p| p.chaos_value)
                                .fold(f64::INFINITY, f64::min);
                            let hi = goal
                                .history
                                .iter()
                                .map(|p| p.chaos_value)
                                .fold(f64::NEG_INFINITY, f64::max);
                            let first = goal.history[0].chaos_value.max(0.01);
                            let last = goal.history.last().map(|p| p.chaos_value).unwrap_or(first);
                            (lo, hi, Some(((last - first) / first) * 100.0))
                        };

                        ui.horizontal(|ui| {
                            ui.set_min_height(16.0);
                            let pct_str = match span_pct {
                                Some(p) if p.abs() >= 0.5 => {
                                    let s = if p > 0.0 { "+" } else { "" };
                                    format!("Trend {s}{p:.1}%")
                                }
                                _ => "Trend 0%".to_string(),
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Low {}   |   High {}   |   Current {}   |   {}",
                                        format_chaos_or_div(low_c, div_rate),
                                        format_chaos_or_div(high_c, div_rate),
                                        format_chaos_or_div(unit_chaos, div_rate),
                                        pct_str
                                    ))
                                    .font(Self::font_mono(10.5))
                                    .color(TEXT_SECONDARY),
                                )
                                .truncate(),
                            );
                        });
                        ui.add_space(8.0);

                        let chart_h = (bottom_h - 30.0 - 24.0 - 6.0 - 16.0 - 8.0).max(80.0);
                        if goal.history.is_empty() {
                            ui.add_space((chart_h * 0.4).max(20.0));
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Loading poe.ninja price history...")
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_MUTED),
                                );
                            });
                        } else {
                            render_goal_price_chart(
                                ui,
                                &goal.history,
                                div_rate,
                                self.goal_chart_unit == CurrencyUnit::Divine,
                                chart_h,
                            );
                        }
                        let e2 = next_shape_idx(ui.ctx(), ui.layer_id());
                        goal_slots.push((s2, e2, c2));
                    });
                },
            );
            self.goal_dissolve
                .apply(ui.ctx(), ui.layer_id(), &goal_slots);
        });
    }

    /// Renders an authentic in-game Path of Exile item tooltip plate:
    /// official 3-piece GGG rarity header artwork (`ItemsHeader*Left/Middle/Right`),
    /// official tapered ornate separators (`ItemsSeparator*`), and `Fontin-SmallCaps`
    /// typography across header, properties, requirements, PoE blue (`#8888ff`) mods,
    /// and `#af6025` flavour text.
    fn render_poe_item_tooltip(
        &mut self,
        ui: &mut egui::Ui,
        goal: &TrackedGoal,
        unit_chaos: f64,
        div_rate: f64,
        change_7d: Option<f64>,
    ) {
        let item_class = goal.effective_item_class();
        let (title_col, border_col, header_bg) = poe_rarity_palette(item_class);
        let poe_mod_blue = Color32::from_rgb(136, 136, 255);
        let poe_flavour_col = Color32::from_rgb(175, 96, 37);
        let poe_prop_col = Color32::from_rgb(142, 142, 150);
        let poe_bg = Color32::from_rgb(5, 6, 9);

        let paint_sep = |ui: &mut egui::Ui, icons: &mut IconCache| {
            ui.add_space(4.0);
            let w = ui.available_width().max(60.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 10.0), egui::Sense::hover());
            icons.paint_poe_separator(ui.painter(), r, item_class, border_col);
            ui.add_space(4.0);
        };

        egui::Frame::new()
            .fill(poe_bg)
            .corner_radius(CornerRadius::same(2))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    border_col.r(),
                    border_col.g(),
                    border_col.b(),
                    185,
                ),
            ))
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                let plate_w = ui.available_width().max(140.0);
                ui.set_min_width(plate_w);
                ui.set_max_width(plate_w);

                // Official 3-piece in-game GGG ornate rarity header bar with centered Fontin SmallCaps
                let sub_base = if !goal.base_type.is_empty()
                    && !goal.base_type.eq_ignore_ascii_case(&goal.name)
                {
                    goal.base_type.as_str()
                } else if !goal.variant.is_empty() {
                    goal.variant.as_str()
                } else {
                    ""
                };
                let has_sub = !sub_base.is_empty();
                let endcap_pad = (if has_sub { 46.0_f32 } else { 32.0_f32 }).min(plate_w * 0.24);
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

                let name_galley =
                    layout_centered(ui, &goal.name, Self::font_poe_smallcaps(16.5), title_col);
                let sub_galley = has_sub.then(|| {
                    layout_centered(ui, sub_base, Self::font_poe_smallcaps(13.5), title_col)
                });
                let text_block_h = name_galley.size().y
                    + sub_galley.as_ref().map(|g| 2.0 + g.size().y).unwrap_or(0.0);
                let header_h = (text_block_h + 14.0).max(if has_sub { 54.0 } else { 36.0 });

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
                    name_galley.clone(),
                    title_col,
                );
                cur_y += name_galley.size().y + 2.0;
                if let Some(sg) = sub_galley {
                    hp.galley(egui::pos2(header_rect.center().x, cur_y), sg, title_col);
                }

                // Inner body — authentic Fontin-SmallCaps & tapered ornate GGG separators
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_min_width((plate_w - 24.0).max(100.0));
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.5;

                            // Centered transparent official PoE item artwork
                            if !goal.icon.is_empty() {
                                let (art_r, _) = ui.allocate_exact_size(
                                    Vec2::new(56.0, 38.0),
                                    egui::Sense::hover(),
                                );
                                self.icons
                                    .paint_icon_in_rect(ui.painter(), art_r, &goal.icon);
                                ui.add_space(4.0);
                            }

                            // Properties + Variant separated cleanly from Requirements (authentic in-game PoE layout)
                            let mut has_meta = false;
                            let mut goal_prop_lines: Vec<crate::poe_api::StyledTooltipLine> = goal
                                .properties
                                .iter()
                                .map(|p| crate::poe_api::style_plain_property_line(p))
                                .filter(|l| !l.is_empty())
                                .collect();
                            let goal_ilvl_line =
                                extract_ilvl_from_styled_props(&mut goal_prop_lines);
                            for prop in &goal_prop_lines {
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        prop,
                                        Self::font_poe_smallcaps(12.5),
                                    ))
                                    .wrap(),
                                );
                                has_meta = true;
                            }
                            if !goal.variant.is_empty()
                                && !goal.variant.eq_ignore_ascii_case(&goal.base_type)
                            {
                                let var_line = crate::poe_api::style_plain_property_line(&format!(
                                    "Variant: {}",
                                    goal.variant
                                ));
                                ui.add(
                                    egui::Label::new(styled_tooltip_layout_job(
                                        &var_line,
                                        Self::font_poe_smallcaps(12.5),
                                    ))
                                    .wrap(),
                                );
                                has_meta = true;
                            }
                            if goal_ilvl_line.is_some() || goal.level_required.is_some() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                if let Some(ref ilvl) = goal_ilvl_line {
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            ilvl,
                                            Self::font_poe_smallcaps(12.5),
                                        ))
                                        .wrap(),
                                    );
                                }
                                if let Some(lv) = goal.level_required {
                                    let req_line = crate::poe_api::style_plain_requirement_line(
                                        &format!("Requires Level {lv}"),
                                    );
                                    ui.add(
                                        egui::Label::new(styled_tooltip_layout_job(
                                            &req_line,
                                            Self::font_poe_smallcaps(13.0),
                                        ))
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.implicit_mods.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                for m in &goal.implicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(13.5))
                                                .color(poe_mod_blue),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.explicit_mods.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                let exp_col = if item_class == 6 {
                                    Color32::from_rgb(199, 114, 52)
                                } else {
                                    poe_mod_blue
                                };
                                for m in &goal.explicit_mods {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(crate::poe_api::strip_poe_markup(m))
                                                .font(Self::font_poe_smallcaps(13.5))
                                                .color(exp_col),
                                        )
                                        .wrap(),
                                    );
                                }
                                has_meta = true;
                            }

                            if !goal.flavour_text.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&goal.flavour_text)
                                            .font(Self::font_poe_smallcaps(12.5))
                                            .color(poe_flavour_col),
                                    )
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            if !goal.description.is_empty() {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&goal.description)
                                            .font(Self::font_poe_italic(12.0))
                                            .color(poe_prop_col),
                                    )
                                    .wrap(),
                                );
                                has_meta = true;
                            }

                            // Clean fallback economy summary if no mod/description was available yet
                            if goal.implicit_mods.is_empty()
                                && goal.explicit_mods.is_empty()
                                && goal.description.is_empty()
                            {
                                if has_meta {
                                    paint_sep(ui, &mut self.icons);
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "Unit Price: {} ({:.1} c)",
                                        format_chaos_or_div(unit_chaos, div_rate),
                                        unit_chaos
                                    ))
                                    .font(Self::font_poe_smallcaps(12.5))
                                    .color(ACCENT_GOLD),
                                );
                                if let Some(pct) = change_7d {
                                    let sign = if pct > 0.0 { "+" } else { "" };
                                    let col = if pct > 0.5 {
                                        ACCENT_GREEN
                                    } else if pct < -0.5 {
                                        ACCENT_RED
                                    } else {
                                        TEXT_MUTED
                                    };
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(format!("7-Day Change: {sign}{pct:.1}%"))
                                            .font(Self::font_poe_smallcaps(12.0))
                                            .color(col),
                                    );
                                }
                            }
                        });
                    });
            });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        let outer_avail_w = ui.available_width().max(320.0);
        ui.vertical(|ui| {
            let avail_w = outer_avail_w.min(ui.available_width()).floor().max(300.0);
            let gap = 16.0;

                // First-start onboarding prompt when no Path of Exile account is bound yet
                if !state.is_account_bound() {
                    let busy = state.busy_message.is_some();
                    let banner = egui::Frame::new()
                        .fill(Color32::from_rgb(20, 23, 32))
                        .corner_radius(CornerRadius::same(4))
                        .stroke(Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(214, 166, 72, 115),
                        ))
                        .inner_margin(Margin {
                            left: 20,
                            right: 16,
                            top: 14,
                            bottom: 14,
                        })
                        .show(ui, |ui| {
                            let inner_banner_w = (avail_w - 38.0).max(240.0);
                            let btn_w = 178.0_f32;
                            let gap_x = 14.0_f32;
                            let text_w = (inner_banner_w - btn_w - gap_x).max(160.0);
                            ui.set_width(inner_banner_w);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap_x;
                                ui.allocate_ui_with_layout(
                                    Vec2::new(text_w, 0.0),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.set_width(text_w);
                                        ui.label(
                                            RichText::new(
                                                "GET STARTED · BIND YOUR PATH OF EXILE ACCOUNT",
                                            )
                                            .font(Self::font_semibold(11.5))
                                            .color(ACCENT_GOLD),
                                        );
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    "Sign in with Path of Exile to bind your account. Once connected, PoE Wealth will take you straight to the Stash tab to select which tabs to track and run your first snapshot.",
                                                )
                                                .font(FontId::proportional(12.5))
                                                .color(TEXT_PRIMARY),
                                            )
                                            .wrap(),
                                        );
                                    },
                                );
                                let cta_btn = egui::Button::new(
                                    RichText::new("Sign in with Path of Exile")
                                        .font(Self::font_semibold(12.0))
                                        .color(if busy {
                                            TEXT_MUTED
                                        } else {
                                            Color32::from_rgb(16, 18, 24)
                                        }),
                                )
                                .fill(if busy { BG_CARD_ALT } else { ACCENT_GOLD })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if busy {
                                        BORDER_SUBTLE
                                    } else {
                                        Color32::from_rgb(252, 224, 148)
                                    },
                                ))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(btn_w, 34.0));
                                if ui.add_enabled(!busy, cta_btn).clicked() {
                                    self.handle.send(TrackerCommand::LaunchWebLogin);
                                }
                            });
                        });
                    let br = banner.response.rect;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(br.left() + 1.0, br.top() + 5.0),
                            egui::pos2(br.left() + 4.0, br.bottom() - 5.0),
                        ),
                        CornerRadius::same(2),
                        ACCENT_GOLD,
                    );
                    ui.add_space(14.0);
                }

                let two_col = avail_w >= 760.0;
                let col_w = if two_col {
                    ((avail_w - gap) / 2.0).floor()
                } else {
                    avail_w.floor()
                };

                if two_col {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        self.render_settings_auth_card(ui, state, col_w, 420.0);
                        self.render_settings_tracking_card(ui, state, col_w, 420.0);
                    });
                } else {
                    self.render_settings_auth_card(ui, state, col_w, 0.0);
                    ui.add_space(gap);
                    self.render_settings_tracking_card(ui, state, col_w, 0.0);
                }

                ui.add_space(14.0);
                self.render_about_footer_bar(ui);
        });
    }

    /// Inline hyperlink aligned pixel-identically with `ui.label(...)`: delegates directly to
    /// `egui::Label::layout_in_ui` (0.0px vertical offset in every layout) and paints a crisp
    /// 1px underline + pointer cursor on hover.
    fn render_styled_hyperlink(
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
        let hovered = resp.hovered();
        if hovered {
            ui.painter()
                .galley_with_override_text_color(pos, galley, hover_col);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().line_segment(
                [
                    egui::pos2(resp.rect.left(), resp.rect.bottom() + 0.5),
                    egui::pos2(resp.rect.right(), resp.rect.bottom() + 0.5),
                ],
                Stroke::new(1.0_f32, hover_col),
            );
        } else {
            ui.painter().galley(pos, galley, rest_col);
        }
        let clicked = resp.clicked();
        resp.on_hover_text(tip);
        clicked
    }

    /// Subtle brighter inline hyperlink that highlights gold with a crisp 1px underline on hover.
    fn render_hyperlink_text(ui: &mut egui::Ui, label: &str, tip: &str) -> bool {
        Self::render_styled_hyperlink(
            ui,
            label,
            Self::font_mono(10.5),
            Color32::from_rgb(196, 206, 222),
            ACCENT_GOLD,
            tip,
        )
    }

    fn render_about_footer_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            ui.label(
                RichText::new(crate::app_info::APP_NAME)
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            let ver_label = format!("v{}", crate::app_info::APP_VERSION);
            if Self::render_hyperlink_text(ui, &ver_label, "View version changelog") {
                self.changelog_open = true;
                self.credits_open = false;
                self.privacy_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            if Self::render_hyperlink_text(
                ui,
                "Credits",
                "View external data sources, creators, and fair-use attribution",
            ) {
                self.credits_open = true;
                self.changelog_open = false;
                self.privacy_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            if Self::render_hyperlink_text(
                ui,
                "Privacy Policy",
                "View local-only privacy policy and SignPath code signing policy",
            ) {
                self.privacy_open = true;
                self.policy_tab = PolicyTab::Privacy;
                self.policy_tab_lip_from = None;
                self.policy_tab_last_bounds = None;
                self.changelog_open = false;
                self.credits_open = false;
            }

            ui.label(
                RichText::new("·")
                    .font(Self::font_mono(10.5))
                    .color(TEXT_MUTED),
            );

            if Self::render_hyperlink_text(
                ui,
                "GitHub",
                &format!("Open {}", crate::app_info::APP_REPO_URL),
            ) {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(crate::app_info::APP_REPO_URL));
            }

            ui.label(
                RichText::new(format!(
                    "· {} · {} License ({})",
                    crate::app_info::APP_CREDIT,
                    crate::app_info::APP_LICENSE,
                    crate::app_info::BUILD_GIT_SHA
                ))
                .font(Self::font_mono(10.5))
                .color(TEXT_MUTED),
            );
        });
    }

    /// Renders a scrollable modal viewport with egui's built-in scrollbar hidden and paints a
    /// sleek 4px indicator dead-center in the 18px right gutter between the cards and the outer
    /// modal border (`7px` gap on both sides). Invisible when idle, fades in while scrolling,
    /// and smoothly fades out once scrolling stops.
    fn render_modal_scroll_area(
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

    fn render_changelog_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.changelog_open = false;
            return;
        }

        // Dimmed scrim backdrop; click outside to close
        egui::Area::new(egui::Id::new("changelog_modal_backdrop"))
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
                    self.changelog_open = false;
                }
            });

        let modal_w = (screen.width() - 64.0).clamp(560.0, 760.0);
        let modal_max_h = (screen.height() - 48.0).clamp(320.0, 780.0);

        egui::Area::new(egui::Id::new("changelog_modal_window"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .default_size(Vec2::new(modal_w, modal_max_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .corner_radius(CornerRadius::same(5))
                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_width(modal_w);
                        ui.set_max_width(modal_w);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        // Top Folder-Tab Header Strip: `Changelog` | `Technical Review` + version + Close
                        let mut clicked_tab: Option<ChangelogTab> = None;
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
                                let gap = 4.0;
                                let mut tab_slots: Vec<(ChangelogTab, egui::Rect, egui::Response)> =
                                    Vec::with_capacity(2);

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for tab in
                                        [ChangelogTab::Changelog, ChangelogTab::TechnicalReview]
                                    {
                                        let active = self.changelog_tab == tab;
                                        let font = if active {
                                            Self::font_semibold(12.5)
                                        } else {
                                            FontId::proportional(12.5)
                                        };
                                        let galley = ui.painter().layout_no_wrap(
                                            tab.label().to_string(),
                                            font,
                                            TEXT_PRIMARY,
                                        );
                                        let tab_w = (galley.size().x + 28.0).max(112.0);
                                        let (slot, resp) = ui.allocate_exact_size(
                                            Vec2::new(tab_w, tab_h),
                                            egui::Sense::click(),
                                        );
                                        if resp.hovered() && !active {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if resp.clicked() {
                                            clicked_tab = Some(tab);
                                        }
                                        tab_slots.push((tab, slot, resp));
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.set_height(tab_h - 4.0);
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Close")
                                                            .font(Self::font_semibold(11.0))
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(BG_CARD)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .min_size(Vec2::new(58.0, 24.0)),
                                                )
                                                .clicked()
                                            {
                                                self.changelog_open = false;
                                            }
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
                                });

                                let shelf_y = tab_slots
                                    .first()
                                    .map(|(_, r, _)| r.bottom())
                                    .unwrap_or(strip_inner.bottom());
                                let slot_top = tab_slots
                                    .first()
                                    .map(|(_, r, _)| r.top())
                                    .unwrap_or(strip_inner.top());
                                let mut active_bounds: Option<(f32, f32, f32)> = None;

                                for (tab, slot, resp) in &tab_slots {
                                    let active = self.changelog_tab == *tab;
                                    let bounds = paint_folder_tab_cap(
                                        ui,
                                        tab.label(),
                                        slot.left(),
                                        slot.width(),
                                        slot_top,
                                        shelf_y,
                                        active,
                                        resp.hovered(),
                                        false,
                                    );
                                    if active {
                                        active_bounds = Some(bounds);
                                    }
                                }

                                let left_edge = strip_inner.left() - 16.0;
                                let right_edge = left_edge + modal_w;
                                if let Some((al, ar, at)) = active_bounds {
                                    if paint_folder_shelf_hairline_and_lip(
                                        ui.painter(),
                                        left_edge,
                                        right_edge,
                                        shelf_y,
                                        (al, ar, at),
                                        self.changelog_tab_lip_from,
                                        self.changelog_tab_anim_start,
                                        false,
                                    ) {
                                        ctx.request_repaint();
                                    }
                                    self.changelog_tab_last_bounds = Some((al, ar));
                                }
                            });

                        if let Some(next) = clicked_tab {
                            if self.changelog_tab != next {
                                self.changelog_tab_lip_from = self.changelog_tab_last_bounds;
                                self.changelog_tab = next;
                                self.changelog_tab_anim_start = Instant::now();
                            }
                        }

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

                                self.render_modal_scroll_area(
                                    ui,
                                    scroll_id,
                                    modal_max_h - 80.0,
                                    |ui| {
                                        let card_inner_w = (body_w - 24.0).max(240.0);
                                        for (idx, rel) in
                                            crate::app_info::CHANGELOG.iter().enumerate()
                                        {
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
                                                            RichText::new(format!(
                                                                "v{}",
                                                                rel.version
                                                            ))
                                                            .font(Self::font_mono_bold(12.0))
                                                            .color(ACCENT_GOLD),
                                                        );
                                                        ui.label(
                                                            RichText::new(rel.title)
                                                                .font(Self::font_semibold(12.0))
                                                                .color(TEXT_PRIMARY),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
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
                                                    for item in bullets {
                                                        ui.horizontal_top(|ui| {
                                                            ui.label(
                                                                RichText::new("•")
                                                                    .font(Self::font_semibold(11.5))
                                                                    .color(ACCENT_GOLD),
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(*item)
                                                                        .font(FontId::proportional(
                                                                            11.5,
                                                                        ))
                                                                        .color(TEXT_SECONDARY),
                                                                )
                                                                .wrap(),
                                                            );
                                                        });
                                                        ui.add_space(3.0);
                                                    }
                                                });
                                        }
                                    },
                                );
                            });
                    });
            });
    }

    fn render_credits_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.credits_open = false;
            return;
        }

        egui::Area::new(egui::Id::new("credits_modal_backdrop"))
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
                    self.credits_open = false;
                }
            });

        let modal_w = (screen.width() - 64.0).clamp(520.0, 760.0);

        egui::Area::new(egui::Id::new("credits_modal_window"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .corner_radius(CornerRadius::same(5))
                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_min_width(modal_w);
                        ui.set_max_width(modal_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("CREDITS & EXTERNAL SOURCES")
                                    .font(Self::font_semibold(13.0))
                                    .color(ACCENT_GOLD),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("Close")
                                                    .font(Self::font_semibold(11.0))
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .fill(BG_CARD)
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .min_size(Vec2::new(58.0, 24.0)),
                                        )
                                        .clicked()
                                    {
                                        self.credits_open = false;
                                    }
                                },
                            );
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
                                        RichText::new(format!(
                                            "by {} ({} License)",
                                            crate::app_info::APP_CREDIT,
                                            crate::app_info::APP_LICENSE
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
                                            if Self::render_hyperlink_text(
                                                ui,
                                                repo_display,
                                                &format!("Open {}", crate::app_info::APP_REPO_URL),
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
                            RichText::new("DATA SOURCES, ASSETS & CREATORS")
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
                                                let open_tip = format!("Open {}", entry.url);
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
                                                    RichText::new(format!("by {}", entry.author))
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
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(entry.role)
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
                                        RichText::new(crate::app_info::AUTHOR_ATTRIBUTION_NOTE)
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_SECONDARY),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(5.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(crate::app_info::FAIR_USE_DISCLAIMER)
                                            .font(FontId::proportional(10.5))
                                            .color(TEXT_MUTED),
                                    )
                                    .wrap(),
                                );
                            });
                    });
            });
    }

    fn render_privacy_modal(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.privacy_open = false;
            return;
        }

        egui::Area::new(egui::Id::new("privacy_modal_backdrop"))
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
                    self.privacy_open = false;
                }
            });

        let modal_w = (screen.width() - 64.0).clamp(560.0, 760.0);
        let modal_max_h = (screen.height() - 40.0).clamp(320.0, 810.0);

        egui::Area::new(egui::Id::new("privacy_modal_window"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .default_size(Vec2::new(modal_w, modal_max_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(BG_CANVAS)
                    .corner_radius(CornerRadius::same(5))
                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_width(modal_w);
                        ui.set_max_width(modal_w);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        // Top Folder-Tab Header Strip (exact full `modal_w`, matching main app tabs)
                        let mut clicked_tab: Option<PolicyTab> = None;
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
                                let gap = 4.0;
                                let mut tab_slots: Vec<(PolicyTab, egui::Rect, egui::Response)> =
                                    Vec::with_capacity(2);

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for tab in [PolicyTab::Privacy, PolicyTab::CodeSigning] {
                                        let active = self.policy_tab == tab;
                                        let font = if active {
                                            Self::font_semibold(12.5)
                                        } else {
                                            FontId::proportional(12.5)
                                        };
                                        let galley = ui.painter().layout_no_wrap(
                                            tab.label().to_string(),
                                            font,
                                            TEXT_PRIMARY,
                                        );
                                        let tab_w = (galley.size().x + 28.0).max(112.0);
                                        let (slot, resp) = ui.allocate_exact_size(
                                            Vec2::new(tab_w, tab_h),
                                            egui::Sense::click(),
                                        );
                                        if resp.hovered() && !active {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if resp.clicked() {
                                            clicked_tab = Some(tab);
                                        }
                                        tab_slots.push((tab, slot, resp));
                                    }

                                    // Right-aligned online doc hyperlinks next to Close
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.set_height(tab_h - 4.0);
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Close")
                                                            .font(Self::font_semibold(11.0))
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(BG_CARD)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .min_size(Vec2::new(58.0, 24.0)),
                                                )
                                                .clicked()
                                            {
                                                self.privacy_open = false;
                                            }
                                            ui.add_space(6.0);
                                            if Self::render_hyperlink_text(
                                                ui,
                                                "CODE_SIGNING.md",
                                                &format!(
                                                    "Open {}",
                                                    crate::app_info::APP_CODE_SIGNING_URL
                                                ),
                                            ) {
                                                ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                    crate::app_info::APP_CODE_SIGNING_URL,
                                                ));
                                            }
                                            ui.label(
                                                RichText::new("·")
                                                    .font(Self::font_mono(10.5))
                                                    .color(TEXT_MUTED),
                                            );
                                            if Self::render_hyperlink_text(
                                                ui,
                                                "PRIVACY.md",
                                                &format!(
                                                    "Open {}",
                                                    crate::app_info::APP_PRIVACY_URL
                                                ),
                                            ) {
                                                ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                    crate::app_info::APP_PRIVACY_URL,
                                                ));
                                            }
                                        },
                                    );
                                });

                                let shelf_y = tab_slots
                                    .first()
                                    .map(|(_, r, _)| r.bottom())
                                    .unwrap_or(strip_inner.bottom());
                                let slot_top = tab_slots
                                    .first()
                                    .map(|(_, r, _)| r.top())
                                    .unwrap_or(strip_inner.top());
                                let mut active_bounds: Option<(f32, f32, f32)> = None;

                                for (tab, slot, resp) in &tab_slots {
                                    let active = self.policy_tab == *tab;
                                    let bounds = paint_folder_tab_cap(
                                        ui,
                                        tab.label(),
                                        slot.left(),
                                        slot.width(),
                                        slot_top,
                                        shelf_y,
                                        active,
                                        resp.hovered(),
                                        false,
                                    );
                                    if active {
                                        active_bounds = Some(bounds);
                                    }
                                }

                                // Shelf hairline strictly to the left & right of the active cutout
                                let left_edge = strip_inner.left() - 16.0;
                                let right_edge = left_edge + modal_w;
                                if let Some((al, ar, at)) = active_bounds {
                                    if paint_folder_shelf_hairline_and_lip(
                                        ui.painter(),
                                        left_edge,
                                        right_edge,
                                        shelf_y,
                                        (al, ar, at),
                                        self.policy_tab_lip_from,
                                        self.policy_tab_anim_start,
                                        false,
                                    ) {
                                        ctx.request_repaint();
                                    }
                                    self.policy_tab_last_bounds = Some((al, ar));
                                }
                            });

                        if let Some(next) = clicked_tab {
                            if self.policy_tab != next {
                                self.policy_tab_lip_from = self.policy_tab_last_bounds;
                                self.policy_tab = next;
                                self.policy_tab_anim_start = Instant::now();
                            }
                        }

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
                                            "LOCAL-FIRST & ZERO TELEMETRY",
                                            format!(
                                                "Effective {}",
                                                crate::app_info::PRIVACY_EFFECTIVE_DATE
                                            ),
                                            crate::app_info::PRIVACY_POLICY_SUMMARY,
                                            crate::app_info::PRIVACY_POLICY_SECTIONS,
                                        ),
                                        PolicyTab::CodeSigning => (
                                            "code_signing_modal_scroll",
                                            "SIGNPATH FOUNDATION CODE SIGNING",
                                            "Windows Releases".to_string(),
                                            crate::app_info::CODE_SIGNING_SUMMARY,
                                            crate::app_info::CODE_SIGNING_SECTIONS,
                                        ),
                                    };

                                self.render_modal_scroll_area(
                                    ui,
                                    scroll_id,
                                    modal_max_h - 80.0,
                                    |ui| {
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
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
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

                                        for sec in sections {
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
                                                        RichText::new(sec.heading)
                                                            .font(Self::font_semibold(12.0))
                                                            .color(TEXT_PRIMARY),
                                                    );
                                                    ui.add_space(5.0);
                                                    for bullet in sec.bullets {
                                                        ui.horizontal_top(|ui| {
                                                            ui.label(
                                                                RichText::new("•")
                                                                    .font(Self::font_semibold(11.5))
                                                                    .color(ACCENT_GOLD),
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(*bullet)
                                                                        .font(FontId::proportional(
                                                                            11.5,
                                                                        ))
                                                                        .color(TEXT_SECONDARY),
                                                                )
                                                                .wrap(),
                                                            );
                                                        });
                                                        ui.add_space(2.0);
                                                    }
                                                });
                                        }
                                    },
                                );
                            });
                    });
            });
    }

    fn render_settings_auth_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        col_w: f32,
        min_h: f32,
    ) {
        // Left column: Account & Auth
        column_card(ui, col_w, min_h, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ACCOUNT & AUTHENTICATION")
                        .font(Self::font_semibold(10.5))
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge = if state.poesessid_configured {
                        RichText::new("CONNECTED")
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_GREEN)
                    } else {
                        RichText::new("NOT SIGNED IN")
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_AMBER)
                    };
                    ui.label(badge);
                });
            });
            ui.add_space(12.0);

            // Primary in-app WebKit login button (Steam / email / 2FA)
            let busy = state.busy_message.is_some();
            let login_label = if state.poesessid_configured {
                "Re-authenticate with Path of Exile"
            } else {
                "Sign in with Path of Exile"
            };
            let login_btn = egui::Button::new(
                RichText::new(login_label)
                    .font(Self::font_semibold(12.5))
                    .color(if busy { TEXT_MUTED } else { ACCENT_GOLD }),
            )
            .fill(BG_CARD_ALT)
            .stroke(Stroke::new(
                1.0_f32,
                if busy { BORDER_SUBTLE } else { ACCENT_GOLD_DIM },
            ))
            .corner_radius(CornerRadius::same(3))
            .min_size(Vec2::new(ui.available_width(), 34.0));
            if ui.add_enabled(!busy, login_btn).clicked() {
                self.handle.send(TrackerCommand::LaunchWebLogin);
            }
            ui.add_space(4.0);
            #[cfg(target_os = "windows")]
            let login_hint = "Opens a clean ephemeral login window (Steam, Epic, or email). Saves POESESSID locally in your Windows user profile and auto-fills Account Name.";
            #[cfg(not(target_os = "windows"))]
            let login_hint = "Opens a clean ephemeral login window (Steam, Epic, or email). Saves POESESSID locally with 0600 permissions and auto-fills Account Name.";
            ui.add(
                egui::Label::new(
                    RichText::new(login_hint)
                        .font(FontId::proportional(10.5))
                        .color(TEXT_MUTED),
                )
                .wrap(),
            );

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(10.0);

            ui.label(
                RichText::new("Account Name")
                    .font(Self::font_semibold(12.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            let acct_resp = ui.add(
                egui::TextEdit::singleline(&mut self.draft_cfg.account_name)
                    .desired_width(f32::INFINITY),
            );
            paint_faded_input_hint(
                ui,
                &acct_resp,
                self.draft_cfg.account_name.is_empty(),
                "Name#1234 (auto-filled on sign-in)",
                12.5,
                6.0,
            );
            if acct_resp.changed() {
                self.settings_dirty = true;
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Manual POESESSID Override")
                        .font(Self::font_semibold(11.5))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let badge = if state.poesessid_configured {
                        RichText::new("STORED")
                            .font(Self::font_mono_bold(10.0))
                            .color(ACCENT_GREEN)
                    } else {
                        RichText::new("OPTIONAL")
                            .font(Self::font_mono_bold(10.0))
                            .color(TEXT_MUTED)
                    };
                    ui.label(badge);
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(if self.show_poesessid { "Hide" } else { "Show" })
                                .min_size(Vec2::new(56.0, 24.0)),
                        )
                        .clicked()
                    {
                        self.show_poesessid = !self.show_poesessid;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.draft_poesessid)
                                .password(!self.show_poesessid)
                                .desired_width(f32::INFINITY),
                        );
                        paint_faded_input_hint(
                            ui,
                            &resp,
                            self.draft_poesessid.is_empty(),
                            if state.poesessid_configured {
                                "Leave blank to keep stored session"
                            } else {
                                "Or paste 32-char POESESSID manually"
                            },
                            12.5,
                            6.0,
                        );
                        if resp.changed() {
                            self.settings_dirty = true;
                        }
                    });
                });
            });

            ui.add_space(16.0);
            let inner_w = ui.available_width();
            let half_w = ((inner_w - 12.0) / 2.0).floor().max(100.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                ui.allocate_ui_with_layout(
                    Vec2::new(half_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.label(
                            RichText::new("League")
                                .font(Self::font_semibold(12.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(4.0);
                        let trigger_w = (half_w - 4.0).max(80.0);
                        let selected_league = if self.draft_cfg.league.trim().is_empty() {
                            "Select league"
                        } else {
                            self.draft_cfg.league.as_str()
                        };
                        let (trig_rect, clicked) = Self::render_settings_dropdown_trigger(
                            ui,
                            trigger_w,
                            selected_league,
                            self.draft_cfg.league.trim().is_empty(),
                            self.settings_league_open,
                        );
                        self.settings_league_rect = trig_rect;
                        if clicked {
                            self.settings_league_open = !self.settings_league_open;
                            if self.settings_league_open {
                                self.settings_char_open = false;
                            }
                        }
                    },
                );

                ui.allocate_ui_with_layout(
                    Vec2::new(half_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.label(
                            RichText::new("Character")
                                .font(Self::font_semibold(12.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(4.0);
                        let has_league_chars = state
                            .characters
                            .iter()
                            .any(|c| c.league.eq_ignore_ascii_case(&self.draft_cfg.league));
                        let (selected_label, is_placeholder) =
                            if !self.draft_cfg.character_name.is_empty() {
                                (self.draft_cfg.character_name.clone(), false)
                            } else if state.characters.is_empty() {
                                ("Load characters...".to_string(), true)
                            } else if !has_league_chars {
                                (format!("No {} characters", self.draft_cfg.league), true)
                            } else {
                                ("Select character".to_string(), true)
                            };
                        let trigger_w = (half_w - 4.0).max(80.0);
                        let (trig_rect, clicked) = Self::render_settings_dropdown_trigger(
                            ui,
                            trigger_w,
                            &selected_label,
                            is_placeholder,
                            self.settings_char_open,
                        );
                        self.settings_char_rect = trig_rect;
                        if clicked {
                            self.settings_char_open = !self.settings_char_open;
                            if self.settings_char_open {
                                self.settings_league_open = false;
                            }
                        }
                    },
                );
            });

            ui.add_space(14.0);
            ui.label(
                RichText::new("Client.txt Path")
                    .font(Self::font_semibold(12.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("Auto-detect").min_size(Vec2::new(88.0, 24.0)))
                        .clicked()
                    {
                        if let Some(p) = guess_client_log_path() {
                            self.draft_cfg.client_log_path = p.to_string_lossy().into_owned();
                            self.settings_dirty = true;
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.draft_cfg.client_log_path)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            self.settings_dirty = true;
                        }
                    });
                });
            });

            ui.add_space(18.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let save_btn = egui::Button::new(
                    RichText::new("Save Settings")
                        .font(Self::font_semibold(12.0))
                        .color(ACCENT_GOLD),
                )
                .fill(BG_CARD_ALT)
                .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                .min_size(Vec2::new(108.0, 30.0));
                if ui.add(save_btn).clicked() {
                    let new_sess = (!self.draft_poesessid.trim().is_empty())
                        .then(|| self.draft_poesessid.clone());
                    self.handle.send(TrackerCommand::SaveSettings {
                        config: self.draft_cfg.clone(),
                        new_poesessid: new_sess,
                    });
                    self.draft_poesessid.clear();
                    self.settings_dirty = false;
                }

                if ui
                    .add_sized(Vec2::new(112.0, 30.0), egui::Button::new("Load Characters"))
                    .clicked()
                {
                    self.handle.send(TrackerCommand::FetchCharacters);
                }
                if ui
                    .add_sized(Vec2::new(110.0, 30.0), egui::Button::new("Load Stash Tabs"))
                    .clicked()
                {
                    self.handle.send(TrackerCommand::FetchStashTabList);
                }
            });

            if state.poesessid_configured || !state.config.account_name.trim().is_empty() {
                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if !self.disconnect_confirm {
                        ui.label(
                            RichText::new("Unbind account and reset local data")
                                .font(FontId::proportional(11.0))
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let disc_btn = egui::Button::new(
                                    RichText::new("Disconnect Account")
                                        .font(Self::font_semibold(11.5))
                                        .color(ACCENT_RED),
                                )
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(224, 108, 117, 130),
                                ))
                                .min_size(Vec2::new(136.0, 28.0));
                                if ui
                                    .add(disc_btn)
                                    .on_hover_text(
                                        "Disconnect Path of Exile account, clear saved POESESSID, and reset local snapshots and settings to default",
                                    )
                                    .clicked()
                                {
                                    self.disconnect_confirm = true;
                                }
                            },
                        );
                    } else {
                        ui.label(
                            RichText::new("Clear session, config & local DB?")
                                .font(Self::font_semibold(11.5))
                                .color(ACCENT_RED),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let confirm_btn = egui::Button::new(
                                    RichText::new("Confirm Reset")
                                        .font(Self::font_semibold(11.5))
                                        .color(Color32::from_rgb(250, 240, 240)),
                                )
                                .fill(Color32::from_rgb(168, 52, 62))
                                .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                .min_size(Vec2::new(104.0, 28.0));
                                if ui.add(confirm_btn).clicked() {
                                    self.disconnect_confirm = false;
                                    self.handle.send(TrackerCommand::DisconnectAccount);
                                }
                                ui.add_space(6.0);
                                if ui
                                    .add(
                                        egui::Button::new("Cancel")
                                            .min_size(Vec2::new(62.0, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.disconnect_confirm = false;
                                }
                            },
                        );
                    }
                });
            }
        });
    }

    fn render_settings_dropdown_trigger(
        ui: &mut egui::Ui,
        width: f32,
        label: &str,
        muted: bool,
        is_open: bool,
    ) -> (egui::Rect, bool) {
        let h = 28.0_f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), egui::Sense::click());
        let active = is_open || resp.hovered();
        let fill = if active {
            Color32::from_rgb(24, 28, 39)
        } else {
            BG_CARD_ALT
        };
        let stroke = if is_open {
            ACCENT_GOLD
        } else if resp.hovered() {
            ACCENT_GOLD_DIM
        } else {
            BORDER_SUBTLE
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(3),
            fill,
            Stroke::new(1.0_f32, stroke),
            egui::StrokeKind::Inside,
        );

        let text_col = if muted { TEXT_MUTED } else { TEXT_PRIMARY };
        let mut job = egui::text::LayoutJob::single_section(
            label.to_string(),
            egui::TextFormat {
                font_id: FontId::proportional(12.0),
                color: text_col,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: (rect.width() - 30.0).max(24.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = p.layout_job(job);
        ui.painter_at(rect.shrink2(Vec2::new(6.0, 2.0))).galley(
            egui::pos2(rect.left() + 9.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );

        // Crisp vector chevron on the right (flips smoothly when open)
        let cx = rect.right() - 12.0;
        let cy = rect.center().y;
        let chev_col = if active { ACCENT_GOLD } else { TEXT_SECONDARY };
        let (dy_top, dy_bot) = if is_open { (2.0, -2.0) } else { (-2.0, 2.0) };
        p.line_segment(
            [
                egui::pos2(cx - 3.5, cy + dy_top),
                egui::pos2(cx, cy + dy_bot),
            ],
            Stroke::new(1.4_f32, chev_col),
        );
        p.line_segment(
            [
                egui::pos2(cx, cy + dy_bot),
                egui::pos2(cx + 3.5, cy + dy_top),
            ],
            Stroke::new(1.4_f32, chev_col),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        (rect, resp.clicked())
    }

    /// Configures the same thin semi-transparent floating scrollbar used by the top-left character dropdown.
    fn apply_compact_popup_scroll_style(ui: &mut egui::Ui) {
        let sc = &mut ui.style_mut().spacing.scroll;
        sc.floating = true;
        sc.bar_width = 5.0;
        sc.floating_width = 4.0;
        sc.floating_allocated_width = 12.0;
        sc.bar_inner_margin = 5.0;
        sc.bar_outer_margin = 2.0;
        sc.handle_min_length = 20.0;
        sc.foreground_color = true;
        sc.dormant_background_opacity = 0.0;
        sc.active_background_opacity = 0.0;
        sc.interact_background_opacity = 0.25;
        sc.dormant_handle_opacity = 0.45;
        sc.active_handle_opacity = 0.72;
        sc.interact_handle_opacity = 0.96;

        let vis = ui.visuals_mut();
        vis.extreme_bg_color = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(148, 160, 180, 72);
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(212, 169, 91, 140);
        vis.widgets.hovered.bg_stroke = Stroke::NONE;
        vis.widgets.active.bg_fill = Color32::from_rgba_unmultiplied(212, 169, 91, 195);
        vis.widgets.active.bg_stroke = Stroke::NONE;
    }

    fn render_settings_league_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_league_open = false;
            return;
        }
        let trig = self.settings_league_rect;
        if !trig.is_positive() {
            self.settings_league_open = false;
            return;
        }

        // Show ONLY leagues where the player has >= 1 character when characters are loaded,
        // sorted strictly by relevance; fall back to available_leagues before login.
        let dropdown_leagues: Vec<(String, usize)> = if !state.characters.is_empty() {
            let mut filtered: Vec<(String, usize)> = state
                .available_leagues
                .iter()
                .filter_map(|l| {
                    let cnt = state
                        .characters
                        .iter()
                        .filter(|c| c.league.eq_ignore_ascii_case(l))
                        .count();
                    (cnt > 0).then(|| (l.clone(), cnt))
                })
                .collect();
            if filtered.is_empty() {
                filtered = state
                    .available_leagues
                    .iter()
                    .map(|l| (l.clone(), 0))
                    .collect();
            }
            filtered
        } else {
            state
                .available_leagues
                .iter()
                .map(|l| (l.clone(), 0))
                .collect()
        };

        const MAX_VISIBLE: usize = 6;
        const ROW_H: f32 = 26.0;
        let popup_w = trig.width().max(180.0);
        let needs_scroll = dropdown_leagues.len() > MAX_VISIBLE;
        let visible_rows = dropdown_leagues.len().clamp(1, MAX_VISIBLE);
        let list_h = visible_rows as f32 * ROW_H;
        let est_h = list_h + 10.0;
        let screen = ctx.screen_rect();
        let anchor_y = if trig.bottom() + 4.0 + est_h <= screen.bottom() - 8.0 {
            trig.bottom() + 4.0
        } else {
            (trig.top() - 4.0 - est_h).max(screen.top() + 8.0)
        };
        let anchor = egui::pos2(trig.left(), anchor_y);

        let mut picked: Option<String> = None;

        // Exact same smooth fade-in Area animation as the top-left character picker!
        let area_resp = egui::Area::new(egui::Id::new("settings_league_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 250))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 22,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w - 10.0);
                        ui.set_max_width(popup_w - 10.0);
                        Self::apply_compact_popup_scroll_style(ui);

                        let vis_mode = if needs_scroll {
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                        } else {
                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                        };
                        egui::ScrollArea::vertical()
                            .id_salt("settings_league_popup_scroll")
                            .min_scrolled_height(list_h)
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(vis_mode)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let row_w = ui.available_width().max(100.0);
                                for (l, char_cnt) in &dropdown_leagues {
                                    let is_cur = l.eq_ignore_ascii_case(&self.draft_cfg.league);
                                    let (row_r, resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, ROW_H),
                                        egui::Sense::click(),
                                    );
                                    if is_cur {
                                        ui.painter().rect_filled(
                                            row_r,
                                            CornerRadius::same(3),
                                            Color32::from_rgba_unmultiplied(212, 169, 91, 28),
                                        );
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(
                                            row_r,
                                            CornerRadius::same(3),
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 13),
                                        );
                                    }

                                    let menu_label = if *char_cnt > 0 {
                                        format!("{l} ({char_cnt})")
                                    } else {
                                        l.clone()
                                    };
                                    let col = if is_cur { ACCENT_GOLD } else { TEXT_PRIMARY };
                                    let font = if is_cur {
                                        Self::font_semibold(12.0)
                                    } else {
                                        FontId::proportional(12.0)
                                    };
                                    let mut job = egui::text::LayoutJob::single_section(
                                        menu_label,
                                        egui::TextFormat {
                                            font_id: font,
                                            color: col,
                                            ..Default::default()
                                        },
                                    );
                                    job.wrap = egui::text::TextWrapping {
                                        max_width: (row_r.width() - 16.0).max(40.0),
                                        max_rows: 1,
                                        break_anywhere: true,
                                        overflow_character: Some('…'),
                                    };
                                    let galley = ui.painter().layout_job(job);
                                    ui.painter_at(row_r).galley(
                                        egui::pos2(
                                            row_r.left() + 8.0,
                                            row_r.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        col,
                                    );
                                    if resp.clicked() {
                                        picked = Some(l.clone());
                                    }
                                }
                            });
                    });
            });

        if let Some(chosen) = picked {
            self.settings_league_open = false;
            if !chosen.eq_ignore_ascii_case(&self.draft_cfg.league) {
                self.draft_cfg.league = chosen.clone();
                self.settings_dirty = true;
                let in_new_league = state.characters.iter().any(|c| {
                    c.name == self.draft_cfg.character_name
                        && c.league.eq_ignore_ascii_case(&chosen)
                });
                if !in_new_league {
                    self.draft_cfg.character_name = state
                        .characters
                        .iter()
                        .filter(|c| c.league.eq_ignore_ascii_case(&chosen))
                        .max_by_key(|c| c.level)
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                }
            }
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area_resp.response.rect.contains(p) && !trig.contains(p))
            });
            if clicked_outside {
                self.settings_league_open = false;
            }
        }
    }

    fn render_settings_char_popup(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_char_open = false;
            return;
        }
        let trig = self.settings_char_rect;
        if !trig.is_positive() {
            self.settings_char_open = false;
            return;
        }

        let league_count = state
            .characters
            .iter()
            .filter(|c| c.league.eq_ignore_ascii_case(&self.draft_cfg.league))
            .count();

        const MAX_VISIBLE: usize = 6;
        const ROW_H: f32 = 26.0;
        let popup_w = trig.width().max(210.0);
        let visible_rows = league_count.clamp(1, MAX_VISIBLE);
        let list_h = visible_rows as f32 * ROW_H;
        let est_h = list_h + 10.0;
        let screen = ctx.screen_rect();
        let anchor_y = if trig.bottom() + 4.0 + est_h <= screen.bottom() - 8.0 {
            trig.bottom() + 4.0
        } else {
            (trig.top() - 4.0 - est_h).max(screen.top() + 8.0)
        };
        let anchor = egui::pos2(trig.left(), anchor_y);

        let mut picked_char: Option<String> = None;
        let mut request_fetch = false;
        let empty_lbl = format!("No characters in {}", self.draft_cfg.league);

        let area_resp = egui::Area::new(egui::Id::new("settings_char_floating_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(15, 19, 27, 250))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(4))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 22,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(popup_w - 10.0);
                        ui.set_max_width(popup_w - 10.0);
                        let (picked, fetch) = Self::render_character_picker_list(
                            ui,
                            state,
                            &self.draft_cfg.league,
                            &self.draft_cfg.character_name,
                            "settings_char_popup_scroll",
                            MAX_VISIBLE,
                            ROW_H,
                            3,
                            (popup_w - 10.0).max(100.0),
                            &empty_lbl,
                        );
                        picked_char = picked;
                        request_fetch = fetch;
                    });
            });

        if let Some(chosen) = picked_char {
            self.settings_char_open = false;
            if chosen != self.draft_cfg.character_name {
                self.draft_cfg.character_name = chosen;
                self.settings_dirty = true;
            }
        } else if request_fetch {
            self.settings_char_open = false;
            self.handle.send(TrackerCommand::FetchCharacters);
        } else {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area_resp.response.rect.contains(p) && !trig.contains(p))
            });
            if clicked_outside {
                self.settings_char_open = false;
            }
        }
    }

    fn render_settings_tracking_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        col_w: f32,
        min_h: f32,
    ) {
        // Right column: Tracking & Stash Tabs
        column_card(ui, col_w, min_h, |ui| {
            ui.label(
                RichText::new("TRACKING & STASH TABS")
                    .font(Self::font_semibold(10.5))
                    .color(TEXT_MUTED),
            );
            ui.add_space(14.0);

            let playable_cnt = state
                .stash_tabs
                .iter()
                .filter(|t| !t.hidden && !t.tab_type.eq_ignore_ascii_case("Folder"))
                .count();
            let checked_cnt = state.config.tracked_tab_ids.len();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Queried stash tabs ({checked_cnt} / {playable_cnt} selected)"
                    ))
                    .font(FontId::proportional(12.0))
                    .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new("Configure")
                                .font(FontId::proportional(11.5))
                                .color(ACCENT_GOLD),
                        )
                        .on_hover_text("Open Stash to check or uncheck queried stash tabs")
                        .clicked()
                    {
                        self.switch_tab(NavTab::Inventory);
                    }
                });
            });
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Minimum item value")
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.draft_cfg.min_item_chaos)
                                .range(0.0..=500.0)
                                .speed(0.5)
                                .suffix(" c"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Auto economy snapshot interval (0 = manual)")
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if ui
                            .add(
                                egui::DragValue::new(&mut self.draft_cfg.auto_snapshot_mins)
                                    .range(0..=180)
                                    .suffix(" min"),
                            )
                            .on_hover_text(
                                "Default 30 min aligns with GGG's 1800s stash quota (1 full sync per 30m leaves plenty of headroom for manual snapshots).",
                            )
                            .changed()
                        {
                            self.settings_dirty = true;
                        }
                    },
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Auto price refresh interval (0 = manual)")
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.draft_cfg.auto_price_refresh_mins)
                                .range(0..=60)
                                .suffix(" min"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);

            // Overview Currency Rates configurator (full currency names, 1-3 pairs)
            let (mut pairs, currency_names) = Self::collect_rate_pairs_and_names(state);
            let mut rates_changed = false;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("OVERVIEW CURRENCY RATES ({}/3 PAIRS)", pairs.len()))
                        .font(Self::font_semibold(10.0))
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Reset").clicked() {
                        pairs = default_currency_rate_pairs();
                        rates_changed = true;
                    }
                    if pairs.len() < 3 && ui.small_button("+ Add").clicked() {
                        let next = Self::next_default_currency_pair(pairs.len());
                        pairs.push(next);
                        rates_changed = true;
                    }
                });
            });
            ui.add_space(6.0);
            let row_w = ui.available_width();
            if Self::render_currency_rate_pair_rows(
                ui,
                &mut pairs,
                &currency_names,
                "set_rate",
                row_w,
                5.0,
                28.0,
                18.0,
                4.0,
            ) {
                rates_changed = true;
            }
            if rates_changed {
                self.draft_cfg.currency_rate_pairs = pairs.clone();
                self.handle
                    .send(TrackerCommand::UpdateCurrencyRatePairs(pairs));
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("Compact DB")
                        .on_hover_text(
                            "Promote aged snapshots (>7d / >30d / >180d) into compressed archive DBs and run SQLite VACUUM",
                        )
                        .clicked()
                    {
                        self.handle.send(TrackerCommand::CompactDatabase);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let mb = state.db_stats.db_size_bytes as f64 / (1024.0 * 1024.0);
                        let hot_mb = state.db_stats.hot_size_bytes as f64 / (1024.0 * 1024.0);
                        let arch_mb = state.db_stats.archive_size_bytes as f64 / (1024.0 * 1024.0);
                        let db_line = if state.db_stats.archive_size_bytes > 0 {
                            format!(
                                "SQLite DB: {mb:.2} MB ({hot_mb:.2} hot + {arch_mb:.2} archived)  |  {} snapshots (<7d hot · 7d/30d/180d+ lossless)",
                                state.db_stats.total_snapshots
                            )
                        } else {
                            format!(
                                "SQLite DB: {mb:.2} MB  |  {} snapshots  (<7d hot · 7d / 30d / 180d+ lossless archives)",
                                state.db_stats.total_snapshots
                            )
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(db_line)
                                    .font(Self::font_mono(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                });
            });
        });
    }
}

/// Allocates an exact-width card whose inner content ALWAYS uses a `top_down` vertical layout,
/// regardless of whether the parent container is `horizontal`, `horizontal_top`, or `bottom_up`.
fn column_card(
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

/// Paints the exact `local.poe.wealth.svg` app emblem (`viewBox="0 0 128 128"`) directly as
/// anti-aliased vectors so it stays razor-sharp at every display scale factor.
fn paint_poe_wealth_logo(painter: &egui::Painter, rect: egui::Rect) {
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

    // Inner translucent gold diamond (`64,42 82,64 64,86 46,64`, opacity 0.22)
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(64.0, 42.0),
            pt(82.0, 64.0),
            pt(64.0, 86.0),
            pt(46.0, 64.0),
        ],
        Color32::from_rgba_unmultiplied(216, 177, 100, 56),
        Stroke::NONE,
    ));

    // Outer gold diamond (`64,24 98,64 64,104 30,64`, stroke-width 6)
    painter.add(egui::Shape::closed_line(
        vec![
            pt(64.0, 24.0),
            pt(98.0, 64.0),
            pt(64.0, 104.0),
            pt(30.0, 64.0),
        ],
        Stroke::new((6.0 * s).max(1.5), Color32::from_rgb(218, 177, 100)),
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

    // Gold peak dot (`cx=88, cy=46, r=4.5`)
    painter.circle_filled(
        pt(88.0, 46.0),
        (4.5 * s).max(1.4),
        Color32::from_rgb(212, 169, 91),
    );
}

/// Softly tones raw Path of Exile tab RGB colors onto deep obsidian so they match
/// WealthyExile's restrained, readable stash tab list aesthetic.
fn toned_tab_fill(r: u8, g: u8, b: u8) -> Color32 {
    let mix =
        |c: u8, base: f32| -> u8 { ((c as f32 * 0.62) + (base * 0.38)).clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(mix(r, 18.0), mix(g, 20.0), mix(b, 26.0))
}

fn brighten_color(c: Color32, delta: u8) -> Color32 {
    Color32::from_rgb(
        c.r().saturating_add(delta),
        c.g().saturating_add(delta),
        c.b().saturating_add(delta),
    )
}

fn contrast_tab_text(bg: Color32) -> Color32 {
    let luma = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if luma > 108.0 {
        Color32::from_rgb(20, 23, 30)
    } else {
        Color32::from_rgb(238, 198, 134)
    }
}

/// Paints a uniform, solidified integral area fill beneath a monotonic polyline `pts` down to
/// `base_y`, using shared vertex indices and zero-width step elision so every pixel inside the
/// integrated region is shaded identically with zero diagonal Gouraud creases, zero vertical
/// brightness walls at rapid snapshot steps, and zero double-blended overlaps.
fn paint_uniform_integral_area(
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

fn render_net_worth_chart(
    ui: &mut egui::Ui,
    history: &[NetWorthPoint],
    use_div: bool,
    chart_h: f32,
) -> Option<usize> {
    let w = ui.available_width().max(180.0);
    let h = chart_h.max(140.0);
    let (outer, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
    let painter = ui.painter_at(outer);

    let left_pad = 58.0;
    let right_pad = 12.0;
    let top_pad = 12.0;
    let bottom_pad = 22.0;
    let plot_rect = egui::Rect::from_min_max(
        egui::pos2(outer.min.x + left_pad, outer.min.y + top_pad),
        egui::pos2(
            (outer.max.x - right_pad).max(outer.min.x + left_pad + 40.0),
            (outer.max.y - bottom_pad).max(outer.min.y + top_pad + 40.0),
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

    let values: Vec<f64> = history
        .iter()
        .map(|pt| {
            if use_div {
                pt.total_chaos / pt.divine_chaos.max(20.0)
            } else {
                pt.total_chaos
            }
        })
        .collect();

    let mut min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
    let mut max_v = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max_v - min_v;
    if span < 0.05 {
        let pad = (max_v.abs() * 0.12).max(1.0);
        min_v = (min_v - pad).max(0.0);
        max_v += pad;
    } else {
        let pad = span * 0.14;
        min_v = (min_v - pad).max(0.0);
        max_v += pad;
    }
    let y_span = (max_v - min_v).max(0.1);

    let unit_sfx = if use_div { "d" } else { "c" };
    // 4 clean horizontal gridlines + crisp right-aligned Y-axis labels
    let ticks = 3usize;
    for i in 0..=ticks {
        let frac = i as f32 / ticks as f32;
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
        let val = min_v + y_span * frac as f64;
        let label = if use_div {
            if val >= 100.0 {
                format!("{val:.0}{unit_sfx}")
            } else {
                format!("{val:.1}{unit_sfx}")
            }
        } else if val >= 1000.0 {
            format!("{:.1}k{unit_sfx}", val / 1000.0)
        } else {
            format!("{val:.0}{unit_sfx}")
        };
        painter.text(
            egui::pos2(plot_rect.left() - 7.0, y),
            egui::Align2::RIGHT_CENTER,
            label,
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    }

    // Compute screen positions of every snapshot anchor dot
    let n = history.len();
    let x_inset = 8.0_f32;
    let x_left = plot_rect.left() + x_inset;
    let x_right = (plot_rect.right() - x_inset).max(x_left + 1.0);
    let t_first = history[0].timestamp.timestamp_millis() as f64;
    let t_last = history[n - 1].timestamp.timestamp_millis() as f64;
    let t_span = (t_last - t_first).max(0.0);

    let screen_pts: Vec<egui::Pos2> = history
        .iter()
        .enumerate()
        .map(|(idx, pt)| {
            let x_frac = if n == 1 {
                0.5
            } else if t_span > 0.0 {
                ((pt.timestamp.timestamp_millis() as f64 - t_first) / t_span) as f32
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

    // Real local timestamps along X-axis (first, middle, last)
    let multi_day = history[0].timestamp.with_timezone(&Local).date_naive()
        != history[n - 1].timestamp.with_timezone(&Local).date_naive();
    let fmt_ts = |pt: &NetWorthPoint| -> String {
        let lt = pt.timestamp.with_timezone(&Local);
        if multi_day {
            lt.format("%b %d %H:%M").to_string()
        } else {
            lt.format("%H:%M").to_string()
        }
    };
    let axis_y = plot_rect.bottom() + 12.0;
    if n == 1 {
        painter.text(
            egui::pos2(screen_pts[0].x, axis_y),
            egui::Align2::CENTER_CENTER,
            fmt_ts(&history[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    } else {
        painter.text(
            egui::pos2(plot_rect.left() + 2.0, axis_y),
            egui::Align2::LEFT_CENTER,
            fmt_ts(&history[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        if plot_rect.width() >= 280.0 && n >= 3 {
            let mid = n / 2;
            painter.text(
                egui::pos2(screen_pts[mid].x, axis_y),
                egui::Align2::CENTER_CENTER,
                fmt_ts(&history[mid]),
                PoeWealthApp::font_mono(10.0),
                TEXT_MUTED,
            );
        }
        painter.text(
            egui::pos2(plot_rect.right() - 2.0, axis_y),
            egui::Align2::RIGHT_CENTER,
            fmt_ts(&history[n - 1]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    }

    // Solidified uniform gold integral area under the curve (zero diagonal Gouraud creases or brightness bands)
    if screen_pts.len() >= 2 {
        let base_y = plot_rect.bottom() - 1.0;
        paint_uniform_integral_area(&painter, &screen_pts, base_y, ACCENT_GOLD, 30);

        // Crisp polyline connecting all snapshots
        painter.add(egui::Shape::line(
            screen_pts.clone(),
            Stroke::new(2.0_f32, ACCENT_GOLD),
        ));
    } else if screen_pts.len() == 1 {
        let p = screen_pts[0];
        painter.line_segment(
            [
                egui::pos2(plot_rect.left() + 2.0, p.y),
                egui::pos2(plot_rect.right() - 2.0, p.y),
            ],
            Stroke::new(1.2_f32, ACCENT_GOLD_DIM),
        );
    }

    const DOT_HIT_RADIUS: f32 = 8.0;
    let find_direct_dot = |pos: egui::Pos2| -> Option<usize> {
        if !outer.contains(pos) {
            return None;
        }
        screen_pts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let d = p.distance(pos);
                (d <= DOT_HIT_RADIUS).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };

    let direct_hover_dot = resp.hover_pos().and_then(find_direct_dot);
    if direct_hover_dot.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked_dot = if resp.clicked() {
        resp.interact_pointer_pos()
            .or_else(|| resp.hover_pos())
            .and_then(find_direct_dot)
    } else {
        None
    };

    // Determine magnetic snapped anchor dot when pointer hovers the chart (preferring direct 2D dot hit)
    let snapped_idx = direct_hover_dot.or_else(|| {
        resp.hover_pos().and_then(|hover| {
            if !outer.contains(hover) {
                return None;
            }
            screen_pts
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (a.x - hover.x).abs().total_cmp(&(b.x - hover.x).abs()))
                .map(|(i, _)| i)
        })
    });

    // Draw visible anchor dots on every snapshot without wide dark halos cutting into the integral fill
    let dot_r = if n > 40 { 2.3_f32 } else { 3.1_f32 };
    for (idx, &p) in screen_pts.iter().enumerate() {
        if snapped_idx == Some(idx) {
            continue;
        }
        painter.circle_filled(p, dot_r, ACCENT_GOLD);
        painter.circle_stroke(p, dot_r + 0.45, Stroke::new(0.9_f32, BG_CARD_ALT));
    }

    // Highlight snapped anchor dot + clean floating snapshot card (no raw cursor coordinates)
    if let Some(idx) = snapped_idx {
        let p = screen_pts[idx];
        let pt = &history[idx];
        let val = values[idx];
        let is_direct_dot = direct_hover_dot == Some(idx);

        // Vertical guide locked cleanly to the snapped anchor dot
        painter.line_segment(
            [
                egui::pos2(p.x, plot_rect.top() + 2.0),
                egui::pos2(p.x, plot_rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );

        // Glowing snapped anchor ring (crisp outer gold ring when directly hovering the dot itself)
        painter.circle_filled(
            p,
            if is_direct_dot { 8.8 } else { 8.0 },
            Color32::from_rgba_unmultiplied(212, 169, 91, if is_direct_dot { 80 } else { 55 }),
        );
        if is_direct_dot {
            painter.circle_stroke(p, 7.2, Stroke::new(1.2_f32, ACCENT_GOLD));
        }
        painter.circle_filled(p, 4.6, ACCENT_GOLD);
        painter.circle_filled(p, 1.8, TEXT_PRIMARY);

        // Build clean snapshot readout
        let local_t = pt.timestamp.with_timezone(&Local);
        let ts_str = local_t.format("%b %d, %H:%M").to_string();
        let div_v = pt.total_chaos / pt.divine_chaos.max(20.0);
        let val_line = format!("{div_v:.2} div  |  {:.0} c", pt.total_chaos);
        let split_line = if is_direct_dot {
            format!("{} stacks · Click dot to open", pt.item_count)
        } else {
            format!("{} valued stacks", pt.item_count)
        };

        let (delta_str, delta_col) = if idx > 0 {
            let d = val - values[idx - 1];
            if d.abs() >= 0.05 {
                let sfx = if use_div { "d" } else { "c" };
                let col = if d > 0.0 { ACCENT_GREEN } else { ACCENT_RED };
                let sign = if d > 0.0 { "+" } else { "" };
                (format!("{sign}{d:.1}{sfx}"), col)
            } else {
                ("0.0".to_string(), TEXT_MUTED)
            }
        } else {
            (String::new(), TEXT_MUTED)
        };

        let tip_w = 196.0_f32;
        let tip_h = 56.0_f32;
        let mut tip_x = p.x + 12.0;
        if tip_x + tip_w > plot_rect.right() - 4.0 {
            tip_x = (p.x - 12.0 - tip_w).max(plot_rect.left() + 4.0);
        }
        let tip_y = (p.y - tip_h * 0.5).clamp(
            plot_rect.top() + 4.0,
            (plot_rect.bottom() - tip_h - 4.0).max(plot_rect.top() + 4.0),
        );
        let tip_rect = egui::Rect::from_min_size(egui::pos2(tip_x, tip_y), Vec2::new(tip_w, tip_h));

        painter.rect_filled(tip_rect, CornerRadius::same(3), BG_CANVAS);
        painter.rect_stroke(
            tip_rect,
            CornerRadius::same(3),
            Stroke::new(
                1.0_f32,
                if is_direct_dot {
                    ACCENT_GOLD
                } else {
                    ACCENT_GOLD_DIM
                },
            ),
            egui::StrokeKind::Inside,
        );

        painter.text(
            egui::pos2(tip_rect.min.x + 9.0, tip_rect.min.y + 13.0),
            egui::Align2::LEFT_CENTER,
            ts_str,
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        if !delta_str.is_empty() {
            painter.text(
                egui::pos2(tip_rect.max.x - 9.0, tip_rect.min.y + 13.0),
                egui::Align2::RIGHT_CENTER,
                delta_str,
                PoeWealthApp::font_mono_bold(10.0),
                delta_col,
            );
        }
        painter.text(
            egui::pos2(tip_rect.min.x + 9.0, tip_rect.min.y + 29.0),
            egui::Align2::LEFT_CENTER,
            val_line,
            PoeWealthApp::font_mono_bold(11.5),
            ACCENT_GOLD,
        );
        painter.text(
            egui::pos2(tip_rect.min.x + 9.0, tip_rect.min.y + 44.0),
            egui::Align2::LEFT_CENTER,
            split_line,
            PoeWealthApp::font_mono(10.0),
            if is_direct_dot {
                ACCENT_GOLD
            } else {
                TEXT_SECONDARY
            },
        );
    }

    clicked_dot
}

/// Case-insensitive substring check (`needle_lower` must already be lowercased):
/// zero-allocation fast path when both strings are ASCII, full Unicode folding otherwise.
fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let n = needle_lower.as_bytes();
        let h = haystack.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        h.windows(n.len())
            .any(|w| w.iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

fn format_price_change_pair(
    item_name: &str,
    prev_chaos: f64,
    curr_chaos: f64,
    divine_chaos: f64,
) -> String {
    let div = divine_chaos.max(20.0);
    let max_c = prev_chaos.abs().max(curr_chaos.abs());
    let is_divine_orb = item_name.eq_ignore_ascii_case("Divine Orb");
    if !is_divine_orb && max_c >= div * 0.95 {
        let p_d = prev_chaos / div;
        let c_d = curr_chaos / div;
        let (ps, cs) = if p_d.abs().max(c_d.abs()) >= 100.0 {
            let a = format!("{p_d:.1} div");
            let b = format!("{c_d:.1} div");
            if a != b {
                (a, b)
            } else {
                (format!("{p_d:.2} div"), format!("{c_d:.2} div"))
            }
        } else {
            (format!("{p_d:.2} div"), format!("{c_d:.2} div"))
        };
        if ps != cs {
            return format!("{ps} -> {cs}");
        }
    }
    let both_near_int = (prev_chaos - prev_chaos.round()).abs() < 0.05
        && (curr_chaos - curr_chaos.round()).abs() < 0.05;
    if max_c >= 20.0 && both_near_int && prev_chaos.round() != curr_chaos.round() {
        return format!("{prev_chaos:.0}c -> {curr_chaos:.0}c");
    }
    let p1 = format!("{prev_chaos:.1}c");
    let c1 = format!("{curr_chaos:.1}c");
    if p1 != c1 {
        format!("{p1} -> {c1}")
    } else {
        format!("{prev_chaos:.2}c -> {curr_chaos:.2}c")
    }
}

fn format_signed_chaos_or_div(chaos: f64, divine_chaos: f64) -> String {
    if chaos > 0.05 {
        format!("+{}", format_chaos_or_div(chaos, divine_chaos))
    } else if chaos < -0.05 {
        format!("-{}", format_chaos_or_div(-chaos, divine_chaos))
    } else {
        "0.0c".to_string()
    }
}

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct SearchInputOutput {
    outer_rect: egui::Rect,
    changed: bool,
    has_focus: bool,
    backspace_rect: egui::Rect,
    clear_rect: egui::Rect,
}

/// Crisp vector backspace icon (tapered left-pointing silhouette with a delicate inner `x`).
fn paint_backspace_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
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
fn paint_clear_x_icon(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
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
fn render_search_input_with_actions(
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

                    let (bs_r, bs_clicked, bs_hov) = paint_action_btn(
                        ui,
                        "backspace",
                        has_text,
                        ACCENT_GOLD,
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
    let border_col = if has_focus {
        ACCENT_GOLD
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
/// golden filled bell + sound arcs when armed; muted outline bell + mute slash when off.
fn paint_bell_button(painter: &egui::Painter, rect: egui::Rect, active: bool, hovered: bool) {
    let bg = if active {
        Color32::from_rgba_unmultiplied(212, 169, 91, 28)
    } else if hovered {
        BG_HOVER
    } else {
        BG_CARD_ALT
    };
    let border = if active {
        ACCENT_GOLD_DIM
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
        ACCENT_GOLD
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
            Stroke::new(1.2_f32, ACCENT_GOLD),
        );
        painter.line_segment(
            [
                egui::pos2(c.x + 6.6, c.y - 2.4),
                egui::pos2(c.x + 6.6, c.y + 0.8),
            ],
            Stroke::new(1.2_f32, ACCENT_GOLD),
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

pub(super) fn tooltip_span_color(style: crate::poe_api::TooltipSpanStyle) -> Color32 {
    use crate::poe_api::TooltipSpanStyle;
    match style {
        TooltipSpanStyle::Label => Color32::from_rgb(138, 138, 146),
        TooltipSpanStyle::Default => Color32::WHITE,
        TooltipSpanStyle::Augmented => Color32::from_rgb(136, 136, 255),
        TooltipSpanStyle::Unmet => Color32::from_rgb(210, 48, 48),
        TooltipSpanStyle::Fire => Color32::from_rgb(210, 68, 52),
        TooltipSpanStyle::Cold => Color32::from_rgb(84, 152, 224),
        TooltipSpanStyle::Lightning => Color32::from_rgb(255, 215, 0),
        TooltipSpanStyle::Chaos => Color32::from_rgb(208, 32, 144),
    }
}

pub(super) fn styled_tooltip_layout_job(
    spans: &[crate::poe_api::TooltipSpan],
    font: FontId,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..Default::default()
    };
    for sp in spans {
        job.append(
            &sp.text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: tooltip_span_color(sp.style),
                ..Default::default()
            },
        );
    }
    job
}

/// Removes any legacy `"Item Level: ..."` line from a styled properties list so Item Level
/// always renders cleanly below the horizontal separator right alongside Requirements.
pub(super) fn extract_ilvl_from_styled_props(
    lines: &mut Vec<crate::poe_api::StyledTooltipLine>,
) -> Option<crate::poe_api::StyledTooltipLine> {
    let idx = lines.iter().position(|line| {
        crate::poe_api::styled_line_to_plain(line)
            .to_ascii_lowercase()
            .starts_with("item level:")
    })?;
    Some(lines.remove(idx))
}

fn poe_markup_tag_color(tag: &str) -> Option<Color32> {
    match tag.trim().to_ascii_lowercase().as_str() {
        "uniqueitem" | "unique" => Some(Color32::from_rgb(199, 114, 52)),
        "currencyitem" | "currency" => Some(Color32::from_rgb(196, 176, 132)),
        "gemitem" | "gem" => Some(Color32::from_rgb(36, 178, 168)),
        "rareitem" | "rare" => Some(Color32::from_rgb(235, 224, 118)),
        "magicitem" | "magic" | "augmented" => Some(Color32::from_rgb(136, 136, 255)),
        "whiteitem" | "normal" => Some(Color32::from_rgb(218, 220, 228)),
        "divination" => Some(Color32::from_rgb(102, 188, 224)),
        "corrupted" => Some(Color32::from_rgb(210, 48, 48)),
        "default" => Some(Color32::from_rgb(148, 148, 156)),
        "enchanted" | "crafted" => Some(Color32::from_rgb(184, 218, 242)),
        _ => None,
    }
}

/// Parses GGG rich-text markup (`<currencyitem>{2x Divine Orb}`, `<default>{Item Level:} <normal>{100}`)
/// into colored `LayoutJob` spans for authentic in-game Divination Card rewards.
fn append_poe_markup_line(
    job: &mut egui::text::LayoutJob,
    raw: &str,
    font: &FontId,
    default_col: Color32,
) {
    let mut color_stack = vec![default_col];
    let mut pending_tag_col: Option<Color32> = None;
    let mut buf = String::new();
    let flush = |job: &mut egui::text::LayoutJob, buf: &mut String, col: Color32| {
        if !buf.is_empty() {
            job.append(
                buf,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: col,
                    ..Default::default()
                },
            );
            buf.clear();
        }
    };

    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for nc in chars.by_ref() {
                if nc == '>' {
                    break;
                }
                tag.push(nc);
            }
            if let Some(col) = poe_markup_tag_color(&tag) {
                pending_tag_col = Some(col);
            }
        } else if c == '{' {
            let cur = *color_stack.last().unwrap_or(&default_col);
            flush(job, &mut buf, cur);
            color_stack.push(pending_tag_col.take().unwrap_or(cur));
        } else if c == '}' {
            let cur = *color_stack.last().unwrap_or(&default_col);
            flush(job, &mut buf, cur);
            if color_stack.len() > 1 {
                color_stack.pop();
            }
        } else if c != '\r' {
            buf.push(c);
        }
    }
    let cur = *color_stack.last().unwrap_or(&default_col);
    flush(job, &mut buf, cur);
}

fn infer_div_card_line_color(line: &str) -> Color32 {
    let l = line.trim().to_ascii_lowercase();
    if l == "corrupted" || l.contains("corrupted") {
        Color32::from_rgb(210, 48, 48)
    } else if l.starts_with("item level:") || l.starts_with("quality:") {
        Color32::from_rgb(156, 156, 166)
    } else if l.starts_with("level ") || l.contains("support") || l.contains("skill gem") {
        Color32::from_rgb(36, 178, 168)
    } else if [
        "orb",
        "mirror",
        "shard",
        "scroll",
        "essence",
        "fossil",
        "scarab",
        "oil",
        "catalyst",
        "tattoo",
        "omen",
        "sextant",
        "coin",
        "splinter",
        "resonator",
    ]
    .iter()
    .any(|kw| l.contains(kw))
    {
        Color32::from_rgb(196, 176, 132)
    } else {
        Color32::from_rgb(199, 114, 52)
    }
}

fn divination_card_art_url(row: &PricedItemRow) -> Option<String> {
    if row.effective_item_class() != 6 {
        return None;
    }
    if !row.tooltip.card_art.is_empty() {
        return Some(row.tooltip.card_art.clone());
    }
    let pascal: String = row
        .name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), cs.as_str()),
                None => String::new(),
            }
        })
        .collect();
    if pascal.is_empty() {
        None
    } else {
        Some(format!(
            "https://web.poecdn.com/image/divination-card/{pascal}.png"
        ))
    }
}

fn poe_rarity_palette(item_class: u8) -> (Color32, Color32, Color32) {
    match item_class {
        // Normal / Map / Invitation / Flask (crisp PoE white)
        0 => (
            Color32::from_rgb(208, 210, 218),
            Color32::from_rgb(104, 108, 120),
            Color32::from_rgb(26, 28, 34),
        ),
        // Magic (PoE sapphire blue)
        1 => (
            Color32::from_rgb(136, 136, 255),
            Color32::from_rgb(64, 78, 152),
            Color32::from_rgb(15, 20, 42),
        ),
        // Rare / Valdo Map / Cluster Jewel / Beast (PoE golden yellow)
        2 => (
            Color32::from_rgb(235, 224, 118),
            Color32::from_rgb(132, 118, 48),
            Color32::from_rgb(38, 34, 15),
        ),
        // Unique / Relic / Foil / Foulborn Unique (warm authentic PoE bronze/orange)
        3 | 9 | 10 => (
            Color32::from_rgb(199, 114, 52),
            Color32::from_rgb(122, 68, 30),
            Color32::from_rgb(36, 20, 11),
        ),
        // Skill Gem (PoE teal)
        4 => (
            Color32::from_rgb(36, 178, 168),
            Color32::from_rgb(28, 102, 98),
            Color32::from_rgb(12, 32, 34),
        ),
        // Divination Card (PoE pale blue)
        6 => (
            Color32::from_rgb(102, 188, 224),
            Color32::from_rgb(56, 108, 138),
            Color32::from_rgb(16, 28, 38),
        ),
        // Viscera (Covens of Umbra crimson-sanguine)
        15 => (
            Color32::from_rgb(228, 134, 142),
            Color32::from_rgb(148, 62, 74),
            Color32::from_rgb(38, 14, 20),
        ),
        // Currency / Fragment / Stackable (PoE antique currency gold)
        _ => (
            Color32::from_rgb(206, 184, 134),
            Color32::from_rgb(112, 96, 62),
            Color32::from_rgb(30, 26, 18),
        ),
    }
}

/// First-frame estimate of a PoE tooltip's vertical height before `ScrollArea` measures exact pixels.
fn estimate_tooltip_natural_height(goal: &TrackedGoal) -> f32 {
    let has_sub = !goal.base_type.is_empty() && !goal.base_type.eq_ignore_ascii_case(&goal.name)
        || !goal.variant.is_empty();
    let header_h = if has_sub { 54.0 } else { 36.0 };
    let icon_h = if goal.icon.is_empty() { 0.0 } else { 44.0 };
    let meta_lines = goal.properties.len()
        + usize::from(
            !goal.variant.is_empty() && !goal.variant.eq_ignore_ascii_case(&goal.base_type),
        )
        + usize::from(goal.level_required.is_some());
    let mod_lines = goal.implicit_mods.len() + goal.explicit_mods.len();
    let extra_lines = usize::from(!goal.flavour_text.is_empty()) * 2
        + usize::from(!goal.description.is_empty()) * 3;
    let sections = usize::from(meta_lines > 0)
        + usize::from(!goal.implicit_mods.is_empty())
        + usize::from(!goal.explicit_mods.is_empty())
        + usize::from(!goal.flavour_text.is_empty())
        + usize::from(!goal.description.is_empty());
    let seps = sections.saturating_sub(1) as f32 * 18.0;
    header_h + 18.0 + icon_h + (meta_lines + mod_lines + extra_lines) as f32 * 18.5 + seps
}

/// Renders a crisp 7-day trend mini-chart box inside the `GOAL TRACKING` card
/// using Catmull-Rom curve smoothing, subtle translucent area fill, 0% reference hairline,
/// and interactive hover readout.
fn render_goal_7d_mini_chart(
    ui: &mut egui::Ui,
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
                        RichText::new("7-DAY PRICE TREND")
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
                &curve,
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
                            "Today".to_string()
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

fn render_goal_price_chart(
    ui: &mut egui::Ui,
    history: &[GoalHistoryPoint],
    div_rate: f64,
    use_div: bool,
    chart_h: f32,
) {
    let w = ui.available_width().max(160.0);
    let h = chart_h.max(80.0);
    let (outer, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    let painter = ui.painter_at(outer);

    let left_pad = 54.0;
    let right_pad = 10.0;
    let top_pad = 10.0;
    let bottom_pad = 22.0;
    let plot_rect = egui::Rect::from_min_max(
        egui::pos2(outer.min.x + left_pad, outer.min.y + top_pad),
        egui::pos2(
            (outer.max.x - right_pad).max(outer.min.x + left_pad + 40.0),
            (outer.max.y - bottom_pad).max(outer.min.y + top_pad + 40.0),
        ),
    );

    painter.rect_filled(plot_rect, CornerRadius::same(4), BG_CARD_ALT);
    painter.rect_stroke(
        plot_rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        egui::StrokeKind::Inside,
    );

    let values: Vec<f64> = history
        .iter()
        .map(|pt| {
            if use_div {
                pt.chaos_value / div_rate.max(20.0)
            } else {
                pt.chaos_value
            }
        })
        .collect();

    let mut min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
    let mut max_v = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = max_v - min_v;
    if span < 0.05 {
        let pad = (max_v.abs() * 0.12).max(1.0);
        min_v = (min_v - pad).max(0.0);
        max_v += pad;
    } else {
        let pad = span * 0.14;
        min_v = (min_v - pad).max(0.0);
        max_v += pad;
    }
    let y_span = (max_v - min_v).max(0.1);

    let unit_sfx = if use_div { "d" } else { "c" };
    let ticks = 3usize;
    for i in 0..=ticks {
        let frac = i as f32 / ticks as f32;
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
        let val = min_v + y_span * frac as f64;
        let label = if use_div {
            if val >= 100.0 {
                format!("{val:.0}{unit_sfx}")
            } else {
                format!("{val:.1}{unit_sfx}")
            }
        } else if val >= 1000.0 {
            format!("{:.1}k{unit_sfx}", val / 1000.0)
        } else {
            format!("{val:.0}{unit_sfx}")
        };
        painter.text(
            egui::pos2(plot_rect.left() - 6.0, y),
            egui::Align2::RIGHT_CENTER,
            label,
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    }

    let n = history.len();
    let x_inset = 7.0_f32;
    let x_left = plot_rect.left() + x_inset;
    let x_right = (plot_rect.right() - x_inset).max(x_left + 1.0);
    let t_first = history[0].timestamp.timestamp_millis() as f64;
    let t_last = history[n - 1].timestamp.timestamp_millis() as f64;
    let t_span = (t_last - t_first).max(0.0);

    let screen_pts: Vec<egui::Pos2> = history
        .iter()
        .enumerate()
        .map(|(idx, pt)| {
            let x_frac = if n == 1 {
                0.5
            } else if t_span > 0.0 {
                ((pt.timestamp.timestamp_millis() as f64 - t_first) / t_span) as f32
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

    let fmt_day = |pt: &GoalHistoryPoint| -> String {
        pt.timestamp
            .with_timezone(&Local)
            .format("%b %d")
            .to_string()
    };
    let axis_y = plot_rect.bottom() + 12.0;
    if n == 1 {
        painter.text(
            egui::pos2(screen_pts[0].x, axis_y),
            egui::Align2::CENTER_CENTER,
            fmt_day(&history[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    } else {
        painter.text(
            egui::pos2(plot_rect.left() + 2.0, axis_y),
            egui::Align2::LEFT_CENTER,
            fmt_day(&history[0]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        if plot_rect.width() >= 220.0 && n >= 3 {
            let mid = n / 2;
            painter.text(
                egui::pos2(screen_pts[mid].x, axis_y),
                egui::Align2::CENTER_CENTER,
                fmt_day(&history[mid]),
                PoeWealthApp::font_mono(10.0),
                TEXT_MUTED,
            );
        }
        painter.text(
            egui::pos2(plot_rect.right() - 2.0, axis_y),
            egui::Align2::RIGHT_CENTER,
            fmt_day(&history[n - 1]),
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
    }

    if screen_pts.len() >= 2 {
        let base_y = plot_rect.bottom() - 1.0;
        paint_uniform_integral_area(&painter, &screen_pts, base_y, ACCENT_GREEN, 30);
        painter.add(egui::Shape::line(
            screen_pts.clone(),
            Stroke::new(2.0_f32, ACCENT_GREEN),
        ));
    }

    // Magnetic anchor-dot snapping (no raw cursor coordinates)
    let snapped_idx = resp.hover_pos().and_then(|hover| {
        if !outer.contains(hover) {
            return None;
        }
        screen_pts
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a.x - hover.x).abs().total_cmp(&(b.x - hover.x).abs()))
            .map(|(i, _)| i)
    });

    let dot_r = if n > 45 { 2.0_f32 } else { 3.0_f32 };
    for (idx, &p) in screen_pts.iter().enumerate() {
        if snapped_idx == Some(idx) {
            continue;
        }
        painter.circle_filled(p, dot_r, ACCENT_GREEN);
        painter.circle_stroke(p, dot_r + 0.45, Stroke::new(0.9_f32, BG_CARD_ALT));
    }

    if let Some(idx) = snapped_idx {
        let p = screen_pts[idx];
        let pt = &history[idx];
        painter.line_segment(
            [
                egui::pos2(p.x, plot_rect.top() + 2.0),
                egui::pos2(p.x, plot_rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, BORDER_STRONG),
        );
        painter.circle_filled(p, 7.5, Color32::from_rgba_unmultiplied(78, 184, 137, 55));
        painter.circle_filled(p, 4.2, ACCENT_GREEN);
        painter.circle_filled(p, 1.6, TEXT_PRIMARY);

        let date_s = pt
            .timestamp
            .with_timezone(&Local)
            .format("%b %d, %Y")
            .to_string();
        let val_s = format!(
            "{}  |  {:.0} c",
            format_chaos_or_div(pt.chaos_value, div_rate),
            pt.chaos_value
        );

        let tip_w = 176.0_f32;
        let tip_h = 44.0_f32;
        let mut tip_x = p.x + 10.0;
        if tip_x + tip_w > plot_rect.right() - 4.0 {
            tip_x = (p.x - 10.0 - tip_w).max(plot_rect.left() + 4.0);
        }
        let tip_y = (p.y - tip_h * 0.5).clamp(
            plot_rect.top() + 4.0,
            (plot_rect.bottom() - tip_h - 4.0).max(plot_rect.top() + 4.0),
        );
        let tip_rect = egui::Rect::from_min_size(egui::pos2(tip_x, tip_y), Vec2::new(tip_w, tip_h));
        painter.rect_filled(tip_rect, CornerRadius::same(3), BG_CANVAS);
        painter.rect_stroke(
            tip_rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, ACCENT_GOLD_DIM),
            egui::StrokeKind::Inside,
        );
        painter.text(
            egui::pos2(tip_rect.min.x + 8.0, tip_rect.min.y + 13.0),
            egui::Align2::LEFT_CENTER,
            date_s,
            PoeWealthApp::font_mono(10.0),
            TEXT_MUTED,
        );
        painter.text(
            egui::pos2(tip_rect.min.x + 8.0, tip_rect.min.y + 29.0),
            egui::Align2::LEFT_CENTER,
            val_s,
            PoeWealthApp::font_mono_bold(11.0),
            ACCENT_GOLD,
        );
    }
}

#[derive(Debug, Clone, Copy)]
struct BuildApproxCardInfo {
    total_chaos: f64,
    div_rate: f64,
    priced: usize,
    total: usize,
    gear_chaos: f64,
    gear_priced: usize,
    gear_total: usize,
    gems_chaos: f64,
    gems_priced: usize,
    gems_total: usize,
}

fn render_net_worth_kpi_card(
    ui: &mut egui::Ui,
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
            let breakdown_lines = if b.gems_total > 0 {
                format!(
                    "Equipped Gear: ~{} ({}/{} priced)\nEquipped Gems: ~{} ({}/{} priced)\n",
                    format_chaos_or_div(b.gear_chaos, dr),
                    b.gear_priced,
                    b.gear_total,
                    format_chaos_or_div(b.gems_chaos, dr),
                    b.gems_priced,
                    b.gems_total,
                )
            } else {
                String::new()
            };
            let tip = format!(
                "Approximate equipped build value ({}/{} items priced from saved Trade checks, poe.ninja & Paid costs)\n\
                 {breakdown_lines}\
                 Total Estimate: ~{hi_div:.1} div ({:.0}c)\n\
                 Conservative resale range (-15% to 0%): {:.0}-{:.0} div\n\
                 Tracked separately so equipped gear & gems never inflate liquid Stash Net Worth.",
                b.priced, b.total, mid_c, lo_div, hi_div
            );
            (approx_str, range_txt, tip)
        });

        // Row 1 (`16px`): identical font, size, Y position, and color on both sides
        let (r1, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        let hdr_font = PoeWealthApp::font_semibold(10.0);
        if build_info.is_some() {
            let right_hdr_w = p
                .layout_no_wrap(
                    "BUILD PRICE APPROX".to_string(),
                    hdr_font.clone(),
                    TEXT_MUTED,
                )
                .size()
                .x
                .ceil();
            let left_hdr_w = (inner_w - right_hdr_w - col_gap).max(52.0);
            p.with_clip_rect(egui::Rect::from_min_size(
                r1.min,
                Vec2::new(left_hdr_w, 16.0),
            ))
            .text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                "NET WORTH",
                hdr_font.clone(),
                TEXT_MUTED,
            );
            let r1_right = egui::Rect::from_min_max(
                egui::pos2(
                    (r1.right() - right_hdr_w - 2.0).max(r1.left() + left_hdr_w),
                    r1.top(),
                ),
                r1.max,
            );
            p.with_clip_rect(r1_right).text(
                egui::pos2(r1.right(), r1.center().y),
                egui::Align2::RIGHT_CENTER,
                "BUILD PRICE APPROX",
                hdr_font,
                TEXT_MUTED,
            );
        } else {
            p.with_clip_rect(r1).text(
                egui::pos2(r1.left(), r1.center().y),
                egui::Align2::LEFT_CENTER,
                "NET WORTH",
                hdr_font,
                TEXT_MUTED,
            );
        }

        ui.add_space(8.0);

        // Row 2 (`28px`): identical font, size, Y position, and ACCENT_GOLD color on both sides.
        // Scales both numbers down symmetrically together ONLY when both wouldn't fit at 21px.
        let (r2, _) = ui.allocate_exact_size(Vec2::new(inner_w, 28.0), egui::Sense::hover());
        let p = ui.painter();
        let mut hover_right_w = 0.0_f32;
        if let Some((approx_str, _, _)) = &build_info {
            let mut val_font_sz = 21.0_f32;
            let mut right_val_w = 0.0_f32;
            for &sz in &[21.0_f32, 19.0, 17.5, 16.0, 14.5, 13.0] {
                let f = PoeWealthApp::font_mono_bold(sz);
                let lw = p
                    .layout_no_wrap(value.to_string(), f.clone(), ACCENT_GOLD)
                    .size()
                    .x;
                let rw = p
                    .layout_no_wrap(approx_str.clone(), f, ACCENT_GOLD)
                    .size()
                    .x;
                val_font_sz = sz;
                right_val_w = rw.ceil();
                if lw + rw + col_gap <= inner_w {
                    break;
                }
            }
            let val_font = PoeWealthApp::font_mono_bold(val_font_sz);
            let right_w = right_val_w.min((inner_w * 0.50).floor());
            let left_w = (inner_w - right_w - col_gap).max(60.0);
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
                egui::pos2(
                    (r2.right() - right_w - 2.0).max(r2.left() + left_w),
                    r2.top(),
                ),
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
            p.with_clip_rect(r2).text(
                egui::pos2(r2.left(), r2.center().y),
                egui::Align2::LEFT_CENTER,
                value,
                PoeWealthApp::font_mono_bold(21.0),
                ACCENT_GOLD,
            );
        }

        ui.add_space(6.0);

        // Row 3 (`16px`): identical font, size, Y position, and TEXT_SECONDARY color on both sides.
        let (r3, _) = ui.allocate_exact_size(Vec2::new(inner_w, 16.0), egui::Sense::hover());
        let p = ui.painter();
        if let Some((_, range_txt, tip)) = &build_info {
            let mut left_sub = sub.to_string();
            let mut sub_font_sz = 11.0_f32;
            let mut right_sub_w = 0.0_f32;
            let mut fits = false;
            for &sz in &[11.0_f32, 10.5, 10.0] {
                let f = FontId::proportional(sz);
                let lw = p
                    .layout_no_wrap(left_sub.clone(), f.clone(), TEXT_SECONDARY)
                    .size()
                    .x;
                let rw = p
                    .layout_no_wrap(range_txt.clone(), f, TEXT_SECONDARY)
                    .size()
                    .x;
                sub_font_sz = sz;
                right_sub_w = rw.ceil();
                if lw + rw + col_gap <= inner_w {
                    fits = true;
                    break;
                }
            }
            if !fits {
                left_sub = sub.replace(" valued stacks", " stacks");
                for &sz in &[11.0_f32, 10.5, 10.0, 9.5] {
                    let f = FontId::proportional(sz);
                    let lw = p
                        .layout_no_wrap(left_sub.clone(), f.clone(), TEXT_SECONDARY)
                        .size()
                        .x;
                    let rw = p
                        .layout_no_wrap(range_txt.clone(), f, TEXT_SECONDARY)
                        .size()
                        .x;
                    sub_font_sz = sz;
                    right_sub_w = rw.ceil();
                    if lw + rw + col_gap <= inner_w {
                        break;
                    }
                }
            }
            let sub_font = FontId::proportional(sub_font_sz);
            let right_w = right_sub_w.min((inner_w * 0.50).floor());
            let left_w = (inner_w - right_w - col_gap).max(60.0);
            hover_right_w = hover_right_w.max(right_w).max(118.0);
            p.with_clip_rect(egui::Rect::from_min_size(r3.min, Vec2::new(left_w, 16.0)))
                .text(
                    egui::pos2(r3.left(), r3.center().y),
                    egui::Align2::LEFT_CENTER,
                    left_sub,
                    sub_font.clone(),
                    TEXT_SECONDARY,
                );
            let r3_right = egui::Rect::from_min_max(
                egui::pos2(
                    (r3.right() - right_w - 2.0).max(r3.left() + left_w),
                    r3.top(),
                ),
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
            p.with_clip_rect(r3).text(
                egui::pos2(r3.left(), r3.center().y),
                egui::Align2::LEFT_CENTER,
                sub,
                FontId::proportional(11.0),
                TEXT_SECONDARY,
            );
        }
    });
}

fn render_kpi_card(
    ui: &mut egui::Ui,
    width: f32,
    eyebrow: &str,
    value: &str,
    value_color: Color32,
    sub: &str,
) {
    render_kpi_card_ext(ui, width, eyebrow, None, value, value_color, sub, None);
}

#[allow(clippy::too_many_arguments)]
/// Renders the structured currency-shift scorecard inside an `FX` hover popup using real
/// `Divine Orb` and `Chaos Orb` icons and a 2-line summary.
fn render_fx_watchdog_tooltip(
    icons: &mut IconCache,
    ui: &mut egui::Ui,
    state: &TrackerState,
    wd: &crate::tracker::SnapshotWatchdogNotice,
) {
    ui.style_mut().visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD_DIM);
    let card_w = 322.0_f32;
    ui.set_min_width(card_w);
    ui.set_max_width(card_w);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("CURRENCY SHIFT")
                .font(PoeWealthApp::font_semibold(10.0))
                .color(ACCENT_GOLD),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("Buying Power Breakdown")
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
                ui.label(
                    RichText::new(badge_txt)
                        .font(PoeWealthApp::font_mono_bold(11.0))
                        .color(badge_col),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(pair_txt)
                        .font(PoeWealthApp::font_mono(10.5))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    icons.paint_icon(ui, icon_url, 16.0);
                    ui.add_space(5.0);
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
        "1 Divine",
        format!("{:.1}c -> {:.1}c", wd.prev_divine_rate, wd.curr_divine_rate),
        format!("{:+.1}%", wd.divine_rate_pct),
        ACCENT_AMBER,
    );
    render_metric_row(
        &chaos_url,
        "Chaos Total",
        format!("{:.0}c -> {:.0}c", wd.prev_chaos, wd.curr_chaos),
        format!("{:+.0}c", wd.chaos_delta),
        if wd.chaos_delta >= 0.0 {
            ACCENT_GREEN
        } else {
            ACCENT_RED
        },
    );
    render_metric_row(
        &div_url,
        "Buying Power",
        format!("{:.1}d -> {:.1}d", wd.prev_total_div, wd.curr_total_div),
        format!("{:+.1} div", wd.real_div_delta),
        if wd.real_div_delta >= 0.0 {
            ACCENT_GREEN
        } else {
            ACCENT_RED
        },
    );

    ui.add_space(3.0);
    ui.separator();
    ui.add_space(2.0);
    ui.label(
        RichText::new(&wd.summary_lines[0])
            .font(FontId::proportional(11.0))
            .color(TEXT_PRIMARY),
    );
    ui.label(
        RichText::new(&wd.summary_lines[1])
            .font(FontId::proportional(11.0))
            .color(ACCENT_AMBER),
    );
}

#[allow(clippy::too_many_arguments)]
fn render_last_snapshot_kpi_card(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    state: &TrackerState,
    width: f32,
    header_right: Option<&str>,
    value: &str,
    value_color: Color32,
    sub: &str,
    sub_hover: Option<&str>,
    watchdog: Option<&crate::tracker::SnapshotWatchdogNotice>,
) {
    column_card(ui, width, 104.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner_w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 16.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new("LAST SNAPSHOT")
                        .font(PoeWealthApp::font_semibold(10.0))
                        .color(TEXT_MUTED),
                );
                if let Some(hr) = header_right {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(hr)
                                    .font(FontId::proportional(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                }
            },
        );
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let val_resp = ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .font(PoeWealthApp::font_mono_bold(21.0))
                            .color(value_color),
                    )
                    .truncate(),
                );
                if let Some(wd) = watchdog.filter(|w| w.is_sign_inversion) {
                    val_resp.on_hover_ui(|ui| {
                        render_fx_watchdog_tooltip(icons, ui, state, wd);
                    });
                    ui.add_space(6.0);
                    let fx_btn = egui::Button::new(
                        RichText::new("FX")
                            .font(PoeWealthApp::font_semibold(9.0))
                            .color(ACCENT_AMBER),
                    )
                    .fill(Color32::from_rgb(29, 24, 16))
                    .stroke(Stroke::new(1.0_f32, ACCENT_GOLD_DIM))
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(22.0, 17.0));
                    ui.add(fx_btn).on_hover_ui(|ui| {
                        render_fx_watchdog_tooltip(icons, ui, state, wd);
                    });
                }
            },
        );
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 16.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let resp = ui.add(
                    egui::Label::new(
                        RichText::new(sub)
                            .font(FontId::proportional(11.0))
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
                if let Some(wd) = watchdog.filter(|w| w.is_sign_inversion) {
                    resp.on_hover_ui(|ui| {
                        render_fx_watchdog_tooltip(icons, ui, state, wd);
                    });
                } else if let Some(tip) = sub_hover {
                    resp.on_hover_text(tip);
                }
            },
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn render_kpi_card_ext(
    ui: &mut egui::Ui,
    width: f32,
    eyebrow: &str,
    header_right: Option<&str>,
    value: &str,
    value_color: Color32,
    sub: &str,
    sub_hover: Option<&str>,
) {
    column_card(ui, width, 104.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner_w = ui.available_width();
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 16.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(eyebrow)
                        .font(PoeWealthApp::font_semibold(10.0))
                        .color(TEXT_MUTED),
                );
                if let Some(hr) = header_right {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(hr)
                                    .font(FontId::proportional(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .truncate(),
                        );
                    });
                }
            },
        );
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .font(PoeWealthApp::font_mono_bold(21.0))
                            .color(value_color),
                    )
                    .truncate(),
                );
            },
        );
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            Vec2::new(inner_w, 16.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let resp = ui.add(
                    egui::Label::new(
                        RichText::new(sub)
                            .font(FontId::proportional(11.0))
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
                if let Some(tip) = sub_hover {
                    resp.on_hover_text(tip);
                }
            },
        );
    });
}

/// Paints an obsidian folder-tab cap clipped flush at `shelf_y` and returns `(left, right, top)`.
#[allow(clippy::too_many_arguments)]
fn paint_folder_tab_cap(
    ui: &egui::Ui,
    label: &str,
    x: f32,
    w: f32,
    slot_top: f32,
    shelf_y: f32,
    active: bool,
    hovered: bool,
    is_dragged: bool,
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
        ACCENT_GOLD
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
        ACCENT_GOLD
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

/// Paints the split shelf hairline around an active folder tab plus its animated gold top lip.
/// Returns `true` while the lip animation is in flight so the caller can request a repaint.
#[allow(clippy::too_many_arguments)]
fn paint_folder_shelf_hairline_and_lip(
    p: &egui::Painter,
    left_edge: f32,
    right_edge: f32,
    shelf_y: f32,
    active_bounds: (f32, f32, f32),
    lip_from: Option<(f32, f32)>,
    anim_start: Instant,
    pin_live: bool,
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
        ACCENT_GOLD,
    );
    animating
}

fn subdivide_catmull_rom_curve(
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

fn paint_sparkline_fill_and_stroke(
    painter: &egui::Painter,
    curve: &[egui::Pos2],
    base_y: f32,
    stroke_col: Color32,
    top_alpha: u8,
    bot_alpha: u8,
    stroke_w: f32,
) {
    let fill_top =
        Color32::from_rgba_unmultiplied(stroke_col.r(), stroke_col.g(), stroke_col.b(), top_alpha);
    let fill_bot =
        Color32::from_rgba_unmultiplied(stroke_col.r(), stroke_col.g(), stroke_col.b(), bot_alpha);
    let mut mesh = egui::Mesh::default();
    for pair in curve.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, fill_top);
        mesh.colored_vertex(b, fill_top);
        mesh.colored_vertex(egui::pos2(b.x, base_y), fill_bot);
        mesh.colored_vertex(egui::pos2(a.x, base_y), fill_bot);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.add(egui::Shape::line(
        curve.to_vec(),
        Stroke::new(stroke_w, stroke_col),
    ));
}

/// Renders the 7-day verification mini-graph for the Suspicious Growth check-gate:
/// plots all 7 day slots (`D-6 .. Today`) alongside the local historic reference line,
/// highlighting untraded `null` days as hollow circles (`○`) and active trade days as a curve (`●`).
fn render_spike_verification_graph(
    ui: &mut egui::Ui,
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
                &curve,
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
        p.text(
            egui::pos2(meta_r.left(), meta_r.bottom() - 8.0),
            egui::Align2::LEFT_CENTER,
            format!("{}/7 days", spike.active_trade_days),
            PoeWealthApp::font_mono(10.0),
            days_col,
        );

        let hist_s = format_chaos_or_div(spike.historic_unit_chaos, div_rate);
        let spk_s = format_chaos_or_div(spike.spiked_unit_chaos, div_rate);
        box_resp.on_hover_text(format!(
            "7-Day poe.ninja Verification ({} of 7 days with recorded trades)\nHistoric floor: {hist_s} (dashed line)  •  Current poe.ninja: {spk_s}\nHollow circles mark days with zero trades; isolated 1-day spikes typically indicate Faustus wash-trades.",
            spike.active_trade_days
        ));
    });
}

/// Renders a smooth `poe.ninja`-style 7-day trend sparkline (Catmull-Rom curve + translucent
/// teal fill) right next to the crisp colored percentage change.
fn render_trend_7d(ui: &mut egui::Ui, sparkline: &[f32], pct: Option<f64>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;

        // Smooth mini sparkline (56x18px)
        let (rect, _) = ui.allocate_exact_size(Vec2::new(56.0, 18.0), egui::Sense::hover());
        if sparkline.len() >= 2 {
            let min_v = sparkline.iter().copied().fold(f32::INFINITY, f32::min);
            let max_v = sparkline.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let span = max_v - min_v;

            let raw_pts: Vec<egui::Pos2> = sparkline
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let xf = i as f32 / (sparkline.len() - 1) as f32;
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

            let curve = subdivide_catmull_rom_curve(
                &raw_pts,
                4,
                egui::Rect::from_min_max(
                    egui::pos2(rect.left(), rect.top() + 1.0),
                    egui::pos2(rect.right(), rect.bottom() - 1.0),
                ),
            );
            let painter = ui.painter_at(rect);
            paint_sparkline_fill_and_stroke(
                &painter,
                &curve,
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

fn format_relative_age(ts: chrono::DateTime<Utc>, now: chrono::DateTime<Utc>) -> String {
    let secs = now.signed_duration_since(ts).num_seconds().max(0);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        if m == 1 {
            "1 minute ago".to_string()
        } else {
            format!("{m} minutes ago")
        }
    } else if secs < 86_400 {
        let h = secs / 3600;
        if h == 1 {
            "1 hour ago".to_string()
        } else {
            format!("{h} hours ago")
        }
    } else {
        let d = secs / 86_400;
        if d == 1 {
            "1 day ago".to_string()
        } else {
            format!("{d} days ago")
        }
    }
}

fn category_color(cat: &str) -> Color32 {
    match cat {
        "Currency" => ACCENT_GOLD,
        "Delve" => Color32::from_rgb(92, 164, 214),
        "Unique" => Color32::from_rgb(199, 120, 64),
        "Fragment" | "Scarab" => Color32::from_rgb(156, 130, 214),
        "Div Card" => Color32::from_rgb(122, 178, 196),
        "Skill Gem" => Color32::from_rgb(76, 166, 158),
        "Viscera" => Color32::from_rgb(204, 102, 114),
        _ => Color32::from_rgb(112, 124, 146),
    }
}

fn install_crisp_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let load_font = |paths: &[std::path::PathBuf]| -> Option<FontData> {
        for p in paths {
            if let Ok(bytes) = std::fs::read(p) {
                return Some(FontData::from_owned(bytes));
            }
        }
        None
    };

    #[cfg(target_os = "windows")]
    let (reg_paths, italic_paths, semi_paths, mono_paths, mono_bold_paths) = {
        let win_fonts = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        (
            vec![win_fonts.join("segoeui.ttf"), win_fonts.join("arial.ttf")],
            vec![
                win_fonts.join("segoeuii.ttf"),
                win_fonts.join("ariali.ttf"),
            ],
            vec![
                win_fonts.join("seguisb.ttf"),
                win_fonts.join("segoeuib.ttf"),
                win_fonts.join("arialbd.ttf"),
            ],
            vec![
                win_fonts.join("consola.ttf"),
                win_fonts.join("CascadiaMono.ttf"),
                win_fonts.join("lucon.ttf"),
            ],
            vec![
                win_fonts.join("consolab.ttf"),
                win_fonts.join("consola.ttf"),
            ],
        )
    };

    #[cfg(not(target_os = "windows"))]
    let (reg_paths, italic_paths, semi_paths, mono_paths, mono_bold_paths) = (
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Regular.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Italic.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Italic.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Medium.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/google-noto/NotoSans-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/liberation/LiberationSans-Bold.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSansMono.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            ),
        ],
        vec![
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf"),
            std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"),
            std::path::PathBuf::from(
                "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
            ),
            std::path::PathBuf::from("/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf"),
        ],
    );

    if let Some(regular) = load_font(&reg_paths) {
        fonts.font_data.insert("ui_regular".into(), regular.into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui_regular".into());
    }

    let prop_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(semibold) = load_font(&semi_paths) {
        fonts
            .font_data
            .insert("ui_semibold".into(), semibold.into());
        let mut chain = vec!["ui_semibold".into()];
        chain.extend(prop_fallback.clone());
        fonts
            .families
            .insert(FontFamily::Name("SemiBold".into()), chain);
    } else {
        fonts
            .families
            .insert(FontFamily::Name("SemiBold".into()), prop_fallback.clone());
    }

    if let Some(italic) = load_font(&italic_paths) {
        fonts.font_data.insert("ui_italic".into(), italic.into());
        let mut chain = vec!["ui_italic".into(), "poe_fontin_italic".into()];
        chain.extend(prop_fallback);
        fonts
            .families
            .insert(FontFamily::Name("Italic".into()), chain);
    } else {
        let mut chain = vec!["poe_fontin_italic".into()];
        chain.extend(prop_fallback);
        fonts
            .families
            .insert(FontFamily::Name("Italic".into()), chain);
    }

    if let Some(mono) = load_font(&mono_paths) {
        fonts.font_data.insert("ui_mono".into(), mono.into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "ui_mono".into());
    }

    let mono_fallback = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    if let Some(mono_bold) = load_font(&mono_bold_paths) {
        fonts
            .font_data
            .insert("ui_mono_bold".into(), mono_bold.into());
        let mut chain = vec!["ui_mono_bold".into()];
        chain.extend(mono_fallback);
        fonts
            .families
            .insert(FontFamily::Name("MonoBold".into()), chain);
    } else {
        fonts
            .families
            .insert(FontFamily::Name("MonoBold".into()), mono_fallback);
    }

    // Bundle authentic in-game Path of Exile Fontin typefaces (embedded at compile time)
    fonts.font_data.insert(
        "poe_fontin_regular".into(),
        FontData::from_static(include_bytes!("../assets/fonts/Fontin-Regular-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_bold".into(),
        FontData::from_static(include_bytes!("../assets/fonts/Fontin-Bold-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_italic".into(),
        FontData::from_static(include_bytes!("../assets/fonts/Fontin-Italic-Hinted.ttf")).into(),
    );
    fonts.font_data.insert(
        "poe_fontin_smallcaps".into(),
        FontData::from_static(include_bytes!(
            "../assets/fonts/Fontin-SmallCaps-Hinted.ttf"
        ))
        .into(),
    );
    fonts.families.insert(
        FontFamily::Name("PoeRegular".into()),
        vec!["poe_fontin_regular".into(), "ui_regular".into()],
    );
    fonts.families.insert(
        FontFamily::Name("PoeBold".into()),
        vec![
            "poe_fontin_bold".into(),
            "poe_fontin_regular".into(),
            "ui_regular".into(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name("PoeItalic".into()),
        vec![
            "poe_fontin_italic".into(),
            "poe_fontin_regular".into(),
            "ui_regular".into(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name("PoeSmallCaps".into()),
        vec![
            "poe_fontin_smallcaps".into(),
            "poe_fontin_bold".into(),
            "poe_fontin_regular".into(),
            "ui_regular".into(),
        ],
    );

    ctx.set_fonts(fonts);
}

fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_CARD_ALT;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.selection.bg_fill = ACCENT_GOLD_DIM;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_GOLD);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    visuals.widgets.inactive.bg_fill = BG_CARD_ALT;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    visuals.widgets.active.bg_fill = BG_HOVER;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_GOLD);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    // Dedicated scrollbar gutter everywhere: sleek thin thumb that never overlaps text or numbers
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 6.0,
        floating_width: 4.0,
        floating_allocated_width: 14.0,
        bar_inner_margin: 6.0,
        bar_outer_margin: 2.0,
        handle_min_length: 24.0,
        foreground_color: true,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.32,
        dormant_handle_opacity: 0.32,
        active_handle_opacity: 0.65,
        interact_handle_opacity: 0.95,
    };
    // Disable accidental text highlighting/selection on static labels (inputs remain selectable)
    style.interaction.selectable_labels = false;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn make_test_app() -> PoeWealthApp {
        let handle = TrackerHandle::dummy_for_test();
        PoeWealthApp {
            handle,
            active_tab: NavTab::Settings,
            chart_unit: CurrencyUnit::Divine,
            table_unit: CurrencyUnit::Divine,
            search_query: String::new(),
            filter_tab_id: None,
            filter_category: "All".to_string(),
            sort_col: SortColumn::Total,
            sort_desc: true,
            selected_snapshot_id: None,
            pending_scroll_to_snapshot_id: None,
            jumped_snapshot_highlight: None,
            snapshot_diff_tab: SnapshotDiffTab::ItemFlow,
            gear_upgrades_all_history: false,
            price_changes_show_filtered: false,
            goal_search_query: String::new(),
            goal_search_index: Vec::new(),
            goal_search_index_stamp: None,
            goal_search_last_query: String::new(),
            goal_search_matches: Vec::new(),
            goal_search_open: false,
            goal_search_anim_h: 0.0,
            goal_search_highlight: 0,
            goal_search_anchor: egui::Pos2::ZERO,
            goal_search_width: 264.0,
            goal_search_input_rect: egui::Rect::NOTHING,
            selected_goal_id: None,
            pending_select_goal: None,
            goal_chart_unit: CurrencyUnit::Divine,
            goal_tooltip_heights: HashMap::new(),
            copied_goal_toast: None,
            char_picker_open: false,
            char_picker_anchor: egui::Pos2::ZERO,
            char_trigger_rect: egui::Rect::NOTHING,
            char_ui: character_ui::CharacterTabUiState::default(),
            rates_picker_open: false,
            rates_picker_anchor: egui::Pos2::ZERO,
            rates_trigger_rect: egui::Rect::NOTHING,
            draft_cfg: AppConfig::default(),
            draft_poesessid: String::new(),
            show_poesessid: false,
            settings_dirty: false,
            disconnect_confirm: false,
            settings_league_open: false,
            open_settings_league_next_frame: false,
            settings_league_rect: egui::Rect::NOTHING,
            settings_char_open: false,
            settings_char_rect: egui::Rect::NOTHING,
            last_onboarding_jump_seq: 0,
            last_account_reset_seq: 0,
            changelog_open: false,
            changelog_tab: ChangelogTab::Changelog,
            changelog_tab_anim_start: Instant::now() - Duration::from_secs(1),
            changelog_tab_lip_from: None,
            changelog_tab_last_bounds: None,
            credits_open: false,
            privacy_open: false,
            policy_tab: PolicyTab::Privacy,
            policy_tab_anim_start: Instant::now() - Duration::from_secs(1),
            policy_tab_lip_from: None,
            policy_tab_last_bounds: None,
            modal_scroll_anims: HashMap::new(),
            window_geom: WindowGeometry::default(),
            window_geom_dirty: false,
            last_window_change: Instant::now(),
            window_controls_rect: egui::Rect::NOTHING,
            icons: IconCache::new(),
            tab_order: NavTab::order_from_keys(&crate::config::default_tab_order()),
            tab_drag_tab: None,
            tab_drag_active: false,
            tab_drag_start_x: 0.0,
            tab_drag_grab_x: 0.0,
            tab_x_smooth: HashMap::new(),
            tab_anim_start: Instant::now() - Duration::from_secs(1),
            tab_lip_from: None,
            tab_last_bounds: None,
            goal_dissolve: PanelDissolve::default(),
            inv_dissolve: PanelDissolve::default(),
            snap_dissolve: PanelDissolve::default(),
            goal_top_h_smooth: None,
            goal_last_avail_h: 0.0,
            sync_bar_frac: 0.0,
            sync_bar_active: false,
            stash_hover_key: None,
            stash_hover_since: Instant::now(),
            stash_hover_pos: egui::Pos2::ZERO,
            stash_hover_size: Vec2::new(336.0, 220.0),
            stash_cache_stamp: None,
            stash_filtered_indices: Vec::new(),
            stash_filtered_sum: 0.0,
            stash_cat_items_ptr: 0,
            stash_cat_names: Vec::new(),
            scroll_feels: HashMap::new(),
            snap_scroll_range: 0..0,
            snap_scroll_changed_at: 0.0,
            snap_prefetched_range: None,
            snap_last_requested_id: None,
        }
    }

    #[test]
    fn layout_reflows_cleanly_across_maximize_unmaximize_and_min_size() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        {
            let mut g = app.handle.state.lock();
            g.build_approx_chaos = 58_000.0;
            g.build_approx_priced = 14;
            g.build_approx_total = 17;
        }
        let state = app.handle.state.lock().clone();

        let sizes = [
            Vec2::new(
                crate::config::DEFAULT_WINDOW_WIDTH,
                crate::config::DEFAULT_WINDOW_HEIGHT,
            ),
            Vec2::new(2560.0, 1440.0), // maximize
            Vec2::new(
                crate::config::DEFAULT_WINDOW_WIDTH,
                crate::config::DEFAULT_WINDOW_HEIGHT,
            ), // unmaximize
            Vec2::new(
                crate::config::MIN_WINDOW_WIDTH,
                crate::config::MIN_WINDOW_HEIGHT,
            ), // min size threshold
            Vec2::new(1920.0, 1080.0), // maximize again
        ];

        for tab in [
            NavTab::Settings,
            NavTab::Overview,
            NavTab::Snapshots,
            NavTab::Inventory,
            NavTab::Goals,
            NavTab::Character,
        ] {
            app.active_tab = tab;
            for size in sizes {
                // Run 2 passes at each size so egui layout memory settles
                let mut central_used = egui::Rect::NOTHING;
                let mut central_max = egui::Rect::NOTHING;
                let mut last_shapes = Vec::new();
                for _ in 0..2 {
                    let raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    };
                    let full_output = ctx.run(raw, |ctx| {
                        app.render_top_panels(ctx, &state);

                        egui::CentralPanel::default()
                            .frame(
                                egui::Frame::new()
                                    .fill(BG_CANVAS)
                                    .inner_margin(Margin::symmetric(20, 16)),
                            )
                            .show(ctx, |ui| {
                                central_max = ui.max_rect();
                                match app.active_tab {
                                    NavTab::Overview => app.render_overview(ui, &state),
                                    NavTab::Snapshots => app.render_snapshots(ui, &state),
                                    NavTab::Inventory => app.render_inventory(ui, &state),
                                    NavTab::Goals => app.render_goals(ui, &state),
                                    NavTab::Character => app.render_character(ui, &state),
                                    NavTab::Settings => app.render_settings(ui, &state),
                                }
                                central_used = ui.min_rect();
                            });
                    });
                    last_shapes = full_output.shapes;
                }

                // 1. Content must never spill past the right edge of the CentralPanel
                assert!(
                    central_used.max.x <= central_max.max.x + 2.0,
                    "Tab {:?} at {:?} overflowed horizontally: used.max.x={} > max.max.x={}",
                    tab,
                    size,
                    central_used.max.x,
                    central_max.max.x
                );

                // 1b. Overview, Settings, and Character must fit vertically with ZERO outer overflow / scrollbar
                //     across every allowed window size (from MIN_WINDOW up to 2560x1440).
                if matches!(tab, NavTab::Overview | NavTab::Settings | NavTab::Character) {
                    assert!(
                        central_used.max.y <= central_max.max.y + 2.0,
                        "Tab {:?} at {:?} overflowed vertically: used.max.y={} > max.max.y={}",
                        tab,
                        size,
                        central_used.max.y,
                        central_max.max.y
                    );
                }

                // 2. No two visible clipped text labels may overlap each other
                let mut text_rects: Vec<(String, egui::Rect)> = Vec::new();
                for cs in &last_shapes {
                    if let egui::Shape::Text(t) = &cs.shape {
                        let txt = t.galley.text().trim();
                        if txt.is_empty() {
                            continue;
                        }
                        let vis = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                        if vis.width() > 1.0 && vis.height() > 1.0 {
                            text_rects.push((txt.to_string(), vis));
                        }
                    }
                }
                for i in 0..text_rects.len() {
                    for j in (i + 1)..text_rects.len() {
                        let inter = text_rects[i].1.intersect(text_rects[j].1);
                        assert!(
                            inter.width() <= 1.0 || inter.height() <= 1.0,
                            "Overlapping text on {:?} at {:?}: {:?} ({:?}) overlaps {:?} ({:?})",
                            tab,
                            size,
                            text_rects[i].0,
                            text_rects[i].1,
                            text_rects[j].0,
                            text_rects[j].1
                        );
                    }
                }

                // 2b. Verify Overview NET WORTH card renders BUILD PRICE APPROX and -15% resale range cleanly
                if tab == NavTab::Overview {
                    assert!(
                        text_rects.iter().any(|(s, _)| s == "BUILD PRICE APPROX"),
                        "Overview NET WORTH card must display BUILD PRICE APPROX at {:?}",
                        size
                    );
                    assert!(
                        text_rects.iter().any(|(s, _)| s.contains("(-15%)")),
                        "Overview NET WORTH card must display (-15%) conservative range at {:?}",
                        size
                    );
                }

                // 3. Verify Stash search bar and Category dropdown boxes & labels share exact vertical alignment
                if tab == NavTab::Inventory {
                    let search_r = text_rects
                        .iter()
                        .find(|(s, _)| s.contains("Filter item"))
                        .map(|(_, r)| *r)
                        .expect("Filter item hint should be visible");
                    let cat_r = text_rects
                        .iter()
                        .find(|(s, _)| s.contains("Category: All"))
                        .map(|(_, r)| *r)
                        .expect("Category: All label should be visible");
                    assert!(
                        (search_r.center().y - cat_r.center().y).abs() <= 1.5,
                        "Search input and Category dropdown labels misaligned at {:?}: search_y={} vs cat_y={}",
                        size,
                        search_r.center().y,
                        cat_r.center().y
                    );
                    let search_box = last_shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r)
                                if r.fill == BG_INPUT && r.rect.contains(search_r.center()) =>
                            {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .min_by(|a, b| a.area().total_cmp(&b.area()));
                    let cat_box = last_shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r)
                                if r.fill == BG_CARD_ALT && r.rect.contains(cat_r.center()) =>
                            {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .min_by(|a, b| a.area().total_cmp(&b.area()));
                    let sb = search_box.expect("Search input border rect found");
                    let cb = cat_box.expect("Category dropdown border rect found");
                    assert!(
                        (sb.min.y - cb.min.y).abs() <= 1.5 && (sb.max.y - cb.max.y).abs() <= 1.5,
                        "Search box ({:?}) and Category box ({:?}) misaligned at {:?}",
                        sb,
                        cb,
                        size
                    );
                }

                // 4. Verify Overview's Net Worth History and Asset Allocation cards have identical height
                if tab == NavTab::Overview && size.x >= 1180.0 {
                    let card_rects: Vec<egui::Rect> = last_shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r) if r.fill == BG_CARD => Some(r.rect),
                            _ => None,
                        })
                        .collect();
                    let nwl = text_rects
                        .iter()
                        .find(|(s, _)| s == "NET WORTH HISTORY")
                        .map(|(_, r)| *r)
                        .expect("NET WORTH HISTORY header visible");
                    let aal = text_rects
                        .iter()
                        .find(|(s, _)| s == "ASSET ALLOCATION")
                        .map(|(_, r)| *r)
                        .expect("ASSET ALLOCATION header visible");
                    let nc = card_rects
                        .iter()
                        .find(|r| r.contains(nwl.center()))
                        .expect("Net Worth card rect found");
                    let ac = card_rects
                        .iter()
                        .find(|r| r.contains(aal.center()))
                        .expect("Asset Alloc card rect found");
                    assert!(
                        (nc.height() - ac.height()).abs() <= 1.0,
                        "Overview middle cards uneven height at {:?}: NetWorth={} vs AssetAlloc={}",
                        size,
                        nc.height(),
                        ac.height()
                    );
                }

                // 5. Verify Goals 3-card layout: Goal Tracking & Item Tooltip equal-size side-by-side,
                //    with Historic Price spanning full width cleanly underneath both!
                if tab == NavTab::Goals && size.x >= 1180.0 {
                    let card_rects: Vec<egui::Rect> = last_shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r) if r.fill == BG_CARD => Some(r.rect),
                            _ => None,
                        })
                        .collect();
                    let gl = text_rects
                        .iter()
                        .find(|(s, _)| s == "GOAL TRACKING")
                        .map(|(_, r)| *r)
                        .expect("GOAL TRACKING header visible");
                    let tl = text_rects
                        .iter()
                        .find(|(s, _)| s == "ITEM TOOLTIP")
                        .map(|(_, r)| *r)
                        .expect("ITEM TOOLTIP header visible");
                    let hl = text_rects
                        .iter()
                        .find(|(s, _)| s == "HISTORIC PRICE")
                        .map(|(_, r)| *r)
                        .expect("HISTORIC PRICE header visible");
                    let gc = card_rects
                        .iter()
                        .find(|r| r.contains(gl.center()))
                        .expect("Goal Tracking card rect found");
                    let tc = card_rects
                        .iter()
                        .find(|r| r.contains(tl.center()))
                        .expect("Item Tooltip card rect found");
                    let hc = card_rects
                        .iter()
                        .find(|r| r.contains(hl.center()))
                        .expect("Historic Price card rect found");
                    assert!(
                        (gc.height() - tc.height()).abs() <= 1.0
                            && (gc.width() - tc.width()).abs() <= 2.0,
                        "Goals top cards uneven size at {:?}: Tracking={:?} vs Tooltip={:?}",
                        size,
                        gc,
                        tc
                    );
                    assert!(
                        hc.min.y >= gc.max.y - 1.0 && hc.width() >= gc.width() + tc.width(),
                        "Historic Price card should span full width underneath both top cards at {:?}: hc={:?}, gc={:?}, tc={:?}",
                        size,
                        hc,
                        gc,
                        tc
                    );
                    assert!(
                        (hc.max.y - central_max.max.y).abs() <= 4.0,
                        "Goals Historic Price card should stretch cleanly to bottom with zero dead space at {:?}: hc.max.y={} vs panel_bottom={}",
                        size,
                        hc.max.y,
                        central_max.max.y
                    );
                    assert!(
                        text_rects.iter().any(|(s, _)| s == "Copy Name"),
                        "Item Tooltip header should include Copy Name button at {:?}",
                        size
                    );
                }

                // 5b. Verify Overview Currency Rates card replaces old Divine Rate clutter and matches ALL 3 peer KPI cards' exact height!
                if tab == NavTab::Overview && size.x >= 1180.0 {
                    assert!(
                        text_rects.iter().any(|(s, _)| s == "CURRENCY RATES"),
                        "Overview should render configurable CURRENCY RATES KPI card at {:?}",
                        size
                    );
                    assert!(
                        !text_rects.iter().any(|(s, _)| s.contains("prices")),
                        "Currency Rates card must not show old league/prices clutter at {:?}",
                        size
                    );
                    let card_rects: Vec<egui::Rect> = last_shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r) if r.fill == BG_CARD => Some(r.rect),
                            _ => None,
                        })
                        .collect();
                    let kpi_heights: Vec<(&str, f32)> = [
                        "NET WORTH",
                        "LAST SNAPSHOT",
                        "FARMING RATE",
                        "CURRENCY RATES",
                    ]
                    .iter()
                    .map(|&hdr| {
                        let hr = text_rects
                            .iter()
                            .find(|(s, _)| s == hdr)
                            .map(|(_, r)| *r)
                            .expect("KPI header visible");
                        let cr = card_rects
                            .iter()
                            .find(|r| r.contains(hr.center()))
                            .expect("KPI card rect found");
                        (hdr, cr.height())
                    })
                    .collect();
                    let h0 = kpi_heights[0].1;
                    for (hdr, h) in &kpi_heights {
                        assert!(
                            (h - h0).abs() <= 1.0,
                            "Overview KPI card {hdr} height ({h}) does not match NET WORTH height ({h0}) at {:?}: {:?}",
                            size,
                            kpi_heights
                        );
                    }
                }

                // 6. Verify bracketed sync quota telemetry appears in top status bar
                assert!(
                    text_rects.iter().any(|(s, _)| s.starts_with("[Quota")),
                    "Top status bar should display bracketed [Quota ...] readout on {:?} at {:?}",
                    tab,
                    size
                );
            }
        }

        // 7. Verify borderless character picker popup renders cleanly with <=5 chars and >5 chars
        app.active_tab = NavTab::Overview;
        app.char_picker_open = true;
        let mut many_chars_state = state.clone();
        for idx in 0..7 {
            std::sync::Arc::make_mut(&mut many_chars_state.characters).push(
                crate::poe_api::CharacterSummary {
                    name: format!("ExileRunner{idx}"),
                    league: "Covens".to_string(),
                    class: "Deadeye".to_string(),
                    level: 95 - idx,
                },
            );
        }
        let mut last_out = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1180.0, 740.0),
                )),
                ..Default::default()
            };
            last_out = ctx
                .run(raw, |ctx| {
                    app.render_top_panels(ctx, &many_chars_state);
                })
                .shapes;
        }
        fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_texts(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut popup_texts = Vec::new();
        for cs in &last_out {
            collect_texts(&cs.shape, &mut popup_texts);
        }
        assert!(
            popup_texts.iter().any(|s| s.contains("StormBrandExile")),
            "Borderless character popup should list league characters cleanly; saw: {:?}",
            popup_texts
        );
    }

    #[test]
    fn scroll_feel_does_not_scroll_or_jerk_when_content_fits() {
        let ctx = egui::Context::default();
        let viewport = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(400.0, 300.0));

        let mut feel = ScrollFeel {
            last_rect: viewport,
            offset_y: 0.0,
            target_y: 0.0,
            max_y: 0.0, // Content fits completely inside viewport — non-scrollable!
            stretch_target: 0.0,
            stretch: 0.0,
            pending_impact: 0.0,
            start_shape_idx: egui::layers::ShapeIdx(0),
            initialized: true,
        };

        // Simulate aggressive downward mouse wheel scrolling over the non-scrollable card
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            events: vec![
                egui::Event::PointerMoved(viewport.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -120.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut override_offset: Option<f32> = None;
        let _ = ctx.run(raw, |ctx| {
            override_offset = feel.begin(ctx, egui::LayerId::background());
        });
        assert_eq!(
            override_offset, None,
            "Non-scrollable viewport must never override scroll offset"
        );
        assert_eq!(
            feel.stretch, 0.0,
            "Non-scrollable viewport stretch must remain 0"
        );
    }

    #[test]
    fn scroll_feel_handles_rapid_bottom_overscroll_smoothly_without_teleport() {
        let ctx = egui::Context::default();
        let viewport = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(400.0, 300.0));

        let mut feel = ScrollFeel {
            last_rect: viewport,
            offset_y: 250.0,
            target_y: 250.0,
            max_y: 500.0, // Still 250px from bottom!
            stretch_target: 0.0,
            stretch: 0.0,
            pending_impact: 0.0,
            start_shape_idx: egui::layers::ShapeIdx(0),
            initialized: true,
        };

        // 1. Massive rapid downward flick while still 250px above bottom must NOT teleport to max_y
        let mut prev_offset = feel.offset_y;
        let mut prev_stretch = feel.stretch;
        for frame in 0..20 {
            let raw = egui::RawInput {
                time: Some(frame as f64 * (1.0 / 60.0)),
                predicted_dt: 1.0 / 60.0,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(800.0, 600.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(viewport.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -180.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                let off = feel.begin(ctx, egui::LayerId::background()).unwrap();
                assert!(
                    off <= feel.max_y + 0.01,
                    "Offset must never overshoot max_y during fast bottom scroll (got {off})"
                );
            });
            if frame == 0 {
                assert!(
                    feel.offset_y < 420.0,
                    "Fast flick must glide smoothly instead of teleporting straight to bottom (offset_y={})",
                    feel.offset_y
                );
            }
            assert!(
                feel.offset_y >= prev_offset - 0.01,
                "Downward scroll offset must move monotonically without jerking back"
            );
            assert!(
                (feel.stretch - prev_stretch).abs() <= 0.25,
                "Stretch must ramp smoothly without harsh 1-frame step jumps (delta={})",
                (feel.stretch - prev_stretch).abs()
            );
            prev_offset = feel.offset_y;
            prev_stretch = feel.stretch;
        }
        assert!(
            feel.stretch < -0.05 && feel.stretch >= -1.0,
            "Continuous bottom overscroll should smoothly build negative elastic stretch (got {})",
            feel.stretch
        );

        // 2. Stopping scroll springs stretch smoothly back to 0.0
        for frame in 20..80 {
            let raw = egui::RawInput {
                time: Some(frame as f64 * (1.0 / 60.0)),
                predicted_dt: 1.0 / 60.0,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(800.0, 600.0),
                )),
                events: vec![egui::Event::PointerMoved(viewport.center())],
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                let _ = feel.begin(ctx, egui::LayerId::background());
            });
        }
        assert_eq!(
            feel.stretch, 0.0,
            "Overscroll stretch must spring back cleanly to 0.0"
        );
    }

    #[test]
    fn farming_rate_updates_in_lockstep_with_snapshots() {
        let app = make_test_app();
        let mut state = app.handle.state.lock().clone();
        state.session_profit_chaos = 760.0; // 4.0 div banked in trailing 60m window at 190c/div
        state.session_elapsed_secs = 1800; // 30m into session -> normalized over 1h (760 c/hr = 4.0 div/hr)
        state.hourly_rate_chaos = 760.0;
        // Even if session_started_at drifts later, rate is locked to snapshot window (zero tick decay!)
        state.session_started_at = Utc::now() - chrono::Duration::hours(5);

        assert!((state.session_chaos_per_hour() - 760.0).abs() < 0.01);
        assert!((state.session_div_per_hour() - 4.0).abs() < 0.01);

        // When no snapshot has completed in the session yet (`session_elapsed_secs == 0`), rate is 0.0
        state.session_elapsed_secs = 0;
        assert_eq!(state.session_chaos_per_hour(), 0.0);
        assert_eq!(state.session_div_per_hour(), 0.0);
    }

    #[test]
    fn goal_search_updates_per_keystroke_and_renders_floating_dropdown() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        app.active_tab = NavTab::Goals;
        let mut state = app.handle.state.lock().clone();
        // Populate sample league items in PriceTable
        let add_entry = |prices: &mut crate::pricing::PriceTable,
                         name: &str,
                         variant: &str,
                         category: &str,
                         chaos: f64| {
            prices
                .by_name
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(crate::pricing::PriceEntry {
                    name: name.to_string(),
                    category: category.to_string(),
                    variant: variant.to_string(),
                    chaos,
                    change_7d_pct: Some(4.0),
                    sparkline: vec![0.0, 2.0, 4.0],
                });
            prices.total_entries += 1;
        };
        {
            let prices_mut = std::sync::Arc::make_mut(&mut state.prices);
            prices_mut.by_name.clear();
            prices_mut.total_entries = 0;
            add_entry(prices_mut, "Mirror of Kalandra", "", "Currency", 230_000.0);
            add_entry(
                prices_mut,
                "Mageblood",
                "4 Flasks",
                "UniqueAccessory",
                55_000.0,
            );
            add_entry(
                prices_mut,
                "Mageblood",
                "2 Flasks",
                "UniqueAccessory",
                30_000.0,
            );
            add_entry(prices_mut, "Headhunter", "", "UniqueAccessory", 18_000.0);
        }

        app.ensure_goal_search_index(&state.prices);

        // Single-character keystroke "m" immediately returns Mirror + both Mageblood variants
        app.goal_search_query = "m".to_string();
        app.update_goal_search_matches();
        assert_eq!(app.goal_search_matches.len(), 3);
        assert_eq!(
            app.goal_search_index[app.goal_search_matches[0]].name,
            "Mirror of Kalandra"
        );

        // Second keystroke "ma" narrows cleanly to Mageblood variants
        app.goal_search_query = "ma".to_string();
        app.update_goal_search_matches();
        assert_eq!(app.goal_search_matches.len(), 2);
        assert!(app
            .goal_search_matches
            .iter()
            .all(|&i| app.goal_search_index[i].name == "Mageblood"));

        // Multi-token query "mag 4" narrows to the exact 4 Flasks variant
        app.goal_search_query = "mag 4".to_string();
        app.update_goal_search_matches();
        assert_eq!(app.goal_search_matches.len(), 1);
        assert_eq!(
            app.goal_search_index[app.goal_search_matches[0]].variant,
            "4 Flasks"
        );

        // Verify the borderless floating dropdown renders cleanly (2 passes for egui::Area sizing)
        app.goal_search_open = true;
        app.goal_search_anchor = egui::pos2(24.0, 180.0);
        app.goal_search_width = 276.0;
        let mut last_shapes = Vec::new();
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
                    app.render_goal_search_popup(ctx, &state);
                },
            );
            last_shapes = out.shapes;
        }
        let mut texts = Vec::new();
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for x in v {
                        collect(x, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &last_shapes {
            collect(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t.contains("Mageblood")),
            "Goal search floating dropdown should display matched items; saw: {:?}",
            texts
        );
    }

    #[test]
    fn currency_rates_popup_aligns_dropdowns_and_disables_label_selection() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        assert!(
            !ctx.style().interaction.selectable_labels,
            "Static labels must not be selectable/highlightable globally"
        );

        let mut app = make_test_app();
        app.active_tab = NavTab::Overview;
        app.rates_picker_open = true;
        app.rates_picker_anchor = egui::pos2(600.0, 200.0);
        let state = app.handle.state.lock().clone();

        let mut last_shapes = Vec::new();
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1180.0, 740.0),
                )),
                ..Default::default()
            };
            last_shapes = ctx
                .run(raw, |ctx| {
                    app.render_top_panels(ctx, &state);
                })
                .shapes;
        }

        // Collect rendered `<->` swap buttons in the 3 rows; all 3 must share the exact same X!
        let mut swaps: Vec<egui::Rect> = Vec::new();
        let mut base_labels: Vec<(String, egui::Rect)> = Vec::new();
        let mut quote_labels: Vec<(String, egui::Rect)> = Vec::new();
        fn visit(
            shape: &egui::Shape,
            swaps: &mut Vec<egui::Rect>,
            bases: &mut Vec<(String, egui::Rect)>,
            quotes: &mut Vec<(String, egui::Rect)>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    let s = t.galley.text().trim();
                    let r = shape.visual_bounding_rect();
                    if s == "<->" {
                        swaps.push(r);
                    } else if matches!(s, "Mirror of Kalandra" | "Hinekora's Lock") {
                        bases.push((s.to_string(), r));
                    } else if s == "Chaos Orb" {
                        quotes.push((s.to_string(), r));
                    }
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        visit(s, swaps, bases, quotes);
                    }
                }
                _ => {}
            }
        }
        for cs in &last_shapes {
            visit(&cs.shape, &mut swaps, &mut base_labels, &mut quote_labels);
        }
        assert_eq!(swaps.len(), 3, "Expected 3 currency rate rows in popup");
        for sw in &swaps {
            assert!(
                (sw.center().x - swaps[0].center().x).abs() <= 1.0,
                "Swap buttons misaligned horizontally across rows: {:?}",
                swaps
            );
        }
        // Row 0 (`Divine Orb <-> Chaos Orb`): quote label center Y must match swap button center Y within 1.5px
        let chaos_r = quote_labels
            .iter()
            .find(|(s, _)| s == "Chaos Orb")
            .map(|(_, r)| *r)
            .expect("Chaos Orb dropdown visible");
        assert!(
            (chaos_r.center().y - swaps[0].center().y).abs() <= 2.0,
            "Right dropdown vertically misaligned with swap button: chaos_y={} vs swap_y={}",
            chaos_r.center().y,
            swaps[0].center().y
        );
    }

    #[test]
    fn snapshots_list_x_button_dispatches_delete_command_directly() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.active_tab = NavTab::Snapshots;
        let state = app.handle.state.lock().clone();
        let size = Vec2::new(1180.0, 740.0);

        // Pass 1: find exact screen coordinates of the first `x` button in the Snapshots list
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let mut x_rects = Vec::new();
        fn find_x(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "x" => {
                    out.push(shape.visual_bounding_rect());
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find_x(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            find_x(&cs.shape, &mut x_rects);
        }
        assert_eq!(
            x_rects.len(),
            2,
            "Expected 2 snapshot rows with x delete buttons"
        );
        let click_pos = x_rects[0].center();

        // Pass 2 + 3: press & release primary pointer directly on the `x` button
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
        }

        let cmd = cmd_rx
            .try_recv()
            .expect("Clicking `x` on snapshot row must dispatch TrackerCommand::DeleteSnapshot");
        match cmd {
            TrackerCommand::DeleteSnapshot(id) => assert_eq!(id, 2),
            other => panic!("Expected DeleteSnapshot(2), got {:?}", other),
        }
    }

    #[test]
    fn goals_list_x_button_dispatches_remove_command_directly() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.active_tab = NavTab::Goals;
        let state = app.handle.state.lock().clone();
        let size = Vec2::new(1180.0, 740.0);

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_goals(ui, &state);
                });
            },
        );
        let mut x_rects = Vec::new();
        fn find_x(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "x" => {
                    out.push(shape.visual_bounding_rect());
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find_x(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            find_x(&cs.shape, &mut x_rects);
        }
        assert!(
            !x_rects.is_empty(),
            "Expected tracked goal row with `x` delete button"
        );
        let click_pos = x_rects[0].center();

        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_goals(ui, &state);
                    });
                },
            );
        }

        let cmd = cmd_rx.try_recv().expect(
            "Clicking `x` on tracked goal row must dispatch TrackerCommand::RemoveTrackedGoal",
        );
        match cmd {
            TrackerCommand::RemoveTrackedGoal(id) => assert_eq!(id, state.goals[0].id),
            other => panic!("Expected RemoveTrackedGoal, got {:?}", other),
        }
    }

    #[test]
    fn overscroll_stretch_translates_row_bg_content_and_clip_together() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        app.active_tab = NavTab::Inventory;
        let mut state = app.handle.state.lock().clone();

        // Populate enough stash tabs and valuation rows so both scroll areas actually scroll
        let tabs_mut = std::sync::Arc::make_mut(&mut state.stash_tabs);
        tabs_mut.clear();
        for i in 0..24 {
            tabs_mut.push(crate::poe_api::StashTabMeta {
                id: format!("tab_{i}"),
                name: format!("TabRow{i:02}"),
                index: i,
                tab_type: "PremiumStash".to_string(),
                hidden: false,
                colour: Some(crate::poe_api::TabColour {
                    r: 180,
                    g: 120,
                    b: 40,
                }),
            });
        }
        let items_mut = std::sync::Arc::make_mut(&mut state.items);
        items_mut.clear();
        for i in 0..28 {
            items_mut.push(PricedItemRow {
                name: format!("TestItem{i:02}"),
                base_type: format!("TestItem{i:02}"),
                category: "Currency".to_string(),
                source_tab: "TabRow00".to_string(),
                tab_id: "tab_0".to_string(),
                quantity: 5,
                unit_chaos: 10.0,
                total_chaos: 50.0,
                change_7d_pct: Some(12.0),
                sparkline: vec![0.0, 4.0, 8.0, 12.0],
                frame_type: 5,
                links: 0,
                ilvl: 0,
                corrupted: false,
                identified: true,
                gem_level: None,
                gem_quality: None,
                map_tier: None,
                map_hint: None,
                variant_label: String::new(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData::default(),
            });
        }

        let size = Vec2::new(1180.0, 620.0);
        let run_frame = |app: &mut PoeWealthApp| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_inventory(ui, &state);
                    });
                },
            )
            .shapes
        };

        // Pass 1 & 2: initialize scroll_feels and record baseline shapes with stretch = 0
        let _ = run_frame(&mut app);
        let base_shapes = run_frame(&mut app);

        fn find_text_with_clip(
            shapes: &[egui::epaint::ClippedShape],
            needle: &str,
        ) -> Option<(egui::Rect, egui::Rect)> {
            for cs in shapes {
                if let egui::Shape::Text(t) = &cs.shape {
                    if t.galley.text().trim() == needle {
                        return Some((cs.shape.visual_bounding_rect(), cs.clip_rect));
                    }
                }
            }
            None
        }

        fn find_fill_containing(
            shapes: &[egui::epaint::ClippedShape],
            pt: egui::Pos2,
            fill: Color32,
        ) -> Option<(egui::Rect, egui::Rect)> {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r) if r.fill == fill && r.rect.contains(pt) => {
                        Some((r.rect, cs.clip_rect))
                    }
                    _ => None,
                })
                .min_by(|a, b| a.0.area().total_cmp(&b.0.area()))
        }

        let tab_fill = toned_tab_fill(180, 120, 40);
        let (base_tab_txt, base_tab_clip) =
            find_text_with_clip(&base_shapes, "TabRow04").expect("TabRow04 visible");
        let (base_tab_bg, base_tab_bg_clip) =
            find_fill_containing(&base_shapes, base_tab_txt.center(), tab_fill)
                .expect("TabRow04 colored bar rect found");

        // Even row index 2 is striped (`row_index % 2 == 0` in egui_extras) -> BG_CARD_ALT fill
        let (base_item_txt, _) =
            find_text_with_clip(&base_shapes, "TestItem02").expect("TestItem02 visible");
        let (base_stripe_bg, _) =
            find_fill_containing(&base_shapes, base_item_txt.center(), BG_CARD_ALT)
                .expect("TestItem02 striped background rect found");
        let base_trend_y = base_shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "+12%" => {
                    let r = cs.shape.visual_bounding_rect();
                    ((r.center().y - base_item_txt.center().y).abs() <= 4.0).then_some(r.center().y)
                }
                _ => None,
            })
            .next()
            .expect("TestItem02 +12% 7d trend label visible");
        let (base_hdr_txt, _) =
            find_text_with_clip(&base_shapes, "ITEM").expect("ITEM header visible");

        // Pass 3: inject active bottom overscroll (`stretch = -0.8`) into BOTH scroll regions
        for key in ["tracked_tabs", "inventory_table"] {
            let sf = app
                .scroll_feels
                .get_mut(key)
                .expect("scroll_feel initialized");
            assert!(sf.max_y > 50.0, "{key} must be scrollable");
            sf.stretch_target = -0.8;
            sf.stretch = -0.8;
        }
        let stretched_shapes = run_frame(&mut app);

        let (st_tab_txt, st_tab_clip) =
            find_text_with_clip(&stretched_shapes, "TabRow04").expect("TabRow04 visible stretched");
        let (st_tab_bg, st_tab_bg_clip) =
            find_fill_containing(&stretched_shapes, st_tab_txt.center(), tab_fill)
                .expect("TabRow04 colored bar rect still surrounds TabRow04 text");

        let tab_txt_dy = st_tab_txt.center().y - base_tab_txt.center().y;
        let tab_bg_dy = st_tab_bg.center().y - base_tab_bg.center().y;
        let tab_clip_dy = st_tab_clip.min.y - base_tab_clip.min.y;
        let tab_bg_clip_dy = st_tab_bg_clip.min.y - base_tab_bg_clip.min.y;
        assert!(
            tab_txt_dy < -6.0,
            "Bottom overscroll should shift tab row upward; got dy={tab_txt_dy}"
        );
        assert!(
            (tab_txt_dy - tab_bg_dy).abs() <= 0.1
                && (tab_txt_dy - tab_clip_dy).abs() <= 0.1
                && (tab_bg_dy - tab_bg_clip_dy).abs() <= 0.1,
            "Tab bar background, text, and clip_rect must move identically: txt={tab_txt_dy}, bg={tab_bg_dy}, clip={tab_clip_dy}, bg_clip={tab_bg_clip_dy}"
        );

        let (st_item_txt, st_item_clip) = find_text_with_clip(&stretched_shapes, "TestItem02")
            .expect("TestItem02 visible stretched");
        let (st_stripe_bg, _) =
            find_fill_containing(&stretched_shapes, st_item_txt.center(), BG_CARD_ALT)
                .expect("TestItem02 striped background must move WITH its text");
        let st_trend_y = stretched_shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "+12%" => {
                    let r = cs.shape.visual_bounding_rect();
                    ((r.center().y - st_item_txt.center().y).abs() <= 4.0).then_some(r.center().y)
                }
                _ => None,
            })
            .next()
            .expect("TestItem02 +12% 7d trend label must stay aligned with its row");
        let (st_hdr_txt, _) =
            find_text_with_clip(&stretched_shapes, "ITEM").expect("ITEM header visible stretched");

        let item_txt_dy = st_item_txt.center().y - base_item_txt.center().y;
        let stripe_bg_dy = st_stripe_bg.center().y - base_stripe_bg.center().y;
        let trend_dy = st_trend_y - base_trend_y;
        let hdr_dy = st_hdr_txt.center().y - base_hdr_txt.center().y;
        assert!(
            item_txt_dy < -6.0,
            "Bottom overscroll should shift table rows upward; got dy={item_txt_dy}"
        );
        assert!(
            (item_txt_dy - stripe_bg_dy).abs() <= 0.1 && (item_txt_dy - trend_dy).abs() <= 0.1,
            "Table striped background, item text, and 7d trend must stay pixel-locked: txt={item_txt_dy}, stripe={stripe_bg_dy}, trend={trend_dy}"
        );
        assert!(
            st_item_clip.min.y <= st_item_txt.min.y && st_item_clip.max.y >= st_item_txt.max.y,
            "Stretched row text must not be clipped by stale clip_rect: txt={st_item_txt:?}, clip={st_item_clip:?}"
        );
        assert!(
            hdr_dy.abs() <= 0.05,
            "Table header must remain stationary during body overscroll; got dy={hdr_dy}"
        );
    }

    #[test]
    fn goal_card_frames_and_list_switch_animations_behave_cleanly() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        app.active_tab = NavTab::Goals;
        let mut state = app.handle.state.lock().clone();
        // Ensure at least two tracked items: index 0 is active Goal, index 1 is regular tracked item
        let mut second = state.goals[0].clone();
        second.id = 2;
        second.name = "Headhunter".to_string();
        second.base_type = "Leather Belt".to_string();
        second.is_active_goal = false;
        std::sync::Arc::make_mut(&mut state.goals).push(second);

        let size = Vec2::new(1180.0, 740.0);
        let pass1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_goals(ui, &state);
                });
            },
        );

        // Locate the second row ("Headhunter") and hover over it
        let mut hh_rect: Option<egui::Rect> = None;
        fn find_label(shape: &egui::Shape, needle: &str, out: &mut Option<egui::Rect>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().trim() == needle => {
                    *out = Some(shape.visual_bounding_rect());
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find_label(s, needle, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &pass1.shapes {
            find_label(&cs.shape, "Headhunter", &mut hh_rect);
        }
        let hh_pos = hh_rect.expect("Headhunter row visible").center();

        // Hover over non-selected Headhunter row -> must paint bright blue whole-card border, NOT white alpha fill
        let hover_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerMoved(hh_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_goals(ui, &state);
                });
            },
        );

        let mut saw_hover_blue = false;
        let mut saw_poe_crest_diamond = false;
        let mut saw_old_white_box = false;
        fn inspect_shapes(
            shape: &egui::Shape,
            saw_blue: &mut bool,
            saw_diamond: &mut bool,
            saw_white: &mut bool,
        ) {
            match shape {
                egui::Shape::Rect(r) => {
                    if r.stroke.color == ACCENT_HOVER_BLUE {
                        *saw_blue = true;
                    }
                    if r.fill == Color32::from_rgba_unmultiplied(255, 255, 255, 8) {
                        *saw_white = true;
                    }
                }
                egui::Shape::Path(p) if p.points.len() == 4 && p.closed => {
                    *saw_diamond = true;
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        inspect_shapes(s, saw_blue, saw_diamond, saw_white);
                    }
                }
                _ => {}
            }
        }
        for cs in &hover_out.shapes {
            inspect_shapes(
                &cs.shape,
                &mut saw_hover_blue,
                &mut saw_poe_crest_diamond,
                &mut saw_old_white_box,
            );
        }
        assert!(
            saw_hover_blue,
            "Hovered non-selected tracked item must render ACCENT_HOVER_BLUE frame"
        );
        assert!(
            saw_poe_crest_diamond,
            "Active Goal card must render stylized PoE notched crest frame"
        );
        assert!(
            !saw_old_white_box,
            "Legacy translucent white inner hover box must be completely removed"
        );

        // Verify PanelDissolve triggers smooth 165ms cross-dissolve on selection switch (and stays idle initially)
        let mut dissolve: PanelDissolve<i64> = PanelDissolve::default();
        dissolve.sync_key(1);
        assert!(
            dissolve.progress() >= 1.0,
            "Initial key must not animate on first render"
        );
        dissolve.sync_key(2);
        assert!(
            dissolve.progress() < 0.5,
            "Switching selection must trigger 165ms cross-dissolve"
        );
        assert!(
            dissolve.selection_blend(&ctx) < 1.0,
            "Newly clicked card border must smoothly blend blue -> gold"
        );
        // Verify staged exhale -> breath -> bloom curves avoid 50/50 text collision
        let (out0, in0) = PanelDissolve::<i64>::dissolve_alphas(0.0);
        let (out_early, in_early) = PanelDissolve::<i64>::dissolve_alphas(0.20);
        let (out_mid, in_mid) = PanelDissolve::<i64>::dissolve_alphas(0.50);
        let (out1, in1) = PanelDissolve::<i64>::dissolve_alphas(1.0);
        assert_eq!((out0, in0), (1.0, 0.0));
        assert!(
            out_early > 0.1 && in_early == 0.0,
            "New content must wait a few frames while old exhales"
        );
        assert!(
            out_mid == 0.0 && in_mid > 0.5,
            "Old content must finish clearing before new peaks"
        );
        assert_eq!((out1, in1), (0.0, 1.0));

        let now = Utc::now();
        assert_eq!(
            format_relative_age(now - chrono::Duration::seconds(20), now),
            "just now"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::minutes(1), now),
            "1 minute ago"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::minutes(17), now),
            "17 minutes ago"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::hours(1), now),
            "1 hour ago"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::hours(4), now),
            "4 hours ago"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::days(1), now),
            "1 day ago"
        );
        assert_eq!(
            format_relative_age(now - chrono::Duration::days(3), now),
            "3 days ago"
        );
    }

    #[test]
    fn stash_hover_tooltip_requires_three_second_hold_and_sync_bar_interpolates() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        app.active_tab = NavTab::Inventory;
        let mut state = app.handle.state.lock().clone();
        std::sync::Arc::make_mut(&mut state.items)[0].tooltip = crate::poe_api::ItemTooltipData {
            properties: vec!["Item Level: 84".to_string()],
            requirements: vec!["Requires Level 49".to_string()],
            implicit_mods: vec!["+28% to Cold Resistance".to_string()],
            explicit_mods: vec!["+16 to maximum Energy Shield".to_string()],
            flavour_text: vec!["Deep in the earth, a valley shines.".to_string()],
            ..Default::default()
        };
        let size = Vec2::new(1180.0, 740.0);

        let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
            let mut out = Vec::new();
            fn walk(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => {
                        for x in v {
                            walk(x, out);
                        }
                    }
                    _ => {}
                }
            }
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        };

        // Pass 1: Verify tab is named "Stash" (not "Stash & Bag") and no Backpack button exists
        let out1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        let texts1 = collect_texts(&out1.shapes);
        assert!(
            texts1.iter().any(|t| t == "Stash"),
            "Tab must be renamed to Stash"
        );
        assert!(
            !texts1
                .iter()
                .any(|t| t.contains("Stash & Bag") || t.contains("Backpack")),
            "Stash & Bag / Backpack UI must be removed"
        );

        // Find exact position of "Uzaza's Valley" item name in column 0
        let item_pos = out1
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Uzaza's Valley" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Uzaza's Valley visible in Stash table");

        // Pass 2: Hovering briefly (< 3s) must NOT pop up the tooltip yet
        let out2 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerMoved(item_pos)],
                ..Default::default()
            },
            |ctx| {
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        let texts2 = collect_texts(&out2.shapes);
        assert!(
            app.stash_hover_key.is_some(),
            "Hovering item name must arm the 3-second hold timer"
        );
        assert!(
            !texts2.iter().any(|t| t.contains("+28% to Cold Resistance")),
            "Tooltip must NOT appear before holding for 3 seconds"
        );

        // Pass 3: Simulate holding mouse steady for 3.5 seconds -> authentic PoE tooltip must render!
        // (2 passes so egui::Area completes its initial 1-frame sizing pass cleanly.)
        app.stash_hover_since = Instant::now() - Duration::from_millis(3500);
        let mut texts3 = Vec::new();
        for _ in 0..2 {
            let out3 = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![egui::Event::PointerMoved(item_pos)],
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_inventory(ui, &state);
                    });
                },
            );
            texts3 = collect_texts(&out3.shapes);
        }
        assert!(
            texts3.iter().any(|t| t.contains("+28% to Cold Resistance"))
                && texts3.iter().any(|t| t.contains("Deep in the earth")),
            "Tooltip must display live PoE mods & flavour text after 3s hold; saw: {:?}",
            texts3
        );

        // Pass 4: Verify sync progress bar smoothly interpolates instead of snapping to target in 1 frame
        state.busy_message = Some("Syncing tab 7/14...".to_string());
        state.sync_progress = Some(crate::tracker::SyncProgress {
            completed: 1,
            total: 14,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                predicted_dt: 0.016,
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        state.sync_progress = Some(crate::tracker::SyncProgress {
            completed: 7,
            total: 14,
        });
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                predicted_dt: 0.016,
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        assert!(
            app.sync_bar_frac > 0.05 && app.sync_bar_frac < 0.45,
            "Sync progress bar should glide smoothly toward 0.50 rather than snapping; got {}",
            app.sync_bar_frac
        );
    }

    #[test]
    fn stash_displays_gem_quality_badges_and_viscera_implicit_mods_in_table_and_tooltip() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        app.active_tab = NavTab::Inventory;

        let mut state = app.handle.state.lock().clone();
        state.items = std::sync::Arc::new(vec![
            PricedItemRow {
                name: "Penance Brand of Dissipation".to_string(),
                base_type: "Penance Brand of Dissipation".to_string(),
                category: "Skill Gem".to_string(),
                source_tab: "Gems".to_string(),
                tab_id: "g1".to_string(),
                quantity: 1,
                unit_chaos: 30.0,
                total_chaos: 30.0,
                change_7d_pct: Some(4.0),
                sparkline: vec![0.0, 2.0, 4.0],
                frame_type: 4,
                links: 0,
                ilvl: 0,
                corrupted: true,
                identified: true,
                gem_level: Some(19),
                gem_quality: Some(20),
                map_tier: None,
                map_hint: None,
                variant_label: "19/20c".to_string(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData {
                    properties: vec!["Level: 19".to_string(), "Quality: +20%".to_string()],
                    sec_descr_text: "Creates a magical brand which can attach to a nearby enemy."
                        .to_string(),
                    explicit_mods: vec!["Deals 567 to 851 Physical Damage".to_string()],
                    descr_text: "Place into an item socket to gain this skill.".to_string(),
                    ..Default::default()
                },
            },
            PricedItemRow {
                name: "Greater Gemling Torso".to_string(),
                base_type: "Greater Gemling Torso".to_string(),
                category: "Viscera".to_string(),
                source_tab: "Viscera".to_string(),
                tab_id: "v1".to_string(),
                quantity: 1,
                unit_chaos: 1905.0,
                total_chaos: 1905.0,
                change_7d_pct: Some(12.0),
                sparkline: vec![0.0, 6.0, 12.0],
                frame_type: 15,
                links: 0,
                ilvl: 82,
                corrupted: false,
                identified: true,
                gem_level: None,
                gem_quality: None,
                map_tier: None,
                map_hint: None,
                variant_label: "18% increased Energy Shield from Equipped Body Armour".to_string(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData {
                    properties: vec!["Torso".to_string(), "Item Level: 82".to_string()],
                    implicit_mods: vec![
                        "18% increased Energy Shield from Equipped Body Armour".to_string()
                    ],
                    descr_text: "Take this to the Wickerman in a town or hideout to attach it."
                        .to_string(),
                    ..Default::default()
                },
            },
            PricedItemRow {
                name: "The Apothecary".to_string(),
                base_type: "The Apothecary".to_string(),
                category: "Div Card".to_string(),
                source_tab: "Cards".to_string(),
                tab_id: "c1".to_string(),
                quantity: 2,
                unit_chaos: 10_000.0,
                total_chaos: 20_000.0,
                change_7d_pct: Some(5.0),
                sparkline: vec![0.0, 2.0, 5.0],
                frame_type: 6,
                links: 0,
                ilvl: 0,
                corrupted: false,
                identified: true,
                gem_level: None,
                gem_quality: None,
                map_tier: None,
                map_hint: None,
                variant_label: String::new(),
                icon: String::new(),
                tooltip: crate::poe_api::ItemTooltipData {
                    properties: vec!["Stack Size: 2/5".to_string()],
                    explicit_mods: vec!["Mageblood".to_string()],
                    flavour_text: vec!["Some things are better left bottled.".to_string()],
                    card_art: "https://web.poecdn.com/image/divination-card/TheApothecary.png"
                        .to_string(),
                    ..Default::default()
                },
            },
        ]);
        app.icons.insert_test_texture(
            &ctx,
            "https://web.poecdn.com/image/divination-card/TheApothecary.png",
            237,
            170,
        );
        app.icons
            .insert_test_texture(&ctx, POE_DIV_CARD_FRAME_URL, 440, 668);
        app.icons
            .insert_test_texture(&ctx, POE_DIV_CARD_SEP_URL, 256, 3);

        let size = Vec2::new(1360.0, 760.0);
        let collect_texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
            shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect()
        };

        let out1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        let texts1 = collect_texts(&out1.shapes);
        assert!(
            texts1.iter().any(|t| t == "19/20c"),
            "Gem quality badge `19/20c` must render in Stash table; saw: {:?}",
            texts1
        );
        assert!(
            texts1.iter().any(|t| t == "Greater Gemling Torso")
                && !texts1.iter().any(|t| t.contains("Energy Shield")),
            "Viscera row must show clean item name only (modifier belongs strictly on mouseover tooltip); saw: {:?}",
            texts1
        );

        // Hover Viscera row for 3.5s -> tooltip must display exact implicit mod & Wickerman description
        let visc_pos = out1
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Greater Gemling Torso" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Viscera row visible");

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerMoved(visc_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        app.stash_hover_since = Instant::now() - Duration::from_millis(3500);
        let mut tip_texts = Vec::new();
        for _ in 0..2 {
            let out_tip = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![egui::Event::PointerMoved(visc_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_inventory(ui, &state);
                    });
                },
            );
            tip_texts = collect_texts(&out_tip.shapes);
        }
        assert!(
            tip_texts
                .iter()
                .any(|t| t.contains("18% increased Energy Shield from Equipped Body Armour"))
                && tip_texts.iter().any(|t| t.contains("Wickerman")),
            "Viscera 3s hover tooltip must render full implicit mod & description; saw: {:?}",
            tip_texts
        );

        // Hover Divination Card row for 3.5s -> tooltip must display reward + side artwork panel
        let card_pos = out1
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "The Apothecary" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Divination card row visible");
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerMoved(card_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        app.stash_hover_since = Instant::now() - Duration::from_millis(3500);
        let mut card_tip_texts = Vec::new();
        let mut card_tip_has_mesh = false;
        let mut card_tip_shapes = Vec::new();
        for _ in 0..2 {
            let out_card = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![egui::Event::PointerMoved(card_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_inventory(ui, &state);
                    });
                },
            );
            card_tip_texts = collect_texts(&out_card.shapes);
            card_tip_has_mesh = out_card
                .shapes
                .iter()
                .any(|cs| matches!(cs.shape, egui::Shape::Mesh(_)));
            card_tip_shapes = out_card.shapes;
        }
        assert!(
            card_tip_texts.iter().any(|t| t.contains("Mageblood"))
                && card_tip_texts
                    .iter()
                    .any(|t| t.contains("Some things are better left bottled")),
            "Divination Card tooltip must render reward & flavour; saw: {:?}",
            card_tip_texts
        );
        assert!(
            card_tip_has_mesh,
            "Divination Card tooltip must paint the official card artwork, frame, and separator textures"
        );
        // Verify full in-game Divination Card layout: Stack Size (`2/5`), reward (`Mageblood`),
        // and flavour sit inside a single vertical `440:668` card frame (`<= 310px` wide)
        let stack_r = card_tip_shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "2/5" => {
                    Some(cs.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("Divination Card stack crest `2/5` visible");
        let reward_r = card_tip_shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Mageblood" => {
                    Some(cs.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("Reward line visible");
        let flavour_r = card_tip_shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t)
                    if t.galley
                        .text()
                        .contains("Some things are better left bottled") =>
                {
                    Some(cs.shape.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("Flavour text visible");
        let mesh_count = card_tip_shapes
            .iter()
            .filter(|cs| matches!(cs.shape, egui::Shape::Mesh(_)))
            .count();
        assert!(
            mesh_count >= 3,
            "Expected art + ornate frame + separator textures inside full Divination Card; got {mesh_count}"
        );
        assert!(
            reward_r.top() > stack_r.top() && flavour_r.top() > reward_r.bottom(),
            "Card stack -> reward -> flavour must stack vertically inside the card frame (stack={:?}, reward={:?}, flavour={:?})",
            stack_r,
            reward_r,
            flavour_r
        );
        assert!(
            app.stash_hover_size.x <= 310.0 && app.stash_hover_size.y >= 360.0,
            "Full Divination Card tooltip must preserve authentic vertical 440:668 card proportions; got {:?}",
            app.stash_hover_size
        );

        // Searching by Viscera mod text must filter cleanly to that Viscera row
        app.search_query = "energy shield".to_string();
        let out_search = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        let search_texts = collect_texts(&out_search.shapes);
        assert!(
            search_texts.iter().any(|t| t.contains("1 Items Selected")),
            "Searching by Viscera implicit mod must match cleanly; saw: {:?}",
            search_texts
        );

        // Verify zero text overlap at minimum window size (1024x640) with gem pill + Viscera mod row
        app.search_query.clear();
        let min_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1024.0, 640.0),
                )),
                events: vec![egui::Event::PointerMoved(egui::pos2(0.0, 0.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        );
        let min_rects: Vec<(String, egui::Rect)> = min_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => {
                    let txt = t.galley.text().trim().to_string();
                    let r = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                    (!txt.is_empty() && r.width() > 1.0 && r.height() > 1.0).then_some((txt, r))
                }
                _ => None,
            })
            .collect();
        for i in 0..min_rects.len() {
            for j in (i + 1)..min_rects.len() {
                let ov = min_rects[i].1.intersect(min_rects[j].1);
                assert!(
                    ov.width() <= 2.0 || ov.height() <= 2.0,
                    "Text overlap at 1024x640 between {:?} ({:?}) and {:?} ({:?})",
                    min_rects[i].0,
                    min_rects[i].1,
                    min_rects[j].0,
                    min_rects[j].1
                );
            }
        }
    }

    #[test]
    fn stash_empty_state_shows_quota_advisory_with_zero_overlap() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        app.active_tab = NavTab::Inventory;

        let mut state = app.handle.state.lock().clone();
        state.config.tracked_tab_ids.clear();
        std::sync::Arc::make_mut(&mut state.items).clear();

        for size in [Vec2::new(1440.0, 900.0), Vec2::new(1024.0, 640.0)] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_inventory(ui, &state);
                    });
                },
            );
            let rects: Vec<(String, egui::Rect)> = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) => {
                        let txt = t.galley.text().trim().to_string();
                        let r = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                        (!txt.is_empty() && r.width() > 1.0 && r.height() > 1.0).then_some((txt, r))
                    }
                    _ => None,
                })
                .collect();
            assert!(
                rects
                    .iter()
                    .any(|(s, _)| s.contains("Select Stash Tabs to Query")),
                "Empty state title missing at {:?}",
                size
            );
            assert!(
                rects
                    .iter()
                    .any(|(s, _)| s.contains("Be advised that every checked tab")),
                "Quota advisory copy missing at {:?}",
                size
            );
            assert!(
                !rects.iter().any(|(s, _)| s.contains("-0.0c")),
                "Filtered Total must never show negative zero; saw {:?}",
                rects
            );
            for i in 0..rects.len() {
                for j in (i + 1)..rects.len() {
                    let ov = rects[i].1.intersect(rects[j].1);
                    assert!(
                        ov.width() <= 2.0 || ov.height() <= 2.0,
                        "Text overlap at {:?} between {:?} ({:?}) and {:?} ({:?})",
                        size,
                        rects[i].0,
                        rects[i].1,
                        rects[j].0,
                        rects[j].1
                    );
                }
            }
        }
    }

    #[test]
    fn custom_frameless_header_renders_logo_controls_and_resizes_cleanly() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        app.active_tab = NavTab::Overview;
        let state = app.handle.state.lock().clone();

        for size in [
            Vec2::new(1480.0, 940.0),
            Vec2::new(
                crate::config::MIN_WINDOW_WIDTH,
                crate::config::MIN_WINDOW_HEIGHT,
            ),
        ] {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &state);
                    app.handle_frameless_window_chrome(ctx);
                },
            );
            assert!(
                app.window_controls_rect.width() >= 96.0
                    && app.window_controls_rect.right() <= size.x,
                "Window controls must sit cleanly inside top-right header at {:?}; rect={:?}",
                size,
                app.window_controls_rect
            );
            // Verify vector SVG logo polygon + polyline shapes were emitted in the top-left header
            let has_logo_poly = out.shapes.iter().any(|cs| {
                matches!(&cs.shape, egui::Shape::Path(p) if !p.points.is_empty() && p.points[0].x < 60.0 && p.points[0].y < 60.0)
            });
            assert!(
                has_logo_poly,
                "Expected vector PoE Wealth SVG logo in top-left corner at {:?}",
                size
            );

            // Pixel-perfect header alignment checks:
            // - All 3 action buttons share the exact same cap-top (`<= 0.5px`)
            // - Descender-free Row 1 labels (`PoE Wealth`, `Sync Stash`, `League link`) share exact optical center Y (`<= 1.5px`)
            // - Row 2 items (character link, `[Quota ...]`) share exact optical center Y (`<= 1.5px`)
            let find_text_rect = |needle: &str| -> Option<egui::Rect> {
                out.shapes.iter().find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(cs.shape.visual_bounding_rect())
                    }
                    _ => None,
                })
            };
            let title_r = find_text_rect("PoE Wealth").expect("PoE Wealth header text");
            let league_r = find_text_rect(&state.config.league).expect("League link text");
            let prices_r = find_text_rect("Update Prices").expect("Update Prices text");
            let sync_char_r = find_text_rect("Sync Char").expect("Sync Char text");
            let sync_stash_r = find_text_rect("Sync Stash").expect("Sync Stash text");
            let char_r = (!state.config.character_name.is_empty())
                .then(|| find_text_rect(&state.config.character_name))
                .flatten()
                .or_else(|| find_text_rect("Select character"))
                .expect("Character link text");
            let quota_r = find_text_rect("[Quota").expect("Quota status text");

            assert!(
                (prices_r.top() - sync_stash_r.top()).abs() <= 0.5
                    && (sync_char_r.top() - sync_stash_r.top()).abs() <= 0.5
                    && (league_r.top() - sync_stash_r.top()).abs() <= 1.0,
                "Row 1 12px labels & buttons must share identical cap-top Y at {size:?}: league={}, prices={}, char={}, stash={}",
                league_r.top(),
                prices_r.top(),
                sync_char_r.top(),
                sync_stash_r.top()
            );
            assert!(
                (league_r.center().y - title_r.center().y).abs() <= 1.5,
                "Row 1 optical center misalignment at {size:?}: league cy={} vs PoE Wealth cy={}",
                league_r.center().y,
                title_r.center().y
            );
            assert!(
                (quota_r.center().y - char_r.center().y).abs() <= 1.5,
                "Row 2 vertical misalignment at {size:?}: quota cy={} vs char cy={}",
                quota_r.center().y,
                char_r.center().y
            );
            // Active sync state MUST render the animated 4px progress bar directly below the right block (`y=61..65`)
            let has_progress_bar = |shapes: &[egui::epaint::ClippedShape]| -> bool {
                shapes.iter().any(|cs| match &cs.shape {
                    egui::Shape::Rect(r) => {
                        r.rect.top() >= 59.0
                            && r.rect.bottom() <= 67.0
                            && r.rect.width() > 200.0
                            && r.rect.height() <= 6.0
                    }
                    _ => false,
                })
            };
            assert!(
                has_progress_bar(&out.shapes),
                "Progress bar must appear underneath status text while busy/syncing at {size:?}"
            );

            // Idle state MUST hide the progress bar completely
            let mut idle_state = state.clone();
            idle_state.busy_message = None;
            idle_state.sync_progress = None;
            idle_state.character_gear_loading = false;
            let idle_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &idle_state);
                },
            );
            assert!(
                !has_progress_bar(&idle_out.shapes),
                "Progress bar must be completely hidden while idle at {size:?}"
            );
        }

        // Verify clicking Close button (rightmost inside window_controls_rect) dispatches ViewportCommand::Close
        // without accidentally triggering StartDrag!
        let click_sz = Vec2::new(1280.0, 720.0);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let close_pos = egui::pos2(
            app.window_controls_rect.right() - 18.0,
            app.window_controls_rect.center().y,
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerMoved(close_pos)],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let out_click = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![
                    egui::Event::PointerButton {
                        pos: close_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: close_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let root_cmds = &out_click.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(
            root_cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Close)),
            "Clicking custom Close button must dispatch ViewportCommand::Close; got {:?}",
            root_cmds
        );
        assert!(
            !root_cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::StartDrag)),
            "Clicking Close button must NEVER fire StartDrag; got {:?}",
            root_cmds
        );

        // Verify dragging on a folder tab reorders `tab_order` & updates `window_geom.tab_order`
        // WITHOUT ever firing `ViewportCommand::StartDrag` (window drag is restricted to top command bar!)
        let out_tabs = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let overview_pos = out_tabs
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Overview" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Overview tab visible");
        let stash_pos = out_tabs
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Stash" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Stash tab visible");

        // Press on Overview tab and drag past Stash tab's center
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![
                    egui::Event::PointerMoved(overview_pos),
                    egui::Event::PointerButton {
                        pos: overview_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let drag_target = egui::pos2(stash_pos.x + 25.0, overview_pos.y);
        let out_drag = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerMoved(drag_target)],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let drag_cmds = &out_drag.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(
            !drag_cmds
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::StartDrag)),
            "Dragging a folder tab must NEVER drag the window; got {:?}",
            drag_cmds
        );
        assert_eq!(
            app.tab_order[0],
            NavTab::Inventory,
            "Dragging Overview past Stash must reorder Stash to slot 0; got {:?}",
            app.tab_order
        );
        assert_eq!(app.tab_order[1], NavTab::Overview);
        assert_eq!(
            app.window_geom.tab_order[0], "stash",
            "Updated tab order must sync directly into window_geom for config.ini persistence"
        );

        // Release drag cleanly, then verify edge cases:
        // 1) Dragging 2nd tab (Overview, idx 1) LEFT into 1st slot (Stash, idx 0)
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerButton {
                    pos: drag_target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        // Settle tab_x_smooth
        let mut settled_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                predicted_dt: 0.05,
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        for _ in 0..8 {
            settled_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ctx| app.render_top_panels(ctx, &state),
            );
        }
        let find_tab_pos = |out: &egui::FullOutput, label: &str| {
            out.shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.text().trim() == label => {
                        Some(cs.shape.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("tab visible")
        };
        let slot0_pos = find_tab_pos(&settled_out, "Stash");
        let slot1_pos = find_tab_pos(&settled_out, "Overview");
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![
                    egui::Event::PointerMoved(slot1_pos),
                    egui::Event::PointerButton {
                        pos: slot1_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerMoved(slot0_pos)],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        assert_eq!(
            app.tab_order[0],
            NavTab::Overview,
            "Dragging 2nd tab left onto 1st slot must place it at index 0; got {:?}",
            app.tab_order
        );

        // Release and verify edge case 2:
        // Dragging pre-last tab (Snapshots, idx 3) RIGHT onto last slot (Settings, idx 4)
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerButton {
                    pos: slot0_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        for _ in 0..8 {
            settled_out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                    predicted_dt: 0.05,
                    ..Default::default()
                },
                |ctx| app.render_top_panels(ctx, &state),
            );
        }
        let prelast_pos = find_tab_pos(&settled_out, "Character");
        let last_pos = find_tab_pos(&settled_out, "Settings");
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![
                    egui::Event::PointerMoved(prelast_pos),
                    egui::Event::PointerButton {
                        pos: prelast_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, click_sz)),
                events: vec![egui::Event::PointerMoved(last_pos)],
                ..Default::default()
            },
            |ctx| app.render_top_panels(ctx, &state),
        );
        assert_eq!(
            app.tab_order[5],
            NavTab::Character,
            "Dragging pre-last tab right onto last slot must place it at index 5; got {:?}",
            app.tab_order
        );
    }

    #[test]
    fn overview_last_snapshot_header_timer_price_note_and_snapshot_subtabs_work_cleanly() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        let mut state = app.handle.state.lock().clone();

        // Simulate a pure market-price loss snapshot (0 physical item changes, -158c)
        let last = std::sync::Arc::make_mut(&mut state.snapshots)
            .last_mut()
            .unwrap();
        last.delta_chaos = -158.0;
        last.deltas.clear();
        last.price_deltas = vec![crate::tracker::SnapshotPriceDelta {
            name: "Divine Orb".to_string(),
            category: "Currency".to_string(),
            quantity: 100,
            prev_unit_chaos: 190.9,
            curr_unit_chaos: 190.5,
            total_chaos: -40.0,
            icon: String::new(),
        }];

        let size = Vec2::new(1360.0, 760.0);
        let out_ov = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_overview(ui, &state);
                });
            },
        );
        let rects_ov: Vec<(String, egui::Rect)> = out_ov
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().trim().to_string(),
                    cs.shape.visual_bounding_rect(),
                )),
                _ => None,
            })
            .collect();
        let hdr_r = rects_ov
            .iter()
            .find(|(s, _)| s == "LAST SNAPSHOT")
            .map(|(_, r)| *r)
            .expect("LAST SNAPSHOT header visible");
        let age_r = rects_ov
            .iter()
            .find(|(s, _)| s.starts_with("taken "))
            .map(|(_, r)| *r)
            .expect("Last snapshot taken timer visible in header");
        assert!(
            (hdr_r.center().y - age_r.center().y).abs() <= 2.5 && age_r.left() > hdr_r.right(),
            "Taken timer must sit in the LAST SNAPSHOT card header row (hdr={:?}, age={:?})",
            hdr_r,
            age_r
        );
        assert!(
            rects_ov
                .iter()
                .any(|(s, _)| s.contains("Loss purely from price changes")),
            "Overview LAST SNAPSHOT card must explain pure price-change loss; saw: {:?}",
            rects_ov.iter().map(|(s, _)| s).collect::<Vec<_>>()
        );

        // Verify Snapshots view renders Item Flow + Price Changes sub-tabs and displays price shift rows
        state.busy_message = None;
        state.sync_progress = None;
        app.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
        let out_sn = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let texts_sn: Vec<String> = out_sn
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) => Some(t.galley.text().trim().to_string()),
                _ => None,
            })
            .collect();
        assert!(
            texts_sn.iter().any(|s| s == "Item Flow (0)")
                && texts_sn.iter().any(|s| s == "Price Changes (1)")
                && texts_sn.iter().any(|s| s == "Gear Upgrades (2)"),
            "Snapshots breakdown must display Item Flow, Price Changes, and Gear Upgrades sub-tabs; saw: {:?}",
            texts_sn
        );
        assert!(
            texts_sn.iter().any(|s| s == "Divine Orb")
                && texts_sn.iter().any(|s| s == "190.9c -> 190.5c"),
            "Price Changes sub-tab must display exact chaos before -> now unit prices for Divine Orb; saw: {:?}",
            texts_sn
        );
        assert!(
            texts_sn.iter().any(|s| s.starts_with("SQLite DB:")),
            "Snapshots top bar must display SQLite DB size next to Compact DB; saw: {:?}",
            texts_sn
        );

        // Verify `Compact DB`, `Reset Session`, and `Take Snapshot` buttons share identical
        // golden styling, identical font height, identical outer rect size (`112x24`), and even Y alignment!
        let mut snap_btn_rects: Vec<egui::Rect> = Vec::new();
        for lbl in ["Compact DB", "Reset Session", "Take Snapshot"] {
            let txt_shape = out_sn
                .shapes
                .iter()
                .find_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) if t.galley.text().trim() == lbl => Some(t),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing button label {lbl}"));
            let txt_center =
                egui::Rect::from_min_size(txt_shape.pos, txt_shape.galley.size()).center();
            assert_eq!(
                txt_shape.galley.job.sections[0].format.color, ACCENT_GOLD,
                "Button {lbl} must use golden ACCENT_GOLD text color"
            );
            let candidate_rects: Vec<egui::Rect> = out_sn
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Rect(r)
                        if r.rect.contains(txt_center) && r.rect.height() <= 40.0 =>
                    {
                        Some(r.rect)
                    }
                    _ => None,
                })
                .collect();
            let btn_rect = candidate_rects
                .into_iter()
                .find(|rc| (rc.height() - 24.0).abs() <= 2.5 && rc.width() >= 90.0 && rc.width() <= 140.0)
                .unwrap_or_else(|| {
                    let all_containing: Vec<egui::Rect> = out_sn
                        .shapes
                        .iter()
                        .filter_map(|cs| match &cs.shape {
                            egui::Shape::Rect(r) if r.rect.contains(txt_center) => Some(r.rect),
                            _ => None,
                        })
                        .collect();
                    panic!("Missing button rect around {lbl} (center={txt_center:?}); containing={all_containing:?}")
                });
            snap_btn_rects.push(btn_rect);
        }
        assert!(
            (snap_btn_rects[0].width() - snap_btn_rects[1].width()).abs() <= 0.5
                && (snap_btn_rects[1].width() - snap_btn_rects[2].width()).abs() <= 0.5
                && (snap_btn_rects[0].height() - snap_btn_rects[1].height()).abs() <= 0.5
                && (snap_btn_rects[1].height() - snap_btn_rects[2].height()).abs() <= 0.5
                && (snap_btn_rects[0].top() - snap_btn_rects[1].top()).abs() <= 0.5
                && (snap_btn_rects[1].top() - snap_btn_rects[2].top()).abs() <= 0.5,
            "All 3 Snapshots action buttons must have identical size & Y alignment: {:?}",
            snap_btn_rects
        );

        // Verify Gear Upgrades sub-tab renders both `This Snapshot` and `All History` cleanly
        // with zero text overlap even at minimum window size (1240x860)!
        app.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
        for all_hist in [false, true] {
            app.gear_upgrades_all_history = all_hist;
            let min_sz = Vec2::new(
                crate::config::MIN_WINDOW_WIDTH,
                crate::config::MIN_WINDOW_HEIGHT,
            );
            let out_gu = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, min_sz)),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
            let gu_rects: Vec<(String, egui::Rect)> = out_gu
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) => {
                        let txt = t.galley.text().trim().to_string();
                        let vis = cs.shape.visual_bounding_rect().intersect(cs.clip_rect);
                        (!txt.is_empty() && vis.width() > 1.0 && vis.height() > 1.0)
                            .then_some((txt, vis))
                    }
                    _ => None,
                })
                .collect();
            for i in 0..gu_rects.len() {
                for j in (i + 1)..gu_rects.len() {
                    let ov = gu_rects[i].1.intersect(gu_rects[j].1);
                    assert!(
                        ov.width() <= 2.0 || ov.height() <= 2.0,
                        "Text overlap in Snapshots Gear Upgrades (all_history={all_hist}): {:?} ({:?}) vs {:?} ({:?})",
                        gu_rects[i].0,
                        gu_rects[i].1,
                        gu_rects[j].0,
                        gu_rects[j].1
                    );
                }
            }
            let gu_joined: String = gu_rects
                .iter()
                .map(|(s, _)| s.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                gu_joined.contains("This Snapshot (2)")
                    && gu_joined.contains("All History (2)")
                    && gu_joined.contains("GEAR")
                    && gu_joined.contains("GEM")
                    && gu_joined.contains("Mageblood")
                    && gu_joined.contains("Penance Brand of Dissipation")
                    && gu_joined.contains("Replaced Headhunter"),
                "Missing expected Gear Upgrades rows (all_history={all_hist}); saw:\n{gu_joined}"
            );
        }
    }

    #[test]
    fn scrollbars_never_overlap_text_and_search_action_buttons_work_in_goals_and_stash() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        let mut state = app.handle.state.lock().clone();

        // 1. Verify Goals Search Dropdown scrollbar never overlaps row price text when scrollable
        {
            let prices_mut = std::sync::Arc::make_mut(&mut state.prices);
            for i in 0..14 {
                let name = format!("Mana-Infused Staff #{i}");
                prices_mut
                    .by_name
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(crate::pricing::PriceEntry {
                        name,
                        category: "ImbuedGem".to_string(),
                        variant: "Elemental Focus".to_string(),
                        chaos: 12_000.0 - (i as f64) * 300.0,
                        change_7d_pct: Some(2.0),
                        sparkline: vec![1.0, 2.0],
                    });
                prices_mut.total_entries += 1;
            }
        }
        app.ensure_goal_search_index(&state.prices);
        app.goal_search_query = "mana".to_string();
        app.update_goal_search_matches();
        assert!(app.goal_search_matches.len() >= 10);
        app.goal_search_open = true;
        app.goal_search_anchor = egui::pos2(24.0, 140.0);
        app.goal_search_width = 276.0;

        let mut last_popup_out = None;
        for frame in 0..4 {
            let out = ctx.run(
                egui::RawInput {
                    time: Some(frame as f64 * 0.1),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 760.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    app.render_goal_search_popup(ctx, &state);
                },
            );
            last_popup_out = Some(out);
        }
        let popup_out = last_popup_out.unwrap();
        let bar_rects: Vec<egui::Rect> = popup_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(rs)
                    if rs.rect.width() >= 3.0
                        && rs.rect.width() <= 7.0
                        && rs.rect.height() >= 20.0
                        && rs.fill.a() > 0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .collect();
        assert!(
            !bar_rects.is_empty(),
            "Scrollable Goals dropdown must paint a visible vertical scrollbar handle"
        );
        let bar_left = bar_rects
            .iter()
            .map(|r| r.left())
            .fold(f32::INFINITY, f32::min);
        for cs in &popup_out.shapes {
            if let egui::Shape::Text(t) = &cs.shape {
                let r = cs.shape.visual_bounding_rect();
                assert!(
                    r.right() <= bar_left - 2.0,
                    "Goals dropdown text {:?} (right={:.1}) overlaps scrollbar (left={:.1})",
                    t.galley.text(),
                    r.right(),
                    bar_left
                );
            }
        }

        // 2. Verify Snapshots Price Changes scrollbar never overlaps right-aligned chaos deltas
        let last_snap = std::sync::Arc::make_mut(&mut state.snapshots)
            .last_mut()
            .unwrap();
        last_snap.price_deltas = (0..26)
            .map(|i| crate::tracker::SnapshotPriceDelta {
                name: format!("Support Gem #{i}"),
                category: "SkillGem".to_string(),
                quantity: 2,
                prev_unit_chaos: 15.0 + i as f64,
                curr_unit_chaos: 19.2 + i as f64,
                total_chaos: 8.4 + i as f64 * 0.5,
                icon: String::new(),
            })
            .collect();
        app.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;

        let mut last_snap_out = None;
        for frame in 0..8 {
            let out = ctx.run(
                egui::RawInput {
                    time: Some(1.0 + frame as f64 * 0.1),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(1280.0, 640.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
            last_snap_out = Some(out);
        }
        let snap_out = last_snap_out.unwrap();
        let snap_bars: Vec<egui::Rect> = snap_out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(rs)
                    if rs.rect.left() > 900.0
                        && rs.rect.width() >= 3.0
                        && rs.rect.width() <= 7.5
                        && rs.rect.height() >= 24.0
                        && rs.fill.a() > 0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .collect();
        assert!(
            !snap_bars.is_empty(),
            "Overflowing Price Changes panel must render a vertical scrollbar"
        );
        let snap_bar_rect = snap_bars.iter().copied().reduce(|a, b| a.union(b)).unwrap();
        let mut checked_price_rows = 0usize;
        for cs in &snap_out.shapes {
            if let egui::Shape::Text(t) = &cs.shape {
                let r = cs.shape.visual_bounding_rect();
                if r.bottom() > snap_bar_rect.top()
                    && r.top() < snap_bar_rect.bottom()
                    && r.left() > 600.0
                {
                    if t.galley.text().contains('c') || t.galley.text().contains("div") {
                        checked_price_rows += 1;
                    }
                    assert!(
                        r.right() <= snap_bar_rect.left() - 2.0,
                        "Snapshots Price Changes text {:?} (right={:.1}) overlaps scrollbar (left={:.1})",
                        t.galley.text(),
                        r.right(),
                        snap_bar_rect.left()
                    );
                }
            }
        }
        assert!(
            checked_price_rows >= 5,
            "Expected multiple price-change rows inside scroll area, checked only {checked_price_rows}"
        );

        // 3. Verify Backspace (erase 1 char) and Clear (erase all) buttons work cleanly on both search bars
        let click_at =
            |ctx: &egui::Context, pos: egui::Pos2, t: f64, f: &mut dyn FnMut(&egui::Context)| {
                let events = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ];
                let _ = ctx.run(
                    egui::RawInput {
                        time: Some(t),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(600.0, 200.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| f(ctx),
                );
                let events_up = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ];
                let _ = ctx.run(
                    egui::RawInput {
                        time: Some(t + 0.05),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            Vec2::new(600.0, 200.0),
                        )),
                        events: events_up,
                        ..Default::default()
                    },
                    |ctx| f(ctx),
                );
            };

        let mut query = "Mageblood".to_string();
        let mut last_io: Option<SearchInputOutput> = None;
        let run_bar =
            |ctx: &egui::Context, q: &mut String, out_slot: &mut Option<SearchInputOutput>| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    *out_slot = Some(render_search_input_with_actions(
                        ui,
                        "test_search_bar",
                        q,
                        "Search...",
                        280.0,
                        28.0,
                    ));
                });
            };
        let _ = ctx.run(
            egui::RawInput {
                time: Some(3.0),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(600.0, 200.0),
                )),
                ..Default::default()
            },
            |ctx| run_bar(ctx, &mut query, &mut last_io),
        );
        let io = last_io.unwrap();
        assert!(io.outer_rect.contains(io.backspace_rect.center()));
        assert!(io.outer_rect.contains(io.clear_rect.center()));
        assert!(io.backspace_rect.right() < io.clear_rect.left());

        // Click backspace once: "Mageblood" -> "Magebloo"
        click_at(&ctx, io.backspace_rect.center(), 3.2, &mut |ctx| {
            run_bar(ctx, &mut query, &mut last_io);
        });
        assert_eq!(query, "Magebloo");

        // Click clear once: "Magebloo" -> ""
        click_at(&ctx, io.clear_rect.center(), 3.4, &mut |ctx| {
            run_bar(ctx, &mut query, &mut last_io);
        });
        assert_eq!(query, "");
    }

    #[test]
    fn onboarding_glow_disconnect_changelog_credits_and_league_badge_work() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        // Start unbound: verify onboarding prompt renders cleanly on Settings
        {
            let mut g = app.handle.state.lock();
            g.poesessid_configured = false;
            g.config.account_name.clear();
            g.config.tracked_tab_ids.clear();
            g.config.league = "SSF Covens".to_string();
            g.snapshots = std::sync::Arc::new(Vec::new());
            g.busy_message = None;
            assert!(!g.is_account_bound());
            assert!(!g.needs_first_sync_glow());
        }

        fn walk_shape_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for ch in v {
                        walk_shape_texts(ch, out);
                    }
                }
                _ => {}
            }
        }
        let collect_texts = |output: &egui::FullOutput| -> Vec<String> {
            let mut texts = Vec::new();
            for s in &output.shapes {
                walk_shape_texts(&s.shape, &mut texts);
            }
            texts
        };

        let run_frame = |app: &mut PoeWealthApp,
                         ctx: &egui::Context,
                         t: f64,
                         events: Vec<egui::Event>|
         -> egui::FullOutput {
            ctx.run(
                egui::RawInput {
                    time: Some(t),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(
                            crate::config::MIN_WINDOW_WIDTH,
                            crate::config::MIN_WINDOW_HEIGHT,
                        ),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let state = app.handle.state.lock().clone();
                    if state.account_reset_seq != app.last_account_reset_seq {
                        app.last_account_reset_seq = state.account_reset_seq;
                        app.switch_tab(NavTab::Settings);
                    } else if state.onboarding_jump_to_stash_seq != app.last_onboarding_jump_seq {
                        app.last_onboarding_jump_seq = state.onboarding_jump_to_stash_seq;
                        app.switch_tab(NavTab::Inventory);
                    }
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default().show(ctx, |ui| match app.active_tab {
                        NavTab::Settings => app.render_settings(ui, &state),
                        NavTab::Inventory => app.render_inventory(ui, &state),
                        _ => app.render_overview(ui, &state),
                    });
                    if app.changelog_open {
                        app.render_changelog_modal(ctx);
                    }
                    if app.credits_open {
                        app.render_credits_modal(ctx);
                    }
                    if app.privacy_open {
                        app.render_privacy_modal(ctx);
                    }
                },
            )
        };

        // 1. Unbound Settings view shows compact onboarding banner (never bloated!), aligned SSF COVENS badge, version, Credits, Privacy Policy, GitHub
        let out1 = run_frame(&mut app, &ctx, 1.0, Vec::new());
        let t1 = collect_texts(&out1);
        assert!(t1.iter().any(|s| s.contains("GET STARTED")));
        let auth_hdr_y = out1
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "ACCOUNT & AUTHENTICATION" => {
                    Some(t.pos.y)
                }
                _ => None,
            })
            .expect(
                "ACCOUNT & AUTHENTICATION card must be immediately visible below compact banner",
            );
        assert!(
            auth_hdr_y < 260.0,
            "Onboarding banner must stay compact (ACCOUNT & AUTHENTICATION rendered at y={auth_hdr_y})"
        );
        assert!(t1.iter().any(|s| s == "SSF Covens"));
        let ver_str = format!("v{}", crate::app_info::APP_VERSION);
        assert!(t1.contains(&ver_str));
        assert!(t1.iter().any(|s| s == "Credits"));
        assert!(t1.iter().any(|s| s == "Privacy Policy"));
        assert!(t1.iter().any(|s| s == "GitHub"));

        // Verify footer hyperlinks sit on the exact same vertical line as non-hyperlinked labels
        let footer_y = |needle: &str| -> f32 {
            out1.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == needle && t.pos.y > 400.0 => {
                        Some(t.pos.y)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("footer text '{needle}' not found"))
        };
        let base_footer_y = footer_y("PoE Wealth");
        for link in [ver_str.as_str(), "Credits", "Privacy Policy", "GitHub"] {
            let ly = footer_y(link);
            assert!(
                (ly - base_footer_y).abs() <= 0.5,
                "Footer hyperlink '{link}' misaligned vertically: y={ly} vs 'PoE Wealth' y={base_footer_y}"
            );
        }

        // 2. Bind account -> auto-jumps to Stash tab showing empty selection + GGG API QUOTA ADVISORY
        //    and hiding Non-empty button before any sync has populated local tab items.
        {
            let mut g = app.handle.state.lock();
            g.poesessid_configured = true;
            g.config.account_name = "Exile#0000".to_string();
            g.tab_item_counts = std::sync::Arc::new(HashMap::new());
            g.onboarding_jump_to_stash_seq += 1;
        }
        let out2 = run_frame(&mut app, &ctx, 1.2, Vec::new());
        assert_eq!(app.active_tab, NavTab::Inventory);
        let t2 = collect_texts(&out2);
        assert!(t2.iter().any(|s| s.contains("GGG API QUOTA ADVISORY")));
        assert!(
            !t2.iter().any(|s| s == "Non-empty"),
            "Non-empty button must stay hidden on first run when zero cached items exist"
        );

        // 3. Select tabs while DB has 0 snapshots -> Sync Stash glows golden, instant hover shows
        //    empty-DB notice, and clicking it switches immediately to Overview!
        {
            let mut g = app.handle.state.lock();
            g.config.tracked_tab_ids = vec!["t1".to_string()];
            assert!(g.needs_first_sync_glow());
        }
        let out3 = run_frame(&mut app, &ctx, 1.4, Vec::new());
        let sync_rect = out3
            .shapes
            .iter()
            .find_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    if t.galley.text() == "Sync Stash" {
                        return Some(egui::Rect::from_min_size(t.pos, t.galley.size()));
                    }
                }
                None
            })
            .expect("Sync Stash button text should render");
        let out3_hover = run_frame(
            &mut app,
            &ctx,
            1.41, // 10ms later — instant tooltip with zero 500ms delay!
            vec![egui::Event::PointerMoved(sync_rect.center())],
        );
        let t3h = collect_texts(&out3_hover);
        assert!(
            t3h.iter().any(|s| s.contains("NO LOCAL SNAPSHOTS IN DATABASE")),
            "Hovering glowing Sync Stash at {:?} must immediately show empty database notice; texts={:?}",
            sync_rect,
            t3h
        );

        // Click glowing Sync Stash -> immediately transitions to Overview
        let _ = run_frame(
            &mut app,
            &ctx,
            1.45,
            vec![
                egui::Event::PointerMoved(sync_rect.center()),
                egui::Event::PointerButton {
                    pos: sync_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            &ctx,
            1.50,
            vec![
                egui::Event::PointerMoved(sync_rect.center()),
                egui::Event::PointerButton {
                    pos: sync_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(
            app.active_tab,
            NavTab::Overview,
            "Clicking glowing first-run Sync Stash must jump straight to Overview"
        );

        // 4. Open Changelog (Changelog | Technical Review), Credits & Tabbed Privacy/Code-Signing modals cleanly
        app.changelog_open = true;
        let _ = run_frame(&mut app, &ctx, 1.6, Vec::new());
        let out_cl = run_frame(&mut app, &ctx, 1.8, Vec::new());
        let tcl = collect_texts(&out_cl);
        assert!(tcl.iter().any(|s| s == "Changelog"));
        assert!(tcl.iter().any(|s| s == "Technical Review"));
        let latest_ver_tag = format!("v{}", crate::app_info::CHANGELOG[0].version);
        let prev_ver_tag = format!("v{}", crate::app_info::CHANGELOG[1].version);
        assert!(tcl.iter().any(|s| s == &latest_ver_tag));
        assert!(tcl.iter().any(|s| s == &prev_ver_tag));
        // At rest (before scrolling), modal scrollbar alpha must be 0.0 (completely hidden)
        assert_eq!(
            app.modal_scroll_anims
                .get("changelog_modal_scroll")
                .map(|a| a.alpha)
                .unwrap_or(0.0),
            0.0,
            "Changelog scrollbar must stay hidden at rest before scrolling"
        );
        // Scroll inside Changelog -> scrollbar fades in cleanly in the 18px right gutter (never touching cards!)
        let cl_modal_rect = out_cl
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CANVAS
                        && r.stroke.color == ACCENT_GOLD_DIM
                        && r.rect.width() >= 500.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Changelog modal outer rect found");
        let cl_card_right = out_cl
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CARD
                        && r.rect.width() >= 450.0
                        && r.rect.left() >= cl_modal_rect.left()
                        && r.rect.right() <= cl_modal_rect.right() =>
                {
                    Some(r.rect.right())
                }
                _ => None,
            })
            .fold(0.0_f32, f32::max);
        let _ = run_frame(
            &mut app,
            &ctx,
            1.85,
            vec![
                egui::Event::PointerMoved(cl_modal_rect.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -80.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let out_cl_scroll = run_frame(&mut app, &ctx, 1.90, Vec::new());
        let active_alpha = app
            .modal_scroll_anims
            .get("changelog_modal_scroll")
            .map(|a| a.alpha)
            .unwrap_or(0.0);
        assert!(
            active_alpha > 0.1,
            "Changelog scrollbar must appear when scrolling (alpha={active_alpha})"
        );
        let sb_thumb = out_cl_scroll
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if (r.rect.width() - 4.0).abs() <= 0.5
                        && r.rect.height() >= 25.0
                        && r.rect.left() > cl_card_right =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .next()
            .expect("Gutter scrollbar pill must render between card right border and modal outer right border");
        assert!(
            sb_thumb.left() >= cl_card_right + 5.0
                && sb_thumb.right() <= cl_modal_rect.right() - 5.0,
            "Scrollbar must sit centered in the 18px right gutter: card_right={cl_card_right}, sb={:?}, modal_right={}",
            sb_thumb,
            cl_modal_rect.right()
        );
        // Pump realistic 60Hz frames until egui's smooth wheel momentum finishes settling
        let mut t_sim = 1.92_f64;
        for _ in 0..16 {
            t_sim += 0.016;
            let _ = run_frame(&mut app, &ctx, t_sim, Vec::new());
        }
        // Mid-fade (~0.35s after scroll settled): alpha must be partway between 0.0 and 1.0
        let _ = run_frame(&mut app, &ctx, t_sim + 0.35, Vec::new());
        let mid_alpha = app
            .modal_scroll_anims
            .get("changelog_modal_scroll")
            .map(|a| a.alpha)
            .unwrap_or(0.0);
        assert!(
            mid_alpha > 0.0 && mid_alpha < 1.0,
            "Changelog scrollbar should be mid-fade at +0.35s (alpha={mid_alpha})"
        );
        // Past HOLD + FADE (~0.70s after scroll settled): alpha returns cleanly to 0.0
        let _ = run_frame(&mut app, &ctx, t_sim + 0.70, Vec::new());
        assert_eq!(
            app.modal_scroll_anims
                .get("changelog_modal_scroll")
                .map(|a| a.alpha)
                .unwrap_or(1.0),
            0.0,
            "Changelog scrollbar must smoothly fade back to 0.0 after scrolling stops"
        );

        // Click the `Technical Review` folder sub-tab inside Changelog modal and verify engineering bullets render
        let tech_tab_rect = out_cl
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Technical Review" => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("Technical Review folder sub-tab should render");
        for (dt_off, pressed) in [(0.72, true), (0.74, false)] {
            let _ = run_frame(
                &mut app,
                &ctx,
                t_sim + dt_off,
                vec![
                    egui::Event::PointerMoved(tech_tab_rect.center()),
                    egui::Event::PointerButton {
                        pos: tech_tab_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(app.changelog_tab, ChangelogTab::TechnicalReview);
        let out_tech = run_frame(&mut app, &ctx, t_sim + 0.78, Vec::new());
        let t_tech = collect_texts(&out_tech);
        let expected_tech_bullet = crate::app_info::CHANGELOG[0].technical_review[0];
        let expected_tech_prefix = &expected_tech_bullet[..expected_tech_bullet.len().min(28)];
        assert!(
            t_tech.iter().any(|s| s.contains(expected_tech_prefix)),
            "Technical Review sub-tab must display engineering review bullets; saw {t_tech:?}"
        );
        app.changelog_tab = ChangelogTab::Changelog;

        app.changelog_open = false;
        app.credits_open = true;
        let _ = run_frame(&mut app, &ctx, t_sim + 0.80, Vec::new());
        let out_cr = run_frame(&mut app, &ctx, t_sim + 0.90, Vec::new());
        let tcr = collect_texts(&out_cr);
        assert!(tcr.iter().any(|s| s.contains("CREDITS")));
        assert!(tcr.iter().any(|s| s == "github.com/dwea0935/PoE-Wealth"));
        assert!(tcr.iter().any(|s| s == "pathofexile.com"));
        assert!(tcr.iter().any(|s| s == "poe.ninja"));
        assert!(tcr.iter().any(|s| s == "poedb.tw"));
        assert!(tcr.iter().any(|s| s == "Awakened PoE Trade"));
        assert!(tcr.iter().any(|s| s == "exljbris.com"));
        assert!(tcr.iter().any(|s| s.contains("does not aim to replace")));
        // Verify Credits renders uncropped with full disclaimer card inside the modal frame
        let cr_modal_rect = out_cr
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CANVAS
                        && r.stroke.color == ACCENT_GOLD_DIM
                        && r.rect.width() >= 500.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Credits modal outer rect found");
        let cr_disclaimer = out_cr
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == Color32::from_rgb(17, 20, 28) && r.rect.width() >= 450.0 =>
                {
                    Some((r.rect, cs.clip_rect))
                }
                _ => None,
            })
            .expect("Credits disclaimer card found");
        assert!(
            cr_disclaimer.1.bottom() >= cr_disclaimer.0.bottom() - 0.5
                && cr_disclaimer.0.bottom() <= cr_modal_rect.bottom() - 16.0,
            "Credits disclaimer card must be completely unclipped inside modal: card={:?}, clip={:?}, modal={:?}",
            cr_disclaimer.0,
            cr_disclaimer.1,
            cr_modal_rect
        );
        let poe_y = out_cr
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Path of Exile" => Some(t.pos.y),
                _ => None,
            })
            .expect("Path of Exile credit link found");
        let ggg_y = out_cr
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "by Grinding Gear Games" => {
                    Some(t.pos.y)
                }
                _ => None,
            })
            .expect("by Grinding Gear Games label found");
        assert!(
            (poe_y - ggg_y).abs() <= 0.5,
            "Credits hyperlink misaligned with author label: Path of Exile y={poe_y} vs author y={ggg_y}"
        );

        app.credits_open = false;
        app.privacy_open = true;
        app.policy_tab = PolicyTab::Privacy;
        let _ = run_frame(&mut app, &ctx, 3.55, Vec::new());
        let out_pr = run_frame(&mut app, &ctx, 3.65, Vec::new());
        let tpr = collect_texts(&out_pr);
        assert!(tpr.iter().any(|s| s == "Privacy Policy"));
        assert!(tpr.iter().any(|s| s == "Code Signing"));
        assert!(tpr.iter().any(|s| s == "PRIVACY.md"));
        assert!(tpr.iter().any(|s| s == "CODE_SIGNING.md"));
        assert!(tpr.iter().any(|s| s == "LOCAL-FIRST & ZERO TELEMETRY"));
        assert!(tpr.iter().any(|s| s.contains("pathofexile.com")));
        assert!(
            tpr.iter().any(|s| s.contains("Disconnect Account")),
            "All 4 Privacy Policy sections must fit cleanly inside the modal at MIN_WINDOW height without clipping"
        );

        // Verify pixel-exact alignment: top BG_RAIL tab strip right edge == outer modal golden border right edge,
        // and the summary card has symmetric left/right margins inside the modal.
        let modal_outer_rect = out_pr
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CANVAS
                        && r.stroke.color == ACCENT_GOLD_DIM
                        && r.rect.width() >= 500.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Policy modal outer frame rect found");
        let strip_rect = out_pr
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_RAIL
                        && r.rect.width() >= 500.0
                        && r.rect.left() >= modal_outer_rect.left() - 2.0
                        && r.rect.top() >= modal_outer_rect.top() - 2.0
                        && r.rect.height() < 60.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Policy modal top BG_RAIL tab strip rect found");
        assert!(
            (modal_outer_rect.right() - strip_rect.right()).abs() <= 1.5,
            "Policy modal top tab strip misaligned on right edge: modal_right={} vs strip_right={}",
            modal_outer_rect.right(),
            strip_rect.right()
        );
        let sum_card_rect = out_pr
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CARD
                        && r.stroke.color == ACCENT_GOLD_DIM
                        && r.rect.width() >= 450.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Policy modal summary card rect found");
        let left_inset = sum_card_rect.left() - modal_outer_rect.left();
        let right_inset = modal_outer_rect.right() - sum_card_rect.right();
        assert!(
            (left_inset - right_inset).abs() <= 2.0,
            "Policy modal cards must have symmetric left/right margins: left={left_inset} vs right={right_inset}"
        );

        // Click the Code Signing folder tab inside the modal to switch tabs live
        let cs_tab_rect = out_pr
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Code Signing" => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("Code Signing folder tab should render");
        let _ = run_frame(
            &mut app,
            &ctx,
            3.75,
            vec![
                egui::Event::PointerMoved(cs_tab_rect.center()),
                egui::Event::PointerButton {
                    pos: cs_tab_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            &ctx,
            3.80,
            vec![
                egui::Event::PointerMoved(cs_tab_rect.center()),
                egui::Event::PointerButton {
                    pos: cs_tab_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.policy_tab, PolicyTab::CodeSigning);
        let _ = run_frame(&mut app, &ctx, 3.85, Vec::new());
        let out_cs = run_frame(&mut app, &ctx, 3.95, Vec::new());
        let tcs = collect_texts(&out_cs);
        assert!(tcs.iter().any(|s| s == "SIGNPATH FOUNDATION CODE SIGNING"));
        assert!(tcs.iter().any(|s| s == "1. Signing Scope"));
        assert!(tcs.iter().any(|s| s == "PRIVACY.md"));
        assert!(tcs.iter().any(|s| s == "CODE_SIGNING.md"));

        // Switch BACK to Privacy Policy tab: modal must expand right back to its full height
        // (never stay stuck at Code Signing's shorter height with scrolling!)
        let pr_tab_rect = out_cs
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Privacy Policy" => {
                    Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("Privacy Policy folder tab should render");
        let _ = run_frame(
            &mut app,
            &ctx,
            4.00,
            vec![
                egui::Event::PointerMoved(pr_tab_rect.center()),
                egui::Event::PointerButton {
                    pos: pr_tab_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut app,
            &ctx,
            4.05,
            vec![
                egui::Event::PointerMoved(pr_tab_rect.center()),
                egui::Event::PointerButton {
                    pos: pr_tab_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(app.policy_tab, PolicyTab::Privacy);
        let _ = run_frame(&mut app, &ctx, 4.10, Vec::new());
        let out_pr_back = run_frame(&mut app, &ctx, 4.15, Vec::new());
        let tpr_back = collect_texts(&out_pr_back);
        assert!(
            tpr_back.iter().any(|s| s.contains("Disconnect Account")),
            "Switching Code Signing -> Privacy Policy must keep all 4 sections visible without collapsing height"
        );
        let modal_back_rect = out_pr_back
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Rect(r)
                    if r.fill == BG_CANVAS
                        && r.stroke.color == ACCENT_GOLD_DIM
                        && r.rect.width() >= 500.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("Privacy modal rect after round-trip switch found");
        assert!(
            (modal_back_rect.height() - modal_outer_rect.height()).abs() <= 2.0,
            "Privacy Policy modal shrank after switching tabs: initial_h={} vs after_h={}",
            modal_outer_rect.height(),
            modal_back_rect.height()
        );

        // 5. Account reset sequence jumps back cleanly to Settings
        app.privacy_open = false;
        {
            let mut g = app.handle.state.lock();
            g.poesessid_configured = false;
            g.config.account_name.clear();
            g.account_reset_seq += 1;
        }
        let _ = run_frame(&mut app, &ctx, 4.30, Vec::new());
        assert_eq!(app.active_tab, NavTab::Settings);
    }

    #[test]
    fn virtualized_snapshots_3000_rows_suppresses_drag_spam_and_renders_lru_archive() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.active_tab = NavTab::Snapshots;

        let mut state = app.handle.state.lock().clone();
        let t_now = Utc::now();
        let mut snaps = Vec::with_capacity(3_000);
        for i in 1..=3_000_i64 {
            let age_hours = (3_000 - i) * 3;
            let tier = if age_hours >= 24 * 180 {
                3
            } else if age_hours >= 24 * 30 {
                2
            } else if age_hours >= 24 * 7 {
                1
            } else {
                0
            };
            snaps.push(crate::tracker::EconomySnapshot {
                id: i,
                timestamp: t_now - chrono::Duration::hours(age_hours),
                duration_secs: if i == 1 { 0 } else { 10_800 },
                total_chaos: 10_000.0 + (i as f64) * 5.0,
                delta_chaos: if i == 1 { 0.0 } else { 380.0 },
                divine_chaos: 190.0,
                stash_chaos: 10_000.0 + (i as f64) * 5.0,
                backpack_chaos: 0.0,
                item_count: 80,
                trigger_kind: "auto".to_string(),
                archive_tier: tier,
                flow_count: 3,
                price_count: 2,
                deltas: Vec::new(),
                price_deltas: Vec::new(),
                build_character: String::new(),
                build_chaos: 0.0,
                build_delta_chaos: 0.0,
                gear_chaos: 0.0,
                gems_chaos: 0.0,
                gear_events: Vec::new(),
            });
        }
        state.snapshots = std::sync::Arc::new(snaps);
        let size = Vec2::new(1280.0, 800.0);

        fn count_x_buttons(shapes: &[egui::epaint::ClippedShape]) -> usize {
            fn walk(shape: &egui::Shape, cnt: &mut usize) {
                match shape {
                    egui::Shape::Text(t) if t.galley.text().trim() == "x" => *cnt += 1,
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk(s, cnt);
                        }
                    }
                    _ => {}
                }
            }
            let mut cnt = 0;
            for cs in shapes {
                walk(&cs.shape, &mut cnt);
            }
            cnt
        }

        // 1. Top of list (hot <7d snapshots): virtualized `show_rows` renders ONLY the visible viewport (~15-24 rows), NOT 3,000!
        let out_top = ctx.run(
            egui::RawInput {
                time: Some(1.0),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let rendered_rows = count_x_buttons(&out_top.shapes);
        assert!(
            (10..=30).contains(&rendered_rows),
            "Virtualized show_rows must paint only visible viewport rows out of 3,000; painted {rendered_rows}"
        );
        assert!(
            cmd_rx.try_recv().is_err(),
            "Hot <7d top viewport must trigger ZERO archive decompression queries"
        );

        // 2. Simulate continuous rapid scrollbar dragging across the entire 3,000-row year-old history:
        // While primary pointer is held down / viewport is moving, ZERO decompression requests may fire!
        let drag_pos = egui::pos2(600.0, 400.0);
        for (step, off_y) in [4_000.0_f32, 18_000.0, 48_000.0, 86_000.0, 118_000.0]
            .into_iter()
            .enumerate()
        {
            if let Some(sf) = app.scroll_feels.get_mut("snapshots_list") {
                sf.offset_y = off_y;
                sf.target_y = off_y;
                sf.initialized = true;
            }
            let mut events = vec![egui::Event::PointerMoved(drag_pos)];
            if step == 0 {
                events.push(egui::Event::PointerButton {
                    pos: drag_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            // Also inject wheel scrolling while pointer is down / moving rapidly (< 120ms steps)
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -off_y),
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(1.02 + step as f64 * 0.03),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
            assert!(
                cmd_rx.try_recv().is_err(),
                "Active scrollbar drag at step {step} (offset={off_y}) must NOT spam decompression requests!"
            );
        }

        // 3. Release pointer and let viewport settle for >= 120ms -> dispatches ONE bounded prefetch batch (<= 8 rows)
        let _ = ctx.run(
            egui::RawInput {
                time: Some(1.20),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerButton {
                    pos: drag_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let settle_t = app.snap_scroll_changed_at + 0.16;
        let _ = ctx.run(
            egui::RawInput {
                time: Some(settle_t),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let cmd = cmd_rx
            .try_recv()
            .expect("Settled archived viewport must dispatch one bounded prefetch batch");
        match cmd {
            TrackerCommand::RequestArchivedSnapshotDetails { requests, .. } => {
                assert!(
                    !requests.is_empty() && requests.len() <= 8,
                    "Settled prefetch batch must be capped to <= 8 rows; got {}",
                    requests.len()
                );
            }
            other => panic!("Expected RequestArchivedSnapshotDetails, got {:?}", other),
        }
        // Stationary settled frame must NOT re-send duplicate queries (0% idle DB polling)
        let _ = ctx.run(
            egui::RawInput {
                time: Some(settle_t + 0.20),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        assert!(
            cmd_rx.try_recv().is_err(),
            "Stationary settled viewport must send zero duplicate prefetch commands"
        );

        // 4. Selecting a decompressed Tier-3 (180d+) snapshot from SnapshotArchiveLru renders full Item Flow cleanly
        std::sync::Arc::make_mut(&mut state.archived_detail_cache).insert(
            5,
            std::sync::Arc::new(crate::tracker::ArchivedSnapshotPayload {
                deltas: vec![
                    crate::tracker::SnapshotItemDelta {
                        name: "Mirror Shard".to_string(),
                        category: "Currency".to_string(),
                        quantity: 2,
                        unit_chaos: 1900.0,
                        total_chaos: 3800.0,
                        icon: String::new(),
                    },
                    crate::tracker::SnapshotItemDelta {
                        name: "Divine Orb".to_string(),
                        category: "Currency".to_string(),
                        quantity: 4,
                        unit_chaos: 190.0,
                        total_chaos: 760.0,
                        icon: String::new(),
                    },
                    crate::tracker::SnapshotItemDelta {
                        name: "Containment Scarab".to_string(),
                        category: "Scarab".to_string(),
                        quantity: -3,
                        unit_chaos: 95.0,
                        total_chaos: -285.0,
                        icon: String::new(),
                    },
                ],
                price_deltas: vec![
                    crate::tracker::SnapshotPriceDelta {
                        name: "Mageblood".to_string(),
                        category: "Unique Accessory".to_string(),
                        quantity: 1,
                        prev_unit_chaos: 38_000.0,
                        curr_unit_chaos: 39_500.0,
                        total_chaos: 1_500.0,
                        icon: String::new(),
                    },
                    crate::tracker::SnapshotPriceDelta {
                        name: "Headhunter".to_string(),
                        category: "Unique Accessory".to_string(),
                        quantity: 1,
                        prev_unit_chaos: 12_000.0,
                        curr_unit_chaos: 11_600.0,
                        total_chaos: -400.0,
                        icon: String::new(),
                    },
                ],
            }),
        );
        app.selected_snapshot_id = Some(5);
        app.snap_dissolve = PanelDissolve::default();
        app.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
        let out_sel = ctx.run(
            egui::RawInput {
                time: Some(settle_t + 0.35),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let mut texts = Vec::new();
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect(s, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &out_sel.shapes {
            collect(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t == "Mirror Shard"),
            "Decompressed Tier-3 archived item delta must render in right breakdown pane; saw {:?}",
            texts
        );
        assert!(texts.iter().any(|t| t == "Item Flow (3)"));
        assert!(texts.iter().any(|t| t == "Price Changes (2)"));
    }

    #[test]
    fn suspicious_price_spike_strip_renders_7d_graph_and_stash_badges_with_zero_overlap() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;

        let mut state = app.handle.state.lock().clone();
        let item_key = "v2|deafening essence of scorn|ft5".to_string();
        state.pending_price_spikes = std::sync::Arc::new(vec![crate::tracker::PendingPriceSpike {
            item_key: item_key.clone(),
            name: "Deafening Essence of Scorn".to_string(),
            variant_label: String::new(),
            category: "Essence".to_string(),
            icon: String::new(),
            quantity: 1,
            historic_unit_chaos: 3.6,
            spiked_unit_chaos: 74_131.0,
            stack_jump_chaos: 74_127.4,
            graph_slots: vec![None, None, None, None, None, None, Some(0.0)],
            change_7d_pct: Some(0.0),
            active_trade_days: 1,
            reason_summary: "Low liquidity (1/7 days traded on poe.ninja)".to_string(),
        }]);
        let badge_k =
            crate::tracker::spike_badge_lookup_key("Deafening Essence of Scorn", "Essence", "");
        let mut badges = HashMap::new();
        badges.insert(
            badge_k,
            crate::tracker::ItemSpikeBadge {
                item_key: item_key.clone(),
                is_pending: true,
                historic_unit_chaos: 3.6,
                spiked_unit_chaos: 74_131.0,
                stack_jump_chaos: 74_127.4,
            },
        );
        state.active_spike_badges = std::sync::Arc::new(badges);
        std::sync::Arc::make_mut(&mut state.items).push(crate::tracker::PricedItemRow {
            name: "Deafening Essence of Scorn".to_string(),
            base_type: "Deafening Essence of Scorn".to_string(),
            category: "Essence".to_string(),
            source_tab: "Currency".to_string(),
            tab_id: "t1".to_string(),
            quantity: 1,
            unit_chaos: 3.6,
            total_chaos: 3.6,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
            frame_type: 5,
            links: 0,
            ilvl: 0,
            corrupted: false,
            identified: true,
            gem_level: None,
            gem_quality: None,
            map_tier: None,
            map_hint: None,
            variant_label: String::new(),
            icon: String::new(),
            tooltip: crate::poe_api::ItemTooltipData::default(),
        });

        // 1. Verify Overview, Snapshots, and Stash render the inline check-gate & SPIKE ? badge cleanly
        //    across both 1440x900 and minimum 1024x640 with ZERO text overlap!
        for tab in [NavTab::Overview, NavTab::Snapshots, NavTab::Inventory] {
            app.active_tab = tab;
            for size in [Vec2::new(1440.0, 900.0), Vec2::new(1024.0, 640.0)] {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| match tab {
                            NavTab::Overview => app.render_overview(ui, &state),
                            NavTab::Snapshots => app.render_snapshots(ui, &state),
                            NavTab::Inventory => app.render_inventory(ui, &state),
                            _ => unreachable!(),
                        });
                    },
                );
                let mut rects: Vec<(String, egui::Rect)> = Vec::new();
                fn gather(
                    shape: &egui::Shape,
                    clip: egui::Rect,
                    out: &mut Vec<(String, egui::Rect)>,
                ) {
                    match shape {
                        egui::Shape::Text(t) => {
                            let txt = t.galley.text().trim().to_string();
                            let r = shape.visual_bounding_rect().intersect(clip);
                            if !txt.is_empty() && r.width() > 1.0 && r.height() > 1.0 {
                                out.push((txt, r));
                            }
                        }
                        egui::Shape::Vec(v) => {
                            for s in v {
                                gather(s, clip, out);
                            }
                        }
                        _ => {}
                    }
                }
                for cs in &out.shapes {
                    gather(&cs.shape, cs.clip_rect, &mut rects);
                }
                for i in 0..rects.len() {
                    for j in (i + 1)..rects.len() {
                        let ov = rects[i].1.intersect(rects[j].1);
                        assert!(
                            ov.width() <= 2.0 || ov.height() <= 2.0,
                            "Text overlap on {tab:?} at {size:?} between {:?} ({:?}) and {:?} ({:?})",
                            rects[i].0,
                            rects[i].1,
                            rects[j].0,
                            rects[j].1
                        );
                    }
                }
                if matches!(tab, NavTab::Overview | NavTab::Snapshots) {
                    assert!(
                        rects.iter().any(|(s, _)| s == "Confirm Organic"),
                        "Confirm Organic button must render on {tab:?} at {size:?}"
                    );
                    assert!(
                        rects.iter().any(|(s, _)| s == "Keep Historic"),
                        "Keep Historic button must render on {tab:?} at {size:?}"
                    );
                    assert!(
                        rects.iter().any(|(s, _)| s == "1/7 days"),
                        "7-day active trade days readout must render on {tab:?} at {size:?}"
                    );
                } else {
                    assert!(
                        rects.iter().any(|(s, _)| s == "SPIKE ?"),
                        "SPIKE ? badge must render on Stash row at {size:?}"
                    );
                }
            }
        }

        // 2. Clicking `Keep Historic` on Snapshots dispatches `ResolvePriceSpike { confirm_organic: false }`
        app.active_tab = NavTab::Snapshots;
        let sz = Vec2::new(1280.0, 800.0);
        let out_snap = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let keep_pos = out_snap
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Keep Historic" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Keep Historic button found");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(keep_pos),
                        egui::Event::PointerButton {
                            pos: keep_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
        }
        match cmd_rx
            .try_recv()
            .expect("Keep Historic must dispatch command")
        {
            TrackerCommand::ResolvePriceSpike {
                item_key: k,
                confirm_organic,
            } => {
                assert_eq!(k, item_key);
                assert!(!confirm_organic);
            }
            other => panic!("Expected ResolvePriceSpike, got {other:?}"),
        }
    }

    #[test]
    fn uniform_integral_chart_area_has_zero_shading_creases_and_larger_currency_icons() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        let mut state = app.handle.state.lock().clone();
        let t0 = Utc::now() - chrono::Duration::hours(6);
        // Include flat plateaus, rapid vertical step at 12:07 (two points 1s apart), peak, and steep descent
        state.net_worth_history = std::sync::Arc::new(vec![
            NetWorthPoint {
                timestamp: t0,
                total_chaos: 72000.0,
                stash_chaos: 72000.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 400,
            },
            NetWorthPoint {
                timestamp: t0 + chrono::Duration::hours(2),
                total_chaos: 71900.0,
                stash_chaos: 71900.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 402,
            },
            NetWorthPoint {
                timestamp: t0 + chrono::Duration::hours(3),
                total_chaos: 74800.0,
                stash_chaos: 74800.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 410,
            },
            NetWorthPoint {
                timestamp: t0 + chrono::Duration::hours(3) + chrono::Duration::seconds(1),
                total_chaos: 75800.0,
                stash_chaos: 75800.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 412,
            },
            NetWorthPoint {
                timestamp: t0 + chrono::Duration::hours(4),
                total_chaos: 76000.0,
                stash_chaos: 76000.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 415,
            },
            NetWorthPoint {
                timestamp: t0 + chrono::Duration::hours(6),
                total_chaos: 73000.0,
                stash_chaos: 73000.0,
                backpack_chaos: 0.0,
                divine_chaos: 200.0,
                item_count: 390,
            },
        ]);

        // Inject currency textures and test at normal 1024px window width (where icons previously shrank to 14-15px!)
        for pair in default_currency_rate_pairs() {
            let bu = state.prices.currency_icon_url(&pair.base);
            let qu = state.prices.currency_icon_url(&pair.quote);
            app.icons.insert_test_texture(&ctx, &bu, 64, 64);
            app.icons.insert_test_texture(&ctx, &qu, 64, 64);
        }

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1024.0, 720.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(Margin::symmetric(20, 16)))
                    .show(ctx, |ui| {
                        app.render_overview(ui, &state);
                    });
            },
        );

        let expected_fill =
            Color32::from_rgba_unmultiplied(ACCENT_GOLD.r(), ACCENT_GOLD.g(), ACCENT_GOLD.b(), 30);
        let mut found_integral_mesh = false;
        let mut icon_widths = Vec::new();
        fn inspect_shapes(
            shape: &egui::Shape,
            expected_fill: Color32,
            found_mesh: &mut bool,
            icon_widths: &mut Vec<f32>,
        ) {
            match shape {
                egui::Shape::Mesh(m)
                    if m.texture_id == egui::TextureId::Managed(0)
                        && m.vertices.len() >= 6
                        && m.vertices.iter().all(|v| v.color == expected_fill) =>
                {
                    *found_mesh = true;
                    // Every triangle must have strictly non-zero positive X span (zero overlapping vertical step triangles)
                    for i in (0..m.indices.len()).step_by(3) {
                        let xs = [
                            m.vertices[m.indices[i] as usize].pos.x,
                            m.vertices[m.indices[i + 1] as usize].pos.x,
                            m.vertices[m.indices[i + 2] as usize].pos.x,
                        ];
                        let min_x = xs.into_iter().fold(f32::INFINITY, f32::min);
                        let max_x = xs.into_iter().fold(f32::NEG_INFINITY, f32::max);
                        assert!(
                            max_x - min_x >= 0.05,
                            "Degenerate zero-width triangle emitted at rapid snapshot step"
                        );
                    }
                }
                egui::Shape::Mesh(m)
                    if m.texture_id != egui::TextureId::Managed(0) && m.vertices.len() == 4 =>
                {
                    let min_x = m
                        .vertices
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::INFINITY, f32::min);
                    let max_x = m
                        .vertices
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::NEG_INFINITY, f32::max);
                    icon_widths.push(max_x - min_x);
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        inspect_shapes(s, expected_fill, found_mesh, icon_widths);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            inspect_shapes(
                &cs.shape,
                expected_fill,
                &mut found_integral_mesh,
                &mut icon_widths,
            );
        }
        assert!(
            found_integral_mesh,
            "Expected Net Worth History chart to render uniform integral mesh with zero shading variance"
        );
        assert!(
            icon_widths.iter().filter(|&&w| w >= 20.5).count() >= 6,
            "Expected all 6 Currency Rates icons at 1024px window width to render at >= 21px, got widths: {:?}",
            icon_widths
        );
    }

    #[test]
    fn snapshots_price_changes_revert_spike_button_dispatches_command() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;

        let mut state = app.handle.state.lock().clone();
        state.snapshots = std::sync::Arc::new(vec![crate::tracker::EconomySnapshot {
            id: 68,
            timestamp: Utc::now(),
            duration_secs: 1800,
            total_chaos: 197_601.0,
            delta_chaos: 100_938.0,
            divine_chaos: 204.5,
            stash_chaos: 197_601.0,
            backpack_chaos: 0.0,
            item_count: 500,
            trigger_kind: "auto".to_string(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 0,
            price_count: 1,
            deltas: Vec::new(),
            price_deltas: vec![crate::tracker::SnapshotPriceDelta {
                name: "Lucky Connections".to_string(),
                category: "Div Card".to_string(),
                quantity: 5,
                prev_unit_chaos: 0.0,
                curr_unit_chaos: 20_449.0,
                total_chaos: 102_245.0,
                icon: String::new(),
            }],
            gear_events: Vec::new(),
        }]);
        app.selected_snapshot_id = Some(68);
        app.snap_dissolve = PanelDissolve::default();

        let sz = Vec2::new(1280.0, 820.0);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let mut btn_pos = None;
        fn find_revert_btn(shape: &egui::Shape, found: &mut Option<egui::Pos2>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "Revert Spike" => {
                    *found = Some(shape.visual_bounding_rect().center());
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find_revert_btn(s, found);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            find_revert_btn(&cs.shape, &mut btn_pos);
        }
        let pos = btn_pos.expect("Expected Revert Spike button on +500 div Lucky Connections row");

        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
        }

        match cmd_rx
            .try_recv()
            .expect("Revert Spike click must dispatch command")
        {
            TrackerCommand::RevertSnapshotPriceSpike {
                snapshot_id,
                item_name,
            } => {
                assert_eq!(snapshot_id, 68);
                assert_eq!(item_name, "Lucky Connections");
            }
            other => panic!("Expected RevertSnapshotPriceSpike, got {other:?}"),
        }
    }

    #[test]
    fn snapshots_price_changes_filtered_spikes_banner_switches_and_renders_audit_rows() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        app.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;

        let mut state = app.handle.state.lock().clone();
        state.snapshots = std::sync::Arc::new(vec![crate::tracker::EconomySnapshot {
            id: 72,
            timestamp: Utc::now(),
            duration_secs: 1800,
            total_chaos: 96_685.0,
            delta_chaos: 1_329.0,
            divine_chaos: 204.5,
            stash_chaos: 96_685.0,
            backpack_chaos: 0.0,
            item_count: 480,
            trigger_kind: "auto".to_string(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 0,
            price_count: 0,
            deltas: Vec::new(),
            price_deltas: Vec::new(),
            gear_events: Vec::new(),
        }]);
        let mut spike_map = HashMap::new();
        spike_map.insert(
            72_i64,
            vec![crate::db::SnapshotFilteredSpike {
                name: "Lucky Connections".to_string(),
                category: "DivinationCard".to_string(),
                quantity: 5,
                raw_unit_chaos: 20_450.0,
                safe_unit_chaos: 0.7,
                avoided_chaos: 102_246.5,
                action_kind: "card_cap".to_string(),
                reason: "Capped via Divination Card turn-in reward (20x Orb of Fusing / 7 cards)"
                    .to_string(),
                icon: String::new(),
            }],
        );
        state.filtered_spikes_by_snapshot = std::sync::Arc::new(spike_map);
        app.selected_snapshot_id = Some(72);
        app.snap_dissolve = PanelDissolve::default();

        let sz = Vec2::new(1280.0, 820.0);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );

        let mut texts = Vec::new();
        let mut inspect_pos = None;
        fn collect_shapes(
            shape: &egui::Shape,
            texts: &mut Vec<String>,
            inspect_pos: &mut Option<egui::Pos2>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    let s = t.galley.text().trim().to_string();
                    if s == "Inspect ->" {
                        *inspect_pos = Some(shape.visual_bounding_rect().center());
                    }
                    texts.push(s);
                }
                egui::Shape::Vec(v) => {
                    for sub in v {
                        collect_shapes(sub, texts, inspect_pos);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_shapes(&cs.shape, &mut texts, &mut inspect_pos);
        }

        assert!(
            texts.iter().any(|s| s == "Market Shifts (0)")
                && texts.iter().any(|s| s == "Filtered Spikes (1)")
                && texts
                    .iter()
                    .any(|s| s.contains("Spotted speculative API price on Lucky Connections")),
            "Default Market Shifts view must show Filtered Spikes (1) pill and notice strip; saw: {:?}",
            texts
        );
        let pos = inspect_pos.expect("Expected clickable Inspect -> notice banner");

        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            );
        }
        assert!(
            app.price_changes_show_filtered,
            "Clicking notice strip must switch Price Changes to Filtered Spikes view"
        );

        let out_filtered = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let mut filtered_texts = Vec::new();
        let mut dummy_pos = None;
        for cs in &out_filtered.shapes {
            collect_shapes(&cs.shape, &mut filtered_texts, &mut dummy_pos);
        }
        assert!(
            filtered_texts.iter().any(|s| s == "CARD TURN-IN CAP")
                && filtered_texts.iter().any(|s| s.contains("avoided"))
                && filtered_texts
                    .iter()
                    .any(|s| s.contains("20x Orb of Fusing / 7 cards")),
            "Filtered Spikes view must render cap badge, avoided bloat, and turn-in reason; saw: {:?}",
            filtered_texts
        );
    }

    #[test]
    fn search_input_placeholder_uses_low_opacity_italic_font_and_fades_out_on_focus() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut query = String::new();
        let hint = "Search item (e.g. Mageblood)...";
        let sz = Vec2::new(600.0, 120.0);
        let mut box_rect = egui::Rect::NOTHING;

        let out_idle = ctx.run(
            egui::RawInput {
                time: Some(0.0),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let io = render_search_input_with_actions(
                        ui,
                        "goal_search_input_test",
                        &mut query,
                        hint,
                        320.0,
                        28.0,
                    );
                    box_rect = io.outer_rect;
                });
            },
        );

        fn find_hint_shape(
            shape: &egui::Shape,
            hint: &str,
            found: &mut Option<(Color32, egui::FontFamily)>,
        ) {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == hint => {
                    let col = t
                        .override_text_color
                        .unwrap_or(t.galley.job.sections[0].format.color);
                    let fam = t.galley.job.sections[0].format.font_id.family.clone();
                    *found = Some((col, fam));
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        find_hint_shape(s, hint, found);
                    }
                }
                _ => {}
            }
        }

        let mut idle_hint = None;
        for cs in &out_idle.shapes {
            find_hint_shape(&cs.shape, hint, &mut idle_hint);
        }
        let (col, fam) = idle_hint.expect("Unfocused empty search input must render hint");
        assert_eq!(fam, egui::FontFamily::Name("Italic".into()));
        assert!(
            col.a() <= 115 && col != TEXT_PRIMARY,
            "Placeholder hint must be translucent (alpha <= 115), got {col:?}"
        );

        // Click inside the text area to focus the input, then advance 0.25s so the 0.13s fade completes
        let click_pos = egui::pos2(box_rect.left() + 24.0, box_rect.center().y);
        for (t, pressed) in [(0.02, true), (0.04, false)] {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(t),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = render_search_input_with_actions(
                            ui,
                            "goal_search_input_test",
                            &mut query,
                            hint,
                            320.0,
                            28.0,
                        );
                    });
                },
            );
        }

        let out_focused = ctx.run(
            egui::RawInput {
                time: Some(0.35),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_search_input_with_actions(
                        ui,
                        "goal_search_input_test",
                        &mut query,
                        hint,
                        320.0,
                        28.0,
                    );
                });
            },
        );
        let mut focused_hint = None;
        for cs in &out_focused.shapes {
            find_hint_shape(&cs.shape, hint, &mut focused_hint);
        }
        assert!(
            focused_hint.is_none(),
            "Focused search input must fade out placeholder completely, still saw {focused_hint:?}"
        );
    }

    #[test]
    fn overview_chart_dot_click_navigates_to_matching_snapshot_and_ignores_line_midpoint() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();
        app.active_tab = NavTab::Overview;

        let mut state = app.handle.state.lock().clone();
        let t0 = Utc::now() - chrono::Duration::hours(12);
        let snaps: Vec<crate::tracker::EconomySnapshot> = (0..5_i64)
            .map(|i| crate::tracker::EconomySnapshot {
                id: 100 + i,
                timestamp: t0 + chrono::Duration::hours(i * 3),
                duration_secs: if i == 0 { 0 } else { 10_800 },
                total_chaos: 20_000.0 + (i as f64) * 5_000.0,
                delta_chaos: if i == 0 { 0.0 } else { 5_000.0 },
                divine_chaos: 200.0,
                stash_chaos: 20_000.0 + (i as f64) * 5_000.0,
                backpack_chaos: 0.0,
                item_count: 150,
                trigger_kind: "auto".to_string(),
                build_character: String::new(),
                build_chaos: 0.0,
                build_delta_chaos: 0.0,
                gear_chaos: 0.0,
                gems_chaos: 0.0,
                archive_tier: 0,
                flow_count: 0,
                price_count: if i == 2 { 1 } else { 0 },
                deltas: Vec::new(),
                price_deltas: if i == 2 {
                    vec![crate::tracker::SnapshotPriceDelta {
                        name: "Mageblood".to_string(),
                        category: "Unique".to_string(),
                        quantity: 1,
                        prev_unit_chaos: 75_000.0,
                        curr_unit_chaos: 80_000.0,
                        total_chaos: 5_000.0,
                        icon: String::new(),
                    }]
                } else {
                    Vec::new()
                },
                gear_events: Vec::new(),
            })
            .collect();
        state.net_worth_history = std::sync::Arc::new(
            snaps
                .iter()
                .map(crate::tracker::EconomySnapshot::to_net_worth_point)
                .collect(),
        );
        state.snapshots = std::sync::Arc::new(snaps);

        let sz = Vec2::new(1280.0, 820.0);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_overview(ui, &state);
                });
            },
        );

        // Extract the 5 painted gold snapshot anchor dots (radius ~ 3.1px) sorted left-to-right
        let mut dots: Vec<egui::Pos2> = Vec::new();
        fn collect_dots(shape: &egui::Shape, dots: &mut Vec<egui::Pos2>) {
            match shape {
                egui::Shape::Circle(c)
                    if (c.radius - 3.1).abs() < 0.15 && c.fill == ACCENT_GOLD =>
                {
                    dots.push(c.center);
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_dots(s, dots);
                    }
                }
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_dots(&cs.shape, &mut dots);
        }
        dots.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(dots.len(), 5, "Expected 5 chart snapshot dots, got {dots:?}");

        // 1. Clicking on the line midpoint between dot 1 and dot 2 (away from any dot) stays on Overview
        let line_mid = egui::pos2(
            (dots[1].x + dots[2].x) * 0.5,
            (dots[1].y + dots[2].y) * 0.5,
        );
        assert!(line_mid.distance(dots[1]) > 15.0 && line_mid.distance(dots[2]) > 15.0);
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(line_mid),
                        egui::Event::PointerButton {
                            pos: line_mid,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_overview(ui, &state);
                    });
                },
            );
        }
        assert_eq!(
            app.active_tab,
            NavTab::Overview,
            "Clicking on the line between dots must NOT jump tabs"
        );

        // 2. Clicking directly on dot #2 (`id = 102`, which has a PriceChange) jumps to Snapshots + selects #102 + PriceChanges
        let target_dot = dots[2];
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![
                        egui::Event::PointerMoved(target_dot),
                        egui::Event::PointerButton {
                            pos: target_dot,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_overview(ui, &state);
                    });
                },
            );
        }
        assert_eq!(app.active_tab, NavTab::Snapshots);
        assert_eq!(app.selected_snapshot_id, Some(102));
        assert_eq!(app.snapshot_diff_tab, SnapshotDiffTab::PriceChanges);
    }

    #[test]
    fn exchange_rate_watchdog_renders_fx_badge_breakdown_and_overview_note() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let mut app = make_test_app();

        let mut state = app.handle.state.lock().clone();
        let t0 = Utc::now() - chrono::Duration::hours(18);
        let s72 = crate::tracker::EconomySnapshot {
            id: 72,
            timestamp: t0,
            duration_secs: 1800,
            total_chaos: 96_685.3,
            delta_chaos: 779.6,
            divine_chaos: 206.0,
            stash_chaos: 96_685.3,
            backpack_chaos: 0.0,
            item_count: 845,
            trigger_kind: "auto".to_string(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 0,
            price_count: 0,
            deltas: Vec::new(),
            price_deltas: Vec::new(),
            gear_events: Vec::new(),
        };
        let s73 = crate::tracker::EconomySnapshot {
            id: 73,
            timestamp: Utc::now(),
            duration_secs: 66_469,
            total_chaos: 102_457.1,
            delta_chaos: 5_771.8,
            divine_chaos: 232.7,
            stash_chaos: 102_457.1,
            backpack_chaos: 0.0,
            item_count: 832,
            trigger_kind: "auto".to_string(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 0,
            price_count: 1,
            deltas: Vec::new(),
            price_deltas: vec![crate::tracker::SnapshotPriceDelta {
                name: "Divine Orb".to_string(),
                category: "Currency".to_string(),
                quantity: 153,
                prev_unit_chaos: 227.1,
                curr_unit_chaos: 232.7,
                total_chaos: 856.8,
                icon: String::new(),
            }],
            gear_events: Vec::new(),
        };
        state.net_worth_history = std::sync::Arc::new(vec![
            s72.to_net_worth_point(),
            s73.to_net_worth_point(),
        ]);
        state.snapshots = std::sync::Arc::new(vec![s72, s73]);
        app.selected_snapshot_id = Some(73);

        let sz = Vec2::new(1280.0, 820.0);
        fn gather_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
            fn walk(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().trim().to_string()),
                    egui::Shape::Vec(v) => {
                        for ch in v {
                            walk(ch, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        }

        // 1. Overview LAST SNAPSHOT shows compact divergence subtitle
        let out_ov = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_overview(ui, &state);
                });
            },
        );
        let ov_texts = gather_texts(&out_ov.shapes);
        assert!(
            ov_texts
                .iter()
                .any(|s| s.contains("but -29.0 div total") || s.contains("but -29.1 div total")),
            "Overview LAST SNAPSHOT must surface Watchdog divergence note; saw: {ov_texts:?}"
        );

        // 2. Snapshots view renders FX badge (both on timeline row and header) without stacking a banner,
        //    and hovering FX opens the currency-icon CURRENCY SHIFT card!
        let out_sn = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        );
        let sn_texts = gather_texts(&out_sn.shapes);
        let fx_positions: Vec<egui::Pos2> = out_sn
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().trim() == "FX" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .collect();
        assert!(
            fx_positions.len() >= 2,
            "Snapshots must render FX badge on timeline row and breakdown header; saw: {sn_texts:?}"
        );

        let fx_pos = *fx_positions.last().unwrap();
        let mut last_hover_out = None;
        for step in 0..3 {
            last_hover_out = Some(ctx.run(
                egui::RawInput {
                    time: Some(1.0 + step as f64 * 0.6),
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events: vec![egui::Event::PointerMoved(fx_pos)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_snapshots(ui, &state);
                    });
                },
            ));
        }
        let hover_texts = gather_texts(&last_hover_out.unwrap().shapes);
        assert!(
            hover_texts.iter().any(|s| s == "CURRENCY SHIFT")
                && hover_texts.iter().any(|s| s == "Buying Power")
                && hover_texts
                    .iter()
                    .any(|s| s.contains("29.0 fewer Divines")),
            "Hovering FX badge must display CURRENCY SHIFT scorecard; saw: {hover_texts:?}"
        );
    }
}
