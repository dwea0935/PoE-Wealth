//! Main eframe application shell (`PoeWealthApp`) coordinating themed PoE 1 & PoE 2 tabs.

mod character_ui;
mod charts;
mod chrome;
mod goals;
mod kpi;
mod overview;
mod poe2_ui;
mod scroll;
mod settings;
mod snapshots;
mod stash;
mod theme;
mod tooltip;
mod visibility;
mod widgets;

#[cfg(test)]
mod tests;

use chrono::{Local, Utc};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText,
    Stroke, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::config::{
    default_currency_rate_pairs, guess_client_log_path, save_window_ini, AppConfig,
    CurrencyRatePair, GameMode, WindowGeometry,
};
use crate::goals::{estimate_goal_eta, EtaBasis, GoalHistoryPoint, TrackedGoal};
use crate::i18n::{localize_status_banner, t, t_category, tf, AppLanguage};
use crate::icons::{
    official_stash_tab_icon_url, IconCache, POE_DIV_CARD_FRAME_URL, POE_DIV_CARD_SEP_URL,
};
use crate::pricing::{format_chaos_or_div, format_rate_value};
use crate::tracker::{NetWorthPoint, PricedItemRow, TrackerCommand, TrackerHandle, TrackerState};
use crate::ui_kit::table::{ColWidth, VirtualTable};

#[allow(unused_imports)]
use charts::*;
#[allow(unused_imports)]
use kpi::*;
#[allow(unused_imports)]
use scroll::*;
#[allow(unused_imports)]
use theme::*;
#[allow(unused_imports)]
use tooltip::*;
#[allow(unused_imports)]
use visibility::*;
#[allow(unused_imports)]
use widgets::*;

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

    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Overview => t(lang, "nav.overview"),
            Self::Inventory => t(lang, "nav.stash"),
            Self::Goals => t(lang, "nav.goals"),
            Self::Snapshots => t(lang, "nav.snapshots"),
            Self::Character => t(lang, "nav.character"),
            Self::Settings => t(lang, "nav.settings"),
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
    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Changelog => t(lang, "modals.changelog_tab"),
            Self::TechnicalReview => t(lang, "modals.tech_review_tab"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolicyTab {
    Privacy,
    CodeSigning,
}

impl PolicyTab {
    fn label(self, lang: AppLanguage) -> &'static str {
        match self {
            Self::Privacy => t(lang, "modals.privacy_tab"),
            Self::CodeSigning => t(lang, "modals.code_signing_tab"),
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

type StashItemsKey = (u64, usize, usize);

struct StashFilterStamp {
    items_key: StashItemsKey,
    tab_id: Option<String>,
    category: String,
    query: String,
    sort_col: SortColumn,
    sort_desc: bool,
}

pub struct PoeWealthApp {
    handle: TrackerHandle,
    build_meta: crate::app_info::BuildMeta,
    visibility: UiVisibilityConfig,
    game_mode: GameMode,
    poe2_ui: poe2_ui::Poe2UiState,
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
    goal_search_index_stamp: Option<(GameMode, chrono::DateTime<Utc>, usize)>,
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
    update_modal_open: bool,
    update_copied_at: Option<Instant>,
    update_action_notice: Option<(String, bool)>,
    update_banner_dismissed_ver: Option<String>,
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
    stash_hover_scale: f32,
    stash_hover_width: f32,

    // Cached Stash filter/sort indices + categories keyed by `(items_gen, len, ptr)` (zero ABA risk)
    stash_cache_stamp: Option<StashFilterStamp>,
    stash_filtered_indices: Vec<usize>,
    stash_filtered_sum: f64,
    stash_cat_items_key: StashItemsKey,
    stash_cat_names: Vec<String>,

    // Tight damped smooth scroll + rubber-band edge overscroll per scrollable region
    scroll_feels: HashMap<&'static str, ScrollFeel>,

    // Virtualized Snapshots scroll viewport settle gate + deduplicated archive decompression requests
    snap_scroll_range: std::ops::Range<usize>,
    snap_scroll_changed_at: f64,
    snap_prefetched_range: Option<std::ops::Range<usize>>,
    snap_last_requested_id: Option<i64>,
}


impl PoeWealthApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        handle: TrackerHandle,
        window_geom: WindowGeometry,
        build_meta: crate::app_info::BuildMeta,
    ) -> Self {
        install_crisp_fonts(&cc.egui_ctx);
        apply_obsidian_theme(&cc.egui_ctx);
        let repaint_ctx = cc.egui_ctx.clone();
        handle.set_repaint_callback(move || repaint_ctx.request_repaint());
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
        let visibility = UiVisibilityConfig::from_build_config();
        let tab_order = NavTab::order_from_keys(&window_geom.tab_order);
        let initial_game_mode = window_geom.game_mode;
        let mut initial_tab = if has_sess && !draft_cfg.account_name.is_empty() {
            NavTab::Overview
        } else {
            NavTab::Settings
        };
        if visibility
            .for_mode(initial_game_mode)
            .tab(initial_tab)
            .is_hidden
        {
            initial_tab = tab_order
                .iter()
                .copied()
                .find(|&t| !visibility.for_mode(initial_game_mode).tab(t).is_hidden)
                .unwrap_or(NavTab::Overview);
        }
        apply_mode_visuals(&cc.egui_ctx, initial_game_mode);
        // On Wayland we request an alpha-capable EGL config at startup for transparent capture
        // hiding, but mark the surface opaque during normal use so the compositor skips alpha blending.
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Transparent(false));
        }
        Self {
            handle,
            build_meta,
            visibility,
            game_mode: initial_game_mode,
            poe2_ui: poe2_ui::Poe2UiState::default(),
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
            update_modal_open: false,
            update_copied_at: None,
            update_action_notice: None,
            update_banner_dismissed_ver: None,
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
            stash_hover_scale: 0.0,
            stash_hover_width: 0.0,
            stash_cache_stamp: None,
            stash_filtered_indices: Vec::new(),
            stash_filtered_sum: 0.0,
            stash_cat_items_key: (0, 0, 0),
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
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("SemiBold")));
        FontId::new(size, FAM.clone())
    }

    fn font_italic(size: f32) -> FontId {
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("Italic")));
        FontId::new(size, FAM.clone())
    }

    fn font_mono(size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }

    fn font_mono_bold(size: f32) -> FontId {
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("MonoBold")));
        FontId::new(size, FAM.clone())
    }

    fn font_poe_bold(size: f32) -> FontId {
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("PoeBold")));
        FontId::new(size, FAM.clone())
    }

    fn font_poe_italic(size: f32) -> FontId {
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("PoeItalic")));
        FontId::new(size, FAM.clone())
    }

    fn font_poe_smallcaps(size: f32) -> FontId {
        static FAM: std::sync::LazyLock<FontFamily> =
            std::sync::LazyLock::new(|| FontFamily::Name(std::sync::Arc::from("PoeSmallCaps")));
        FontId::new(size, FAM.clone())
    }
}

impl eframe::App for PoeWealthApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self
            .poe2_ui
            .capture_hidden_wayland
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return [0.0, 0.0, 0.0, 0.0];
        }
        visuals.window_fill().to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self
            .poe2_ui
            .capture_hidden_wayland
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        self.track_window_geometry(ctx);
        self.icons.poll(ctx);

        let mut state = self.handle.state.lock().clone();
        state.quota = self.handle.limiter.snapshot();
        let ts = self.handle.trade_search_limiter.snapshot();
        let tf = self.handle.trade_fetch_limiter.snapshot();
        state.trade_quota = if tf.waiting_secs > ts.waiting_secs {
            tf
        } else {
            ts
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
            if self.game_mode == GameMode::Poe1 {
                self.switch_tab(NavTab::Inventory);
            }
        }

        if !self.settings_dirty {
            if self.draft_cfg != state.config {
                self.draft_cfg = state.config.clone();
            }
        } else if self.draft_cfg.account_name.is_empty() {
            if !state.config.account_name.is_empty() {
                self.draft_cfg.account_name = state.config.account_name.clone();
            } else if !state.oauth_account_name.is_empty() {
                self.draft_cfg.account_name = state.oauth_account_name.clone();
            }
        }

        // Repaint strictly on demand: native VSync while active sync/loading is progressing,
        // 250ms tick while waiting on a GGG rate-limit cooldown, 0% CPU/GPU when idle.
        let trade_active = state.is_trade_query_active();
        let is_pacing = state.quota.waiting_secs >= 0.8 || state.trade_quota.waiting_secs >= 0.8;
        let is_busy = state.busy_message.is_some()
            || state.sync_progress.is_some()
            || state.character_gear_loading
            || state.oauth_in_flight
            || state.poe2_characters_loading
            || state.poe2_prices_loading
            || state.poe2_parsing_screenshot
            || trade_active;
        if is_busy && !is_pacing {
            ctx.request_repaint();
        } else if is_busy || state.quota.waiting_secs > 0.0 || state.trade_quota.waiting_secs > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        apply_mode_visuals(ctx, self.game_mode);
        self.ensure_visible_active_tab();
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
            .show(ctx, |ui| match self.game_mode {
                GameMode::Poe1 => match self.active_tab {
                    NavTab::Overview => self.render_overview(ui, &state),
                    NavTab::Snapshots => self.render_snapshots(ui, &state),
                    NavTab::Inventory => self.render_inventory(ui, &state),
                    NavTab::Goals => self.render_goals(ui, &state),
                    NavTab::Character => self.render_character(ui, &state),
                    NavTab::Settings => self.render_settings(ui, &state),
                },
                GameMode::Poe2 => match self.active_tab {
                    NavTab::Overview => self.render_poe2_overview(ui, &state),
                    NavTab::Snapshots => self.render_poe2_snapshots(ui, &state),
                    NavTab::Inventory => self.render_poe2_inventory(ui, &state),
                    NavTab::Goals => self.render_goals(ui, &state),
                    NavTab::Character if !self.is_tab_hidden(NavTab::Character) => {
                        self.render_poe2_character(ui, state.config.language)
                    }
                    NavTab::Character => self.render_poe2_overview(ui, &state),
                    NavTab::Settings => self.render_poe2_settings(ui, &state),
                },
            });

        // Handle explicit user-initiated drag-and-drop or Ctrl+V screenshot import on PoE 2 Stash
        // strictly after opt-in consent is saved locally.
        if self.game_mode == GameMode::Poe2
            && self.active_tab == NavTab::Inventory
            && state.screenshot_consent.is_some()
            && !state.poe2_parsing_screenshot
        {
            self.handle_poe2_stash_drop_and_paste(ctx, &state);
        }

        // Render Goals search dropdown AFTER CentralPanel so keystrokes update anchor & matches
        // on the exact same frame with zero 1-frame lag!
        if self.goal_search_open && self.active_tab == NavTab::Goals {
            self.render_goal_search_popup(ctx, &state);
        } else if self.active_tab != NavTab::Goals {
            self.goal_search_open = false;
            self.goal_search_anim_h = 0.0;
        }
        if self.game_mode != GameMode::Poe1 || self.active_tab != NavTab::Inventory {
            self.stash_hover_key = None;
            self.stash_hover_scale = 0.0;
            self.stash_hover_width = 0.0;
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
            if self.settings_league_open
                && !self.active_visibility().settings_league_selector.is_hidden
            {
                self.render_settings_league_popup(ctx, &state);
            }
            if self.settings_char_open
                && !self.active_visibility().settings_character_selector.is_hidden
            {
                self.render_settings_char_popup(ctx, &state);
            } else {
                self.settings_char_open = false;
            }
        }

        // Interactive Changelog, Credits, Privacy Policy & Update modals
        if self.changelog_open {
            self.render_changelog_modal(ctx);
        }
        if self.credits_open {
            self.render_credits_modal(ctx);
        }
        if self.privacy_open {
            self.render_privacy_modal(ctx);
        }
        if self.update_modal_open {
            self.render_update_modal(ctx, &state);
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
    fn active_mode_accent(&self) -> Color32 {
        match self.game_mode {
            GameMode::Poe1 => ACCENT_GOLD,
            GameMode::Poe2 => POE2_ACCENT,
        }
    }

    fn active_visibility(&self) -> ModeUiVisibility {
        *self.visibility.for_mode(self.game_mode)
    }

    fn is_tab_hidden(&self, tab: NavTab) -> bool {
        self.visibility.for_mode(self.game_mode).tab(tab).is_hidden
    }

    fn ensure_visible_active_tab(&mut self) {
        if self.is_tab_hidden(self.active_tab) {
            let fallback = self
                .tab_order
                .iter()
                .copied()
                .find(|&t| !self.is_tab_hidden(t))
                .unwrap_or(NavTab::Overview);
            self.active_tab = fallback;
            self.tab_lip_from = None;
            self.tab_last_bounds = None;
        }
    }

    fn set_game_mode(&mut self, mode: GameMode) {
        if self.game_mode != mode {
            self.game_mode = mode;
            self.window_geom.game_mode = mode;
            self.handle.set_active_game_mode(mode);
            self.window_geom_dirty = true;
            self.last_window_change = Instant::now();
            self.char_picker_open = false;
            self.rates_picker_open = false;
            self.goal_search_open = false;
            self.goal_search_query.clear();
            self.goal_search_last_query.clear();
            self.goal_search_matches.clear();
            self.goal_search_anim_h = 0.0;
            self.selected_goal_id = None;
            self.pending_select_goal = None;
            self.settings_league_open = false;
            self.open_settings_league_next_frame = false;
            self.settings_char_open = false;
            self.tab_x_smooth.clear();
            self.tab_lip_from = None;
            self.tab_last_bounds = None;
            self.ensure_visible_active_tab();
            self.tab_anim_start = Instant::now();
        }
    }

    fn switch_tab(&mut self, next: NavTab) {
        if self.is_tab_hidden(next) {
            return;
        }
        if self.active_tab != next {
            self.snap_dissolve.clear_snapshot();
            self.goal_dissolve.clear_snapshot();
            self.inv_dissolve.clear_snapshot();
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

}
