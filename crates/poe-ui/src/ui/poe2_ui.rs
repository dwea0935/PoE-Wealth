use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Poe2CurrencyUnit {
    #[default]
    Divine,
    Exalted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Poe2CharEstimatesTab {
    #[default]
    Gear,
    SkillsAndSpirit,
}

pub(super) const POE2_STASH_CATEGORIES: &[&str] = &[
    "All",
    "Currency",
    "Essence",
    "Abyss",
    "Delirium",
    "Rune",
    "Soul Core",
    "Expedition",
    "Breach",
    "Ritual",
    "Fragment",
    "Unique",
    "Gem",
];

fn poe2_category_matches_filter(item_cat: &str, filter: &str) -> bool {
    if filter == "All" {
        return true;
    }
    let ic = item_cat.trim().to_ascii_lowercase();
    let fl = filter.trim().to_ascii_lowercase();
    match fl.as_str() {
        "unique" => ic.contains("unique"),
        "gem" => ic.contains("gem") || ic.contains("support"),
        "soul core" => ic.contains("soul") || ic.contains("idol"),
        _ => ic == fl || ic.contains(&fl),
    }
}

fn format_exalted_or_div(exalted: f64, div_ex: f64) -> String {
    let div_rate = div_ex.max(1.0);
    if exalted.abs() >= div_rate * 0.95 {
        format!("{:.2} div", exalted / div_rate)
    } else if exalted.abs() >= 100.0 {
        format!("{} ex", crate::tracker::format_grouped_int(exalted))
    } else if (exalted - exalted.round()).abs() < 0.05 {
        format!("{:.0} ex", exalted)
    } else {
        format!("{exalted:.1} ex")
    }
}

fn format_signed_exalted_or_div(exalted: f64, div_ex: f64) -> String {
    let sign = if exalted > 0.0 { "+" } else { "" };
    format!("{sign}{}", format_exalted_or_div(exalted, div_ex))
}

pub(super) const POE2_CURRENCY_NAMES: &[&str] = &[
    "Divine Orb",
    "Exalted Orb",
    "Chaos Orb",
    "Mirror of Kalandra",
    "Regal Orb",
    "Vaal Orb",
    "Orb of Alchemy",
    "Orb of Chance",
    "Orb of Annulment",
    "Gemcutter's Prism",
];

fn poe2_currency_short_badge(name: &str) -> (&'static str, Color32) {
    match name {
        "Divine Orb" => ("DIV", Color32::from_rgb(224, 178, 98)),
        "Exalted Orb" => ("EX", Color32::from_rgb(224, 138, 86)),
        "Chaos Orb" => ("CH", Color32::from_rgb(176, 152, 114)),
        "Mirror of Kalandra" => ("MIR", Color32::from_rgb(156, 206, 224)),
        "Regal Orb" => ("REG", Color32::from_rgb(138, 172, 222)),
        "Vaal Orb" => ("VAAL", Color32::from_rgb(206, 98, 98)),
        "Orb of Alchemy" => ("ALC", Color32::from_rgb(214, 184, 108)),
        "Orb of Chance" => ("CHC", Color32::from_rgb(164, 174, 194)),
        "Orb of Annulment" => ("ANN", Color32::from_rgb(186, 146, 212)),
        "Gemcutter's Prism" => ("GCP", Color32::from_rgb(112, 192, 156)),
        _ => ("ORB", TEXT_SECONDARY),
    }
}

#[derive(Debug, Clone)]
pub(super) struct Poe2ReviewRow {
    pub name: String,
    pub category: String,
    pub icon: String,
    pub quantity: u32,
    pub unit_exalted: f64,
    pub confidence: f32,
    pub qty_uncertain: bool,
    pub norm_rect: [f32; 4],
}

#[derive(Clone, PartialEq, Eq)]
struct Poe2StashFilterStamp {
    items_gen: u64,
    items_len: usize,
    filter_selected: bool,
    selected_tab_id: Option<String>,
    augment_sub_tab: String,
    category: String,
    query: String,
}

#[derive(Clone)]
pub(super) struct Poe2UiState {
    pub chart_unit: Poe2CurrencyUnit,
    pub table_unit: Poe2CurrencyUnit,
    pub stash_search: String,
    pub stash_category: String,
    pub snapshot_diff_tab: SnapshotDiffTab,
    pub weapon_set_two: bool,
    pub char_tab: Poe2CharEstimatesTab,
    pub draft_min_exalted: f64,
    pub draft_auto_snapshot_mins: u32,
    pub draft_auto_price_mins: u32,
    pub draft_include_gear: bool,
    pub consent_input: String,
    pub new_tab_open: bool,
    pub new_tab_name: String,
    pub new_tab_kind: String,
    pub selected_tab_id: Option<String>,
    pub selected_augment_sub_tab: String,
    pub last_seen_created_tab_seq: u64,
    pub filter_to_selected_tab: bool,
    pub manual_add_open: bool,
    pub manual_item_query: String,
    pub manual_item_qty: u32,
    pub review_seq: u64,
    pub review_tab_id: String,
    pub review_tab_kind: String,
    pub review_sub_tab: String,
    pub review_merge_mode: bool,
    pub review_source: String,
    pub review_detected_slots: usize,
    pub review_template_count: usize,
    pub review_elapsed_ms: u64,
    pub review_rows: Vec<Poe2ReviewRow>,
    pub review_quality_warning: Option<String>,
    pub review_take_snapshot: bool,
    pub review_preview_tex: Option<egui::TextureHandle>,
    pub review_hovered_idx: Option<usize>,
    pub review_add_query: String,
    pub review_add_qty: u32,
    pub capture_consent_prompt_open: bool,
    pub capture_in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub capture_hidden_wayland: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub selected_snapshot_id: Option<i64>,
    stash_filter_stamp: Option<Poe2StashFilterStamp>,
    stash_filtered_indices: Vec<usize>,
    stash_filtered_total_ex: f64,
    manual_sugg_stamp: Option<(u64, String)>,
    manual_sugg_cache: Vec<(String, f64)>,
}

impl Default for Poe2UiState {
    fn default() -> Self {
        Self {
            chart_unit: Poe2CurrencyUnit::Divine,
            table_unit: Poe2CurrencyUnit::Divine,
            stash_search: String::new(),
            stash_category: "All".to_string(),
            snapshot_diff_tab: SnapshotDiffTab::ItemFlow,
            weapon_set_two: false,
            char_tab: Poe2CharEstimatesTab::Gear,
            draft_min_exalted: 1.0,
            draft_auto_snapshot_mins: 30,
            draft_auto_price_mins: 5,
            draft_include_gear: false,
            consent_input: String::new(),
            new_tab_open: false,
            new_tab_name: String::new(),
            new_tab_kind: "Currency".to_string(),
            selected_tab_id: None,
            selected_augment_sub_tab: String::new(),
            last_seen_created_tab_seq: 0,
            filter_to_selected_tab: true,
            manual_add_open: false,
            manual_item_query: String::new(),
            manual_item_qty: 1,
            review_seq: 0,
            review_tab_id: String::new(),
            review_tab_kind: String::new(),
            review_sub_tab: String::new(),
            review_merge_mode: false,
            review_source: String::new(),
            review_detected_slots: 0,
            review_template_count: 0,
            review_elapsed_ms: 0,
            review_rows: Vec::new(),
            review_quality_warning: None,
            review_take_snapshot: true,
            review_preview_tex: None,
            review_hovered_idx: None,
            review_add_query: String::new(),
            review_add_qty: 1,
            capture_consent_prompt_open: false,
            capture_in_flight: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            capture_hidden_wayland: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            selected_snapshot_id: None,
            stash_filter_stamp: None,
            stash_filtered_indices: Vec::new(),
            stash_filtered_total_ex: 0.0,
            manual_sugg_stamp: None,
            manual_sugg_cache: Vec::new(),
        }
    }
}

fn poe2_subtab_button(ui: &mut egui::Ui, label: &str, active: bool, height: f32) -> bool {
    subtab_button(ui, label, active, height, ModeTheme::poe2())
}

/// Renders the PoE 2 `LAST SNAPSHOT` KPI card through the shared `render_last_snapshot_kpi_card`.
fn render_poe2_last_snapshot_kpi_card(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    state: &TrackerState,
    width: f32,
) {
    let lang = state.config.language;
    let div_rate = state.poe2_divine_exalted();
    let (left_val, left_col, sub_txt) = if let Some(snap) = state.poe2_snapshots.first() {
        let delta_div = snap.delta_exalted / div_rate;
        let sign = if delta_div >= 0.0 { "+" } else { "" };
        let col = if snap.delta_exalted > 0.5 {
            ACCENT_GREEN
        } else if snap.delta_exalted < -0.5 {
            ACCENT_RED
        } else {
            TEXT_PRIMARY
        };
        let ts = snap.timestamp.with_timezone(&Local).format("%H:%M").to_string();
        let cnt_s = state.poe2_snapshots.len().to_string();
        (
            format!("{sign}{delta_div:.2} div"),
            col,
            tf(
                lang,
                "overview.last_snaps_meta",
                &[("ts", &ts), ("count", &cnt_s)],
            ),
        )
    } else {
        (
            "+0.00 div".to_string(),
            TEXT_PRIMARY,
            t(lang, "overview.no_snapshots_yet").to_string(),
        )
    };
    let rate_div_hr = state.poe2_session_div_per_hour();
    let right_val = format!("{rate_div_hr:.2} div/hr");
    let right_col = if rate_div_hr > 0.05 {
        POE2_ACCENT
    } else {
        TEXT_PRIMARY
    };
    render_last_snapshot_kpi_card(
        ui,
        icons,
        state,
        width,
        None,
        &left_val,
        left_col,
        &right_val,
        right_col,
        None,
        &sub_txt,
        None,
        None,
    );
}

struct Poe2InventoryLayout {
    weapon: egui::Rect,
    offhand: egui::Rect,
    weapon_tabs: (egui::Rect, egui::Rect),
    offhand_tabs: (egui::Rect, egui::Rect),
    helm: egui::Rect,
    body: egui::Rect,
    belt: egui::Rect,
    gloves: egui::Rect,
    boots: egui::Rect,
    ring_l: egui::Rect,
    ring_r: egui::Rect,
    amulet: egui::Rect,
    tray: egui::Rect,
    life_flask: egui::Rect,
    mana_flask: egui::Rect,
    charms: [egui::Rect; 3],
    jewel_divider_y: f32,
    jewel_slots: Vec<egui::Rect>,
    total_bounds: egui::Rect,
}

/// Computes the Path of Exile 2 equipment silhouette:
/// - Symmetrical Weapon Set I/II (`Main Hand` + `Offhand / Focus`), Helm, Body Armour, Belt, Gloves, Boots, Rings, Amulet
/// - Authentic PoE 2 Flask & Charm tray beneath Belt: `Life Flask` (left), 3 `Charm` slots (center), `Mana Flask` (right)
/// - Centered Passive Tree Jewels row below the Flask & Charm tray
fn compute_poe2_inventory_layout(origin: egui::Pos2, u: f32) -> Poe2InventoryLayout {
    let g = (u * 0.17).round().max(6.0);
    let g_side = (u * 0.36).round().max(12.0);
    let g_weap = (u * 0.40).round().max(14.0);

    let total_w = 8.0 * u + 2.0 * g_side + 2.0 * g_weap;
    let cx = origin.x + total_w * 0.5;
    let y0 = origin.y;

    let center_x = (cx - u).round();
    let helm = egui::Rect::from_min_size(egui::pos2(center_x, y0), Vec2::new(2.0 * u, 2.0 * u));
    let body = egui::Rect::from_min_size(
        egui::pos2(center_x, helm.bottom() + g),
        Vec2::new(2.0 * u, 3.0 * u),
    );
    let belt = egui::Rect::from_min_size(
        egui::pos2(center_x, body.bottom() + g),
        Vec2::new(2.0 * u, u),
    );
    let gear_bottom = belt.bottom();

    let gloves_right = center_x - g_side;
    let gloves = egui::Rect::from_min_size(
        egui::pos2(gloves_right - 2.0 * u, gear_bottom - 2.0 * u),
        Vec2::new(2.0 * u, 2.0 * u),
    );
    let boots_left = center_x + 2.0 * u + g_side;
    let boots = egui::Rect::from_min_size(
        egui::pos2(boots_left, gear_bottom - 2.0 * u),
        Vec2::new(2.0 * u, 2.0 * u),
    );

    let ring_bottom = gloves.top() - g;
    let ring_l = egui::Rect::from_min_size(
        egui::pos2(gloves_right - u, ring_bottom - u),
        Vec2::new(u, u),
    );
    let ring_r = egui::Rect::from_min_size(
        egui::pos2(boots_left, ring_bottom - u),
        Vec2::new(u, u),
    );
    let amulet = egui::Rect::from_min_size(
        egui::pos2(boots_left, ring_r.top() - g - u),
        Vec2::new(u, u),
    );

    let weapon_right = ring_l.left() - g_weap;
    let weapon_x = weapon_right - 2.0 * u;
    let tab_h = (u * 0.34).round().clamp(18.0, 36.0);
    let weapon_y = gloves.top() - g - 4.0 * u;
    let weapon =
        egui::Rect::from_min_size(egui::pos2(weapon_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));
    let offhand_x = ring_r.right() + g_weap;
    let offhand =
        egui::Rect::from_min_size(egui::pos2(offhand_x, weapon_y), Vec2::new(2.0 * u, 4.0 * u));

    let pair_tab_w = (u * 0.44).round().clamp(22.0, 50.0);
    let make_tabs = |slot_r: egui::Rect| {
        let px = (slot_r.center().x - pair_tab_w).round();
        let py = slot_r.top() - tab_h;
        (
            egui::Rect::from_min_size(egui::pos2(px, py), Vec2::new(pair_tab_w, tab_h)),
            egui::Rect::from_min_size(
                egui::pos2(px + pair_tab_w, py),
                Vec2::new(pair_tab_w, tab_h),
            ),
        )
    };
    let weapon_tabs = make_tabs(weapon);
    let offhand_tabs = make_tabs(offhand);

    // PoE 2 Flask & Charm Tray directly below Belt (`Life Flask` | `Charm 1..3` | `Mana Flask`)
    let tray_top = gear_bottom + (g * 1.25).round();
    let tray_pad = 5.0_f32;
    let tray_x = ring_l.left();
    let tray_w = ring_r.right() - ring_l.left();
    let flask_h = (u * 1.78).round();
    let tray_h = flask_h + tray_pad * 2.0;
    let tray = egui::Rect::from_min_size(egui::pos2(tray_x, tray_top), Vec2::new(tray_w, tray_h));

    let flask_w = (u * 0.96).round();
    let life_flask = egui::Rect::from_min_size(
        egui::pos2(tray.left() + tray_pad, tray.top() + tray_pad),
        Vec2::new(flask_w, flask_h),
    );
    let mana_flask = egui::Rect::from_min_size(
        egui::pos2(tray.right() - tray_pad - flask_w, tray.top() + tray_pad),
        Vec2::new(flask_w, flask_h),
    );

    let charm_area_l = life_flask.right() + (u * 0.16).round().max(6.0);
    let charm_area_r = mana_flask.left() - (u * 0.16).round().max(6.0);
    let charm_gap = (u * 0.10).round().max(4.0);
    let charm_w = ((charm_area_r - charm_area_l - charm_gap * 2.0) / 3.0)
        .floor()
        .max(18.0);
    let charm_h = (u * 1.18).round().min(flask_h - 6.0);
    let charms_total_w = charm_w * 3.0 + charm_gap * 2.0;
    let charm_x0 = (cx - charms_total_w * 0.5).round();
    let charm_y = (tray.center().y - charm_h * 0.5).round();
    let charms = std::array::from_fn(|i| {
        egui::Rect::from_min_size(
            egui::pos2(charm_x0 + i as f32 * (charm_w + charm_gap), charm_y),
            Vec2::new(charm_w, charm_h),
        )
    });

    // Centered Passive Jewels row beneath the Flask & Charm tray
    let j_sz = (u * 0.86).round();
    let j_gap = (u * 0.12).round().max(4.0);
    let j_section_gap = (u * 0.32).round().max(12.0);
    let jewel_divider_y = (tray.bottom() + j_section_gap * 0.5).round();
    let j_top = tray.bottom() + j_section_gap;
    let j_count = 3usize;
    let row_w = j_count as f32 * j_sz + (j_count - 1) as f32 * j_gap;
    let j_x0 = (cx - row_w * 0.5).round();
    let jewel_slots: Vec<egui::Rect> = (0..j_count)
        .map(|i| {
            egui::Rect::from_min_size(
                egui::pos2(j_x0 + i as f32 * (j_sz + j_gap), j_top),
                Vec2::new(j_sz, j_sz),
            )
        })
        .collect();

    let min_x = weapon.left();
    let max_x = offhand.right();
    let min_y = helm.top().min(weapon_tabs.0.top());
    let max_y = jewel_slots
        .last()
        .map(|r| r.bottom())
        .unwrap_or(tray.bottom());

    Poe2InventoryLayout {
        weapon,
        offhand,
        weapon_tabs,
        offhand_tabs,
        helm,
        body,
        belt,
        gloves,
        boots,
        ring_l,
        ring_r,
        amulet,
        tray,
        life_flask,
        mana_flask,
        charms,
        jewel_divider_y,
        jewel_slots,
        total_bounds: egui::Rect::from_min_max(egui::pos2(min_x, min_y), egui::pos2(max_x, max_y)),
    }
}

impl PoeWealthApp {
    pub(super) fn collect_poe2_rate_pairs_and_names(
        state: &TrackerState,
    ) -> (Vec<CurrencyRatePair>, Vec<String>) {
        let pairs: Vec<CurrencyRatePair> = if state.config.poe2_currency_rate_pairs.is_empty() {
            crate::config::default_poe2_currency_rate_pairs()
        } else {
            state
                .config
                .poe2_currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        let mut names: Vec<String> = if !state.poe2_prices.cached_currency_names.is_empty() {
            state.poe2_prices.cached_currency_names.clone()
        } else {
            POE2_CURRENCY_NAMES.iter().map(|s| (*s).to_string()).collect()
        };
        for p in &pairs {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&p.base)) {
                names.push(p.base.clone());
            }
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&p.quote)) {
                names.push(p.quote.clone());
            }
        }
        (pairs, names)
    }

    /// Renders the live PoE 2 `CURRENCY RATES` KPI card via the shared themed renderer.
    fn render_poe2_currency_rates_kpi_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        width: f32,
    ) {
        let pairs: Vec<CurrencyRatePair> = if state.config.poe2_currency_rate_pairs.is_empty() {
            crate::config::default_poe2_currency_rate_pairs()
        } else {
            state
                .config
                .poe2_currency_rate_pairs
                .iter()
                .take(3)
                .cloned()
                .collect()
        };
        self.render_currency_rates_card_themed(
            ui,
            state.config.language,
            width,
            ModeTheme::poe2(),
            &pairs,
            |icons, p, rect, currency_name| {
                let url = state.poe2_prices.icon_for(currency_name).unwrap_or("");
                if !url.is_empty() && icons.get_or_request(url).is_some() {
                    icons.paint_icon_in_rect(p, rect, url);
                } else {
                    let (lbl, col) = poe2_currency_short_badge(currency_name);
                    let ic_sz = rect.width();
                    let radius = ic_sz * 0.44;
                    p.circle_filled(rect.center(), radius, BG_INPUT);
                    p.circle_stroke(rect.center(), radius, Stroke::new(1.0_f32, col));
                    p.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        lbl,
                        Self::font_mono_bold((ic_sz * 0.30).clamp(7.0, 9.5)),
                        col,
                    );
                }
            },
            |base, quote| {
                state
                    .poe2_prices
                    .exchange_rate(base, quote)
                    .map(crate::poe2_pricing::format_poe2_rate)
            },
        );
    }

    /// Overview tab in PoE 2 mode (1:1 structural parity with PoE 1 Overview:
    /// 4 equal KPI cards -> 50/50 Net Worth History & Asset Allocation -> full-width Top Holdings).
    pub(super) fn render_poe2_overview(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        apply_mode_visuals(ui.ctx(), GameMode::Poe2);
        let lang = state.config.language;
        let vis = *self.visibility.for_mode(GameMode::Poe2);
        let outer_avail_w = ui.available_width().max(320.0);
        let outer_avail_h = ui.available_height();
        let mut jump_to_stash = false;
        let mut jump_to_snapshot_id: Option<i64> = None;
        let div_rate = state.poe2_divine_exalted();
        let nw_val = format!("{:.2} div", state.poe2_total_exalted / div_rate);
        let nw_sub = if !state.poe2_priced_items.is_empty() {
            let cnt_s = state.poe2_priced_items.len().to_string();
            format!(
                "{} ex  |  {}",
                crate::tracker::format_grouped_int(state.poe2_total_exalted),
                tf(lang, "overview.valued_stacks", &[("count", &cnt_s)])
            )
        } else if state.poe2_prices.divine_exalted > 0.0 {
            format!(
                "0 ex  |  1 div = {} ex",
                crate::poe2_pricing::format_poe2_rate(state.poe2_prices.divine_exalted)
            )
        } else {
            format!(
                "0 ex  |  {}",
                tf(lang, "overview.valued_stacks", &[("count", "0")])
            )
        };

        let active_goal = state
            .poe2_goals
            .iter()
            .find(|g| g.is_active_goal)
            .or_else(|| state.poe2_goals.first());
        let active_goal_info: Option<ActiveGoalCardInfo> = active_goal.map(|goal| {
            let price_entry = state.lookup_poe2_goal_price(goal);
            let unit_ex = state.poe2_goal_unit_exalted(goal);
            build_active_goal_card_info(
                lang,
                goal,
                unit_ex,
                state.poe2_total_exalted,
                div_rate,
                "ex",
                &state.poe2_net_worth_history,
                state.poe2_session_exalted_per_hour(),
                price_entry.and_then(|e| e.change_7d_pct),
            )
        });

        ui.vertical(|ui| {
            let content_top_y = ui.cursor().top();
            let avail_w = outer_avail_w.min(ui.available_width()).floor();
            let gap = 12.0_f32;

            // Row 1: Exact 4 KPI Cards (`NET WORTH` | `LAST SNAPSHOT` + rate | `ACTIVE GOAL` | `CURRENCY RATES`)
            if !vis.overview_kpi_row.is_hidden {
                render_kpi_grid_4(ui, avail_w, gap, |ui, idx, card_w| match idx {
                    0 => render_net_worth_kpi_card(ui, lang, card_w, &nw_val, &nw_sub, None),
                    1 => render_poe2_last_snapshot_kpi_card(ui, &mut self.icons, state, card_w),
                    2 => render_active_goal_kpi_card(
                        ui,
                        lang,
                        Some(&mut self.icons),
                        card_w,
                        active_goal_info.as_ref(),
                        POE2_ACCENT,
                    ),
                    _ => self.render_poe2_currency_rates_kpi_card(ui, state, card_w),
                });

                ui.add_space(16.0);
            }

            // Row 2: Equal 50/50 split (`NET WORTH HISTORY` + `ASSET ALLOCATION`, exact 318px height)
            let mid_card_h = 318.0_f32;
            let split_gap = 14.0_f32;
            let mut clicked_chart_dot: Option<usize> = None;
            let render_chart_card = |ui: &mut egui::Ui,
                                     w: f32,
                                     unit: &mut Poe2CurrencyUnit,
                                     clicked_dot_slot: &mut Option<usize>| {
                column_card(ui, w, mid_card_h, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t(lang, "overview.net_worth_history"))
                                .font(Self::font_semibold(10.5))
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .selectable_label(
                                    *unit == Poe2CurrencyUnit::Exalted,
                                    RichText::new(t(lang, "common.exalted"))
                                        .font(Self::font_mono(11.0)),
                                )
                                .clicked()
                            {
                                *unit = Poe2CurrencyUnit::Exalted;
                            }
                            if ui
                                .selectable_label(
                                    *unit == Poe2CurrencyUnit::Divine,
                                    RichText::new(t(lang, "common.divine"))
                                        .font(Self::font_mono(11.0)),
                                )
                                .clicked()
                            {
                                *unit = Poe2CurrencyUnit::Divine;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if state.poe2_net_worth_history.is_empty() {
                        ui.add_space(96.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(t(lang, "overview.empty_history_poe2"))
                                    .color(TEXT_MUTED),
                            );
                        });
                    } else {
                        let chart_h = ui.available_height().max(160.0);
                        if let Some(dot_idx) = render_net_worth_chart_styled(
                            ui,
                            lang,
                            &state.poe2_net_worth_history,
                            *unit == Poe2CurrencyUnit::Divine,
                            "ex",
                            POE2_ACCENT,
                            POE2_ACCENT_DIM,
                            chart_h,
                        ) {
                            *clicked_dot_slot = Some(dot_idx);
                        }
                    }
                });
            };
            let render_alloc_card = |ui: &mut egui::Ui, w: f32| {
                Self::render_asset_allocation_card(
                    ui,
                    lang,
                    w,
                    mid_card_h,
                    &state.poe2_category_totals,
                    state.poe2_total_exalted,
                    7,
                    96.0,
                    t(lang, "overview.empty_alloc_poe2"),
                    POE2_ACCENT,
                    |ex_val| format_exalted_or_div(ex_val, div_rate),
                );
            };

            let show_chart = !vis.overview_net_worth_chart.is_hidden;
            let show_alloc = !vis.overview_asset_allocation.is_hidden;
            if show_chart && show_alloc && avail_w >= 720.0 {
                let half_w = ((avail_w - split_gap) * 0.5).floor();
                let right_half_w = (avail_w - split_gap - half_w).floor();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = split_gap;
                    render_chart_card(
                        ui,
                        half_w,
                        &mut self.poe2_ui.chart_unit,
                        &mut clicked_chart_dot,
                    );
                    render_alloc_card(ui, right_half_w);
                });
            } else {
                if show_chart {
                    render_chart_card(
                        ui,
                        avail_w,
                        &mut self.poe2_ui.chart_unit,
                        &mut clicked_chart_dot,
                    );
                }
                if show_chart && show_alloc {
                    ui.add_space(14.0);
                }
                if show_alloc {
                    render_alloc_card(ui, avail_w);
                }
            }
            if let Some(dot_idx) = clicked_chart_dot {
                // `poe2_net_worth_history` is oldest-first while `poe2_snapshots` is newest-first
                let rev_idx = state
                    .poe2_snapshots
                    .len()
                    .saturating_sub(1)
                    .saturating_sub(dot_idx);
                if let Some(snap) = state.poe2_snapshots.get(rev_idx) {
                    jump_to_snapshot_id = Some(snap.id);
                }
            }

            if show_chart || show_alloc {
                ui.add_space(16.0);
            }

            // Row 3: Full-width `TOP HOLDINGS (N)` stretching to fill remaining window height
            if !vis.overview_top_holdings.is_hidden {
                let used_above_h = (ui.cursor().top() - content_top_y).max(0.0);
                let remaining_h = (outer_avail_h - used_above_h).floor().max(180.0);
                column_card(ui, avail_w, remaining_h, |ui| {
                ui.horizontal(|ui| {
                    let cnt_s = state.poe2_priced_items.len().to_string();
                    ui.label(
                        RichText::new(tf(lang, "overview.top_holdings", &[("count", &cnt_s)]))
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                RichText::new(t(lang, "overview.view_all_items"))
                                    .font(FontId::proportional(11.5))
                                    .color(POE2_ACCENT),
                            )
                            .clicked()
                        {
                            jump_to_stash = true;
                        }
                    });
                });
                ui.add_space(8.0);
                if state.poe2_priced_items.is_empty() {
                    ui.label(RichText::new(t(lang, "overview.no_priced_items")).color(TEXT_MUTED));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("poe2_top_holdings_scroll")
                        .auto_shrink([false, false])
                        .max_height(ui.available_height().max(96.0))
                        .show(ui, |ui| {
                            for (idx, row) in state.poe2_priced_items.iter().take(18).enumerate() {
                                let row_bg = if idx % 2 == 1 {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                egui::Frame::new()
                                    .fill(row_bg)
                                    .corner_radius(CornerRadius::same(2))
                                    .inner_margin(Margin::symmetric(6, 4))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let (ir, _) = ui.allocate_exact_size(
                                                Vec2::splat(22.0),
                                                egui::Sense::hover(),
                                            );
                                            if !row.icon.is_empty() {
                                                let _ = self.icons.get_or_request(&row.icon);
                                                self.icons.paint_icon_in_rect(
                                                    ui.painter(),
                                                    ir,
                                                    &row.icon,
                                                );
                                            }
                                            ui.label(
                                                RichText::new(&row.name)
                                                    .font(Self::font_semibold(12.0))
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}  ·  {}",
                                                    t_category(lang, &row.category),
                                                    row.tab_name
                                                ))
                                                .font(FontId::proportional(10.5))
                                                .color(TEXT_MUTED),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 12.0;
                                                    right_aligned_slot(ui, 92.0, 22.0, |ui| {
                                                        ui.label(
                                                            RichText::new(format_exalted_or_div(
                                                                row.total_exalted,
                                                                div_rate,
                                                            ))
                                                            .font(Self::font_mono_bold(11.5))
                                                            .color(POE2_ACCENT),
                                                        );
                                                    });
                                                    right_aligned_slot(ui, 58.0, 22.0, |ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "x{}",
                                                                row.quantity
                                                            ))
                                                            .font(Self::font_mono(11.0))
                                                            .color(TEXT_SECONDARY),
                                                        );
                                                    });
                                                },
                                            );
                                        });
                                    });
                            }
                        });
                }
            });
            }
        });

        if let Some(sid) = jump_to_snapshot_id {
            self.poe2_ui.selected_snapshot_id = Some(sid);
            self.switch_tab(NavTab::Snapshots);
        } else if jump_to_stash {
            self.poe2_ui.filter_to_selected_tab = false;
            self.switch_tab(NavTab::Inventory);
        }
    }

    fn active_poe2_target_tab<'a>(&self, state: &'a TrackerState) -> Option<&'a crate::db::Poe2VirtualTab> {
        if let Some(ref sel) = self.poe2_ui.selected_tab_id {
            if let Some(found) = state.poe2_tabs.iter().find(|t| &t.id == sel) {
                return Some(found);
            }
        }
        state.poe2_tabs.first()
    }

    fn active_poe2_sub_tab_for(&self, tab_kind: &str) -> String {
        if crate::db::is_poe2_augment_tab_kind(tab_kind) {
            self.poe2_ui.selected_augment_sub_tab.clone()
        } else {
            String::new()
        }
    }

    fn spawn_poe2_file_picker_for_tab(&self, tab_id: String, tab_kind: String, sub_tab: String) {
        let tx = self.handle.cmd_tx.clone();
        std::thread::spawn(move || {
            let Some(path) = crate::poe2_screenshot::pick_screenshot_file_dialog() else {
                return;
            };
            let source_label = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let _ = tx.send(TrackerCommand::ParsePoe2ScreenshotBytes {
                        tab_id,
                        tab_kind,
                        sub_tab,
                        source_label,
                        bytes,
                    });
                }
                Err(err) => {
                    let _ = tx.send(TrackerCommand::Poe2ScreenshotParsed(Err(format!(
                        "Could not read {}: {err}",
                        path.display()
                    ))));
                }
            }
        });
    }

    fn spawn_poe2_clipboard_paste_for_tab(
        &self,
        tab_id: String,
        tab_kind: String,
        sub_tab: String,
    ) {
        let tx = self.handle.cmd_tx.clone();
        std::thread::spawn(move || match crate::poe2_screenshot::read_clipboard_image_bytes() {
            Ok(bytes) => {
                let _ = tx.send(TrackerCommand::ParsePoe2ScreenshotBytes {
                    tab_id,
                    tab_kind,
                    sub_tab,
                    source_label: "Clipboard screenshot".to_string(),
                    bytes,
                });
            }
            Err(err) => {
                let _ = tx.send(TrackerCommand::Poe2ScreenshotParsed(Err(format!("{err:#}"))));
            }
        });
    }

    fn spawn_poe2_area_capture_for_tab(
        &self,
        ctx: &egui::Context,
        lang: AppLanguage,
        tab_id: String,
        tab_kind: String,
        sub_tab: String,
    ) {
        #[cfg(test)]
        {
            let _ = (ctx, lang, tab_id, tab_kind, sub_tab);
        }
        #[cfg(not(test))]
        {
            use std::sync::atomic::Ordering;
            if self
                .poe2_ui
                .capture_in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let in_flight = self.poe2_ui.capture_in_flight.clone();
            let hidden_wayland = self.poe2_ui.capture_hidden_wayland.clone();
            let tx = self.handle.cmd_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                struct FlagReset(std::sync::Arc<std::sync::atomic::AtomicBool>);
                impl Drop for FlagReset {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = FlagReset(in_flight);

                #[cfg(target_os = "linux")]
                let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
                #[cfg(not(target_os = "linux"))]
                let is_wayland = false;

                struct WaylandHideGuard {
                    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
                    ctx: egui::Context,
                    active: bool,
                }
                impl Drop for WaylandHideGuard {
                    fn drop(&mut self) {
                        if self.active {
                            self.flag.store(false, Ordering::Release);
                            self.ctx
                                .send_viewport_cmd(egui::ViewportCommand::MousePassthrough(false));
                            self.ctx
                                .send_viewport_cmd(egui::ViewportCommand::Transparent(false));
                            self.ctx.request_repaint();
                        }
                    }
                }

                // Hide PoE Wealth so the Path of Exile 2 window underneath is unobstructed.
                // On Wayland, `xdg-shell` forbids clients from unminimizing themselves after
                // `Minimized(true)`, so instead we keep the window unminimized at the top of the
                // Z-order and render a 100% transparent click-through surface during capture;
                // once the portal closes, GNOME/KDE/Hyprland returns focus directly to PoE Wealth
                // and we instantaneously repaint opaque on top of the game.
                let mut wl_guard = WaylandHideGuard {
                    flag: hidden_wayland,
                    ctx: ctx.clone(),
                    active: false,
                };
                if is_wayland {
                    wl_guard.active = true;
                    wl_guard.flag.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Transparent(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(true));
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(120));
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }

                let result = crate::poe2_screenshot::capture_screen_area_screenshot(lang);

                if is_wayland {
                    // Restore solid opaque rendering + full input region immediately while we
                    // still sit on top of Path of Exile 2 in Wayland's window stack.
                    drop(wl_guard);
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Critical,
                    ));
                    ctx.request_repaint();
                } else {
                    // On X11/Windows, `Minimized(false)` settles asynchronously so wait briefly
                    // before pulsing `AlwaysOnTop` + `Focus` (otherwise `winit` skips `focus_window`
                    // while `is_minimized` is still true).
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                        egui::WindowLevel::AlwaysOnTop,
                    ));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                    std::thread::sleep(std::time::Duration::from_millis(70));
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                        egui::WindowLevel::Normal,
                    ));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }

                match result {
                    Ok(Some(captured)) => {
                        let _ = tx.send(TrackerCommand::ParsePoe2ScreenshotBytes {
                            tab_id,
                            tab_kind,
                            sub_tab,
                            source_label: captured.source_label,
                            bytes: captured.bytes,
                        });
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let _ = tx.send(TrackerCommand::Poe2ScreenshotParsed(Err(format!(
                            "{err:#}"
                        ))));
                    }
                }
            });
        }
    }

    /// Handles explicit user drag-and-drop image files and `Ctrl+V` paste while viewing PoE 2 Stash
    /// (only invoked after opt-in screenshot consent is accepted and persisted).
    pub(super) fn handle_poe2_stash_drop_and_paste(
        &mut self,
        ctx: &egui::Context,
        state: &TrackerState,
    ) {
        let Some(target) = self.active_poe2_target_tab(state).cloned() else {
            return;
        };
        let sub_tab = self.active_poe2_sub_tab_for(&target.tab_kind);

        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(bytes) = file.bytes {
                let label = if file.name.trim().is_empty() {
                    "Dropped screenshot".to_string()
                } else {
                    file.name
                };
                self.handle.send(TrackerCommand::ParsePoe2ScreenshotBytes {
                    tab_id: target.id.clone(),
                    tab_kind: target.tab_kind.clone(),
                    sub_tab,
                    source_label: label,
                    bytes: bytes.to_vec(),
                });
                return;
            }
            if let Some(path) = file.path {
                let label = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        self.handle.send(TrackerCommand::ParsePoe2ScreenshotBytes {
                            tab_id: target.id.clone(),
                            tab_kind: target.tab_kind.clone(),
                            sub_tab,
                            source_label: label,
                            bytes,
                        });
                    }
                    Err(err) => {
                        self.handle.send(TrackerCommand::Poe2ScreenshotParsed(Err(format!(
                            "Could not read dropped file {}: {err}",
                            path.display()
                        ))));
                    }
                }
                return;
            }
        }

        if !ctx.wants_keyboard_input() {
            let paste_pressed = ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Paste(_)
                            | egui::Event::Key {
                                key: egui::Key::V,
                                pressed: true,
                                modifiers: egui::Modifiers { command: true, .. },
                                ..
                            }
                    )
                })
            });
            if paste_pressed {
                self.spawn_poe2_clipboard_paste_for_tab(target.id, target.tab_kind, sub_tab);
            }
        }
    }

    fn sync_poe2_pending_parse_to_draft(&mut self, ctx: &egui::Context, state: &TrackerState) {
        if let Some(ref parsed) = state.poe2_pending_parse {
            if self.poe2_ui.review_seq != state.poe2_parse_seq {
                self.poe2_ui.review_seq = state.poe2_parse_seq;
                self.poe2_ui.review_tab_id = parsed.tab_id.clone();
                self.poe2_ui.review_tab_kind = parsed.tab_kind.clone();
                self.poe2_ui.review_sub_tab = if crate::db::is_poe2_augment_tab_kind(&parsed.tab_kind)
                {
                    let canon = crate::db::canonicalize_poe2_augment_sub_tab(&parsed.sub_tab);
                    if !canon.is_empty() {
                        canon.to_string()
                    } else {
                        "Runes".to_string()
                    }
                } else {
                    String::new()
                };
                self.poe2_ui.review_merge_mode = false;
                self.poe2_ui.review_source = parsed.source_label.clone();
                self.poe2_ui.review_detected_slots = parsed.detected_slot_count;
                self.poe2_ui.review_template_count = parsed.template_count;
                self.poe2_ui.review_elapsed_ms = parsed.elapsed_ms;
                self.poe2_ui.review_quality_warning = parsed.quality_warning.clone();
                self.poe2_ui.review_rows = parsed
                    .slots
                    .iter()
                    .map(|s| Poe2ReviewRow {
                        name: s.name.clone(),
                        category: s.category.clone(),
                        icon: s.icon.clone(),
                        quantity: s.quantity,
                        unit_exalted: s.unit_exalted,
                        confidence: s.match_confidence,
                        qty_uncertain: s.qty_uncertain,
                        norm_rect: s.norm_rect,
                    })
                    .collect();
                self.poe2_ui.review_hovered_idx = None;
                self.poe2_ui.review_preview_tex = Some(ctx.load_texture(
                    format!("poe2_screenshot_preview_{}", state.poe2_parse_seq),
                    egui::ColorImage::from_rgba_unmultiplied(
                        parsed.preview_size,
                        &parsed.preview_rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
        } else if !self.poe2_ui.review_tab_id.is_empty()
            || self.poe2_ui.review_preview_tex.is_some()
        {
            self.poe2_ui.review_tab_id.clear();
            self.poe2_ui.review_tab_kind.clear();
            self.poe2_ui.review_sub_tab.clear();
            self.poe2_ui.review_merge_mode = false;
            self.poe2_ui.review_source.clear();
            self.poe2_ui.review_rows.clear();
            self.poe2_ui.review_quality_warning = None;
            self.poe2_ui.review_preview_tex = None;
            self.poe2_ui.review_hovered_idx = None;
        }
    }

    /// Stash tab in PoE 2 mode:
    /// - Before explicit typed consent: explains that GGG does not yet provide a PoE 2 Stash API
    ///   and presents the offline user-provided screenshot import consent gate (`screenshot-consent.json`).
    /// - After consent: full virtual PoE 2 stash tab manager, offline screenshot import (file picker,
    ///   drag-and-drop, Ctrl+V paste), interactive bounding-box verification review, manual item entry,
    ///   and live Exalted/Divine valuation table.
    pub(super) fn render_poe2_inventory(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        apply_mode_visuals(ui.ctx(), GameMode::Poe2);
        let lang = state.config.language;
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(380.0);
        let gap = 14.0_f32;
        let left_w = 264.0_f32.min((avail_w * 0.34).floor()).max(220.0);
        let right_w = (avail_w - left_w - gap).floor().max(320.0);
        let div_rate = state.poe2_divine_exalted();

        if state.screenshot_consent.is_none() {
            let consent_phrase = crate::i18n::screenshot_consent_phrase(lang);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

                // Left Rail: Explains virtual tabs unlock after opt-in consent
                column_card(ui, left_w, avail_h, |ui| {
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "poe2.virtual_tabs",
                            &[("inc", "0"), ("tot", "0")],
                        ))
                        .font(Self::font_semibold(11.5))
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(t(lang, "poe2.stash_api_missing_body"))
                                .font(FontId::proportional(11.5))
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(t(lang, "poe2.stash_api_missing_hint"))
                                .font(FontId::proportional(11.0))
                                .color(TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                });

                // Right Card: Explicit Typed Opt-In Consent Gate
                column_card(ui, right_w, avail_h, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("poe2_consent_gate_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(t(lang, "poe2.stash_api_missing_title"))
                                    .font(Self::font_semibold(10.5))
                                    .color(POE2_ACCENT),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(t(lang, "poe2.stash_api_missing_sub"))
                                    .font(Self::font_semibold(16.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(t(lang, "poe2.consent_intro_body"))
                                        .font(FontId::proportional(12.0))
                                        .color(TEXT_SECONDARY),
                                )
                                .wrap(),
                            );

                            ui.add_space(12.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(32, 25, 18))
                                .stroke(Stroke::new(1.0_f32, ACCENT_AMBER.gamma_multiply(0.55)))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(t(lang, "poe2.experimental_badge"))
                                            .font(Self::font_semibold(10.0))
                                            .color(ACCENT_AMBER),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "poe2.experimental_consent_body",
                                            ))
                                            .font(FontId::proportional(11.5))
                                            .color(TEXT_SECONDARY),
                                        );
                                        if Self::render_hyperlink_text(
                                            ui,
                                            "dwea@poewealth.cc",
                                            t(lang, "poe2.email_feedback_tip"),
                                        ) {
                                            ui.ctx().copy_text("dwea@poewealth.cc".to_string());
                                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                "mailto:dwea@poewealth.cc?subject=PoE%202%20Screenshot%20Parser%20Feedback",
                                            ));
                                        }
                                    });
                                });

                            ui.add_space(12.0);
                            egui::Frame::new()
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(14, 12))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(t(lang, "poe2.privacy_guarantees"))
                                            .font(Self::font_semibold(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(6.0);
                                    for key in [
                                        "poe2.privacy_b1",
                                        "poe2.privacy_b2",
                                        "poe2.privacy_b3",
                                        "poe2.privacy_b4",
                                    ] {
                                        ui.horizontal_top(|ui| {
                                            ui.label(
                                                RichText::new("·")
                                                    .font(Self::font_semibold(13.0))
                                                    .color(POE2_ACCENT),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(t(lang, key))
                                                        .font(FontId::proportional(11.5))
                                                        .color(TEXT_PRIMARY),
                                                )
                                                .wrap(),
                                            );
                                        });
                                        ui.add_space(3.0);
                                    }
                                    ui.add_space(6.0);
                                    let path_s =
                                        crate::config::screenshot_consent_path().display().to_string();
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "poe2.consent_path",
                                            &[("path", &path_s)],
                                        ))
                                        .font(Self::font_mono(10.5))
                                        .color(TEXT_MUTED),
                                    );
                                });

                            ui.add_space(16.0);
                            ui.label(
                                RichText::new(t(lang, "poe2.consent_prompt"))
                                    .font(Self::font_semibold(12.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(24, 19, 17))
                                .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(consent_phrase)
                                            .font(Self::font_mono_bold(12.0))
                                            .color(POE2_ACCENT),
                                    );
                                });

                            ui.add_space(10.0);
                            let input_w = ui.available_width().min(560.0);
                            let input_resp = ui.add(
                                egui::TextEdit::singleline(&mut self.poe2_ui.consent_input)
                                    .desired_width(input_w),
                            );
                            paint_faded_input_hint(
                                ui,
                                &input_resp,
                                self.poe2_ui.consent_input.is_empty(),
                                consent_phrase,
                                12.0,
                                6.0,
                            );

                            let matched = crate::config::screenshot_consent_matches(
                                &self.poe2_ui.consent_input,
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                let enable_btn = egui::Button::new(
                                    RichText::new(t(lang, "poe2.enable_import_btn"))
                                        .font(Self::font_semibold(12.0))
                                        .color(if matched {
                                            Color32::from_rgb(16, 18, 24)
                                        } else {
                                            TEXT_MUTED
                                        }),
                                )
                                .fill(if matched { POE2_ACCENT } else { BG_CARD_ALT })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if matched {
                                        Color32::from_rgb(244, 186, 134)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(196.0, 32.0));

                                let submitted = ui.add_enabled(matched, enable_btn).clicked()
                                    || (matched
                                        && input_resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                if submitted {
                                    let phrase = self.poe2_ui.consent_input.clone();
                                    self.poe2_ui.consent_input.clear();
                                    self.handle
                                        .send(TrackerCommand::AcceptScreenshotConsent(phrase));
                                }

                                if !self.poe2_ui.consent_input.is_empty() && !matched {
                                    ui.label(
                                        RichText::new(t(lang, "poe2.consent_unlock_hint"))
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_MUTED),
                                    );
                                }
                            });

                            if let Some(ref err) = state.poe2_parse_error {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(err)
                                        .font(FontId::proportional(11.5))
                                        .color(ACCENT_RED),
                                );
                            }
                        });
                });
            });
            return;
        }

        // Consent granted: sync any newly completed screenshot parse into editable review state
        self.sync_poe2_pending_parse_to_draft(ui.ctx(), state);

        // Auto-select newly created virtual tabs once so the user can immediately scan into them
        if let Some((seq, ref created_id)) = state.poe2_last_created_tab {
            if seq != self.poe2_ui.last_seen_created_tab_seq
                && state.poe2_tabs.iter().any(|t| &t.id == created_id)
            {
                self.poe2_ui.last_seen_created_tab_seq = seq;
                self.poe2_ui.selected_tab_id = Some(created_id.clone());
                self.poe2_ui.filter_to_selected_tab = true;
            }
        }

        // Keep selected_tab_id pointing to an existing virtual tab
        if self
            .poe2_ui
            .selected_tab_id
            .as_ref()
            .is_none_or(|id| !state.poe2_tabs.iter().any(|t| &t.id == id))
        {
            self.poe2_ui.selected_tab_id = state.poe2_tabs.first().map(|t| t.id.clone());
        }

        let included_cnt = state.poe2_tabs.iter().filter(|t| t.included).count();
        let total_tabs = state.poe2_tabs.len();
        let active_target = self.active_poe2_target_tab(state).cloned();
        let hovering_drop = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left Card: Virtual PoE 2 Stash Tabs Rail
            column_card(ui, left_w, avail_h, |ui| {
                let rail_w = ui.available_width();
                let has_tabs = !state.poe2_tabs.is_empty();
                if !has_tabs {
                    self.poe2_ui.new_tab_open = false;
                }
                let inc_s = included_cnt.to_string();
                let tot_s = total_tabs.to_string();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "poe2.virtual_tabs",
                            &[("inc", &inc_s), ("tot", &tot_s)],
                        ))
                        .font(Self::font_semibold(11.5))
                        .color(TEXT_PRIMARY),
                    );
                });
                if has_tabs {
                    ui.add_space(6.0);
                    toolbar_row(ui, 24.0, |ui| {
                        let all_active = !self.poe2_ui.filter_to_selected_tab
                            && included_cnt == total_tabs;
                        let all_btn = egui::Button::new(
                            RichText::new(t(lang, "common.all"))
                                .font(Self::font_semibold(10.5))
                                .color(if all_active {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                }),
                        )
                        .fill(if all_active {
                            ModeTheme::poe2().selection_bg
                        } else {
                            BG_CARD_ALT
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if all_active {
                                POE2_ACCENT
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .min_size(Vec2::new(40.0, 24.0));
                        if ui
                            .add(all_btn)
                            .on_hover_text(t(lang, "poe2.all_tabs_tip"))
                            .clicked()
                        {
                            for t in state.poe2_tabs.iter().filter(|t| !t.included) {
                                self.handle.send(TrackerCommand::TogglePoe2TabIncluded {
                                    tab_id: t.id.clone(),
                                    included: true,
                                });
                            }
                            self.poe2_ui.filter_to_selected_tab = false;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let new_btn = egui::Button::new(
                                RichText::new(if self.poe2_ui.new_tab_open {
                                    t(lang, "common.close")
                                } else {
                                    t(lang, "poe2.new_tab_btn")
                                })
                                .font(Self::font_semibold(10.5))
                                .color(POE2_ACCENT),
                            )
                            .fill(BG_CARD_ALT)
                            .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                            .min_size(Vec2::new(58.0, 24.0));
                            if ui.add(new_btn).clicked() {
                                self.poe2_ui.new_tab_open = !self.poe2_ui.new_tab_open;
                            }
                        });
                    });
                }

                // Inline virtual tab creator: always shown when 0 tabs exist, toggleable via `+ New` / `Close` once >= 1 tab exists.
                if self.poe2_ui.new_tab_open || !has_tabs {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(BG_CARD_ALT)
                        .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(8, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(t(lang, "poe2.new_virtual_tab"))
                                    .font(Self::font_semibold(9.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(4.0);
                            let nr = ui.add(
                                egui::TextEdit::singleline(&mut self.poe2_ui.new_tab_name)
                                    .desired_width(f32::INFINITY),
                            );
                            paint_faded_input_hint(
                                ui,
                                &nr,
                                self.poe2_ui.new_tab_name.is_empty(),
                                t(lang, "poe2.new_tab_name_hint"),
                                11.5,
                                5.0,
                            );
                            ui.add_space(6.0);
                            egui::ComboBox::from_id_salt("poe2_new_tab_kind_cb")
                                .selected_text(tf(
                                    lang,
                                    "poe2.tab_type_combo",
                                    &[("kind", &t_category(lang, &self.poe2_ui.new_tab_kind))],
                                ))
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for &k in crate::poe2_screenshot::POE2_TAB_KINDS {
                                        ui.selectable_value(
                                            &mut self.poe2_ui.new_tab_kind,
                                            k.to_string(),
                                            t_category(lang, k),
                                        );
                                    }
                                });
                            ui.add_space(6.0);
                            let create_btn = egui::Button::new(
                                RichText::new(t(lang, "poe2.create_tab_btn"))
                                    .font(Self::font_semibold(11.0))
                                    .color(Color32::from_rgb(16, 18, 24)),
                            )
                            .fill(POE2_ACCENT)
                            .min_size(Vec2::new(ui.available_width(), 24.0));
                            let submit_enter = nr.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if ui.add(create_btn).clicked() || submit_enter {
                                let nm = if self.poe2_ui.new_tab_name.trim().is_empty() {
                                    self.poe2_ui.new_tab_kind.clone()
                                } else {
                                    self.poe2_ui.new_tab_name.trim().to_string()
                                };
                                self.handle.send(TrackerCommand::CreatePoe2Tab {
                                    name: nm,
                                    tab_kind: self.poe2_ui.new_tab_kind.clone(),
                                });
                                self.poe2_ui.new_tab_name.clear();
                                self.poe2_ui.new_tab_open = false;
                            }
                        });
                }

                ui.add_space(8.0);
                let card_outer_w = rail_w;
                let card_inner_w = (card_outer_w - 16.0).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("poe2_virtual_tabs_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(card_outer_w);
                        ui.set_max_width(card_outer_w);
                        for tab in state.poe2_tabs.iter() {
                            let is_sel = self.poe2_ui.filter_to_selected_tab
                                && self.poe2_ui.selected_tab_id.as_deref()
                                    == Some(tab.id.as_str());
                            let item_cnt = state
                                .poe2_tab_item_counts
                                .get(&tab.id)
                                .copied()
                                .unwrap_or(0);

                            let bg_idx = ui.painter().add(egui::Shape::Noop);
                            let mut select_clicked = false;
                            let mut card_hovered = false;
                            let mut inner_action_interacted = false;

                            let frame_resp = egui::Frame::new()
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(card_inner_w);
                                    ui.set_max_width(card_inner_w);
                                    ui.spacing_mut().item_spacing.y = 3.0;

                                    // Row 1: [checkbox] [full clickable tab name area] [Scan] [x]
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(card_inner_w, 22.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_min_width(card_inner_w);
                                            ui.set_max_width(card_inner_w);
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
                                            let mut inc = tab.included;
                                            let cb_resp = ui.checkbox(&mut inc, "");
                                            if cb_resp.hovered() || cb_resp.clicked() {
                                                inner_action_interacted = true;
                                            }
                                            if cb_resp.changed() {
                                                self.handle.send(
                                                    TrackerCommand::TogglePoe2TabIncluded {
                                                        tab_id: tab.id.clone(),
                                                        included: inc,
                                                    },
                                                );
                                            }

                                            let scan_w = 48.0_f32;
                                            let del_w = 24.0_f32;
                                            let cb_w = cb_resp.rect.width();
                                            let name_w = (card_inner_w
                                                - cb_w
                                                - scan_w
                                                - del_w
                                                - 18.0)
                                                .max(36.0);
                                            let (name_rect, name_resp) = ui.allocate_exact_size(
                                                Vec2::new(name_w, 22.0),
                                                egui::Sense::click(),
                                            );
                                            if name_resp.hovered() {
                                                card_hovered = true;
                                                ui.ctx()
                                                    .set_cursor_icon(egui::CursorIcon::PointingHand);
                                            }
                                            if name_resp.clicked() {
                                                select_clicked = true;
                                            }
                                            let np = ui.painter_at(name_rect);
                                            let name_col = if is_sel {
                                                POE2_ACCENT
                                            } else {
                                                TEXT_PRIMARY
                                            };
                                            let name_galley = np.layout(
                                                tab.name.clone(),
                                                Self::font_semibold(12.0),
                                                name_col,
                                                f32::INFINITY,
                                            );
                                            np.galley(
                                                egui::pos2(
                                                    name_rect.left(),
                                                    name_rect.center().y
                                                        - name_galley.size().y * 0.5,
                                                ),
                                                name_galley,
                                                name_col,
                                            );

                                            let scan_resp = ui
                                                .add_enabled(
                                                    !state.poe2_parsing_screenshot,
                                                    egui::Button::new(
                                                        RichText::new(t(lang, "poe2.scan_btn"))
                                                            .font(Self::font_semibold(10.0))
                                                            .color(POE2_ACCENT),
                                                    )
                                                    .min_size(Vec2::new(scan_w, 20.0)),
                                                )
                                                .on_hover_text(t(lang, "poe2.scan_tip"));
                                            if scan_resp.hovered() || scan_resp.clicked() {
                                                inner_action_interacted = true;
                                            }
                                            if scan_resp.clicked() {
                                                let changed = self.poe2_ui.selected_tab_id.as_deref()
                                                    != Some(tab.id.as_str());
                                                self.poe2_ui.selected_tab_id =
                                                    Some(tab.id.clone());
                                                self.poe2_ui.filter_to_selected_tab = true;
                                                if changed {
                                                    self.poe2_ui.selected_augment_sub_tab.clear();
                                                }
                                                let sub_tab =
                                                    self.active_poe2_sub_tab_for(&tab.tab_kind);
                                                self.spawn_poe2_file_picker_for_tab(
                                                    tab.id.clone(),
                                                    tab.tab_kind.clone(),
                                                    sub_tab,
                                                );
                                            }

                                            let del_resp = ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("x")
                                                            .font(Self::font_mono(10.0))
                                                            .color(TEXT_MUTED),
                                                    )
                                                    .min_size(Vec2::new(del_w, 20.0)),
                                                )
                                                .on_hover_text(t(lang, "poe2.delete_tab_tip"));
                                            if del_resp.hovered() || del_resp.clicked() {
                                                inner_action_interacted = true;
                                            }
                                            if del_resp.clicked() {
                                                self.handle.send(
                                                    TrackerCommand::DeletePoe2Tab(tab.id.clone()),
                                                );
                                            }
                                        },
                                    );

                                    // Row 2: full-width clickable tab metadata
                                    let scan_meta = tab
                                        .last_scanned_at
                                        .map(|ts| {
                                            let tm = ts.with_timezone(&Local).format("%H:%M").to_string();
                                            tf(lang, "poe2.updated_at", &[("time", &tm)])
                                        })
                                        .unwrap_or_else(|| t(lang, "poe2.not_scanned").to_string());
                                    let cnt_s = item_cnt.to_string();
                                    let meta_txt = tf(
                                        lang,
                                        "poe2.tab_meta_row",
                                        &[
                                            ("kind", &t_category(lang, &tab.tab_kind)),
                                            ("count", &cnt_s),
                                            ("scan", &scan_meta),
                                        ],
                                    );
                                    let (meta_rect, meta_resp) = ui.allocate_exact_size(
                                        Vec2::new(card_inner_w, 16.0),
                                        egui::Sense::click(),
                                    );
                                    if meta_resp.hovered() {
                                        card_hovered = true;
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if meta_resp.clicked() {
                                        select_clicked = true;
                                    }
                                    let mp = ui.painter_at(meta_rect);
                                    let meta_galley = mp.layout(
                                        meta_txt,
                                        FontId::proportional(10.0),
                                        TEXT_MUTED,
                                        f32::INFINITY,
                                    );
                                    mp.galley(
                                        egui::pos2(
                                            meta_rect.left(),
                                            meta_rect.center().y - meta_galley.size().y * 0.5,
                                        ),
                                        meta_galley,
                                        TEXT_MUTED,
                                    );
                                });

                            // Also catch clicks on the card padding border when not hitting an inner button
                            let card_rect = egui::Rect::from_min_size(
                                frame_resp.response.rect.min,
                                Vec2::new(card_outer_w, frame_resp.response.rect.height()),
                            );
                            if !inner_action_interacted {
                                let ptr_clicked_in_card = ui.ctx().input(|i| {
                                    i.pointer.primary_clicked()
                                        && i.pointer
                                            .interact_pos()
                                            .is_some_and(|p| card_rect.contains(p))
                                });
                                if ptr_clicked_in_card {
                                    select_clicked = true;
                                }
                            }

                            if select_clicked {
                                if self.poe2_ui.selected_tab_id.as_deref() != Some(tab.id.as_str())
                                {
                                    self.poe2_ui.selected_augment_sub_tab.clear();
                                }
                                self.poe2_ui.selected_tab_id = Some(tab.id.clone());
                                self.poe2_ui.filter_to_selected_tab = true;
                            }

                            let card_bg = if is_sel {
                                Color32::from_rgb(31, 24, 21)
                            } else if card_hovered {
                                Color32::from_rgb(24, 29, 41)
                            } else {
                                BG_CARD_ALT
                            };
                            let border = if is_sel {
                                POE2_ACCENT_DIM
                            } else if card_hovered {
                                BORDER_STRONG
                            } else {
                                BORDER_SUBTLE
                            };
                            ui.painter().set(
                                bg_idx,
                                egui::Shape::rect_filled(
                                    card_rect,
                                    CornerRadius::same(4),
                                    card_bg,
                                ),
                            );
                            ui.painter().rect_stroke(
                                card_rect,
                                CornerRadius::same(4),
                                Stroke::new(1.0_f32, border),
                                egui::StrokeKind::Inside,
                            );
                            ui.add_space(6.0);
                        }
                    });
            });

            // Right Column: Import Toolbar + Optional Review Panel or Valuation Table
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, avail_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);

                    // Top Toolbar Card
                    column_card(ui, right_w, 0.0, |ui| {
                        let has_target = active_target.is_some();
                        let capturing = self
                            .poe2_ui
                            .capture_in_flight
                            .load(std::sync::atomic::Ordering::Acquire);
                        let capture_allowed = state
                            .screenshot_consent
                            .as_ref()
                            .is_some_and(|c| c.screen_capture_allowed);
                        let busy = state.poe2_parsing_screenshot || capturing;
                        let bar_h = TOOLBAR_ROW_H;
                        let wide_row1 = ui.available_width()
                            >= if lang == AppLanguage::English {
                                820.0
                            } else {
                                940.0
                            };
                        toolbar_row(ui, bar_h, |ui| {
                            if let Some(ref tgt) = active_target {
                                ui.label(
                                    RichText::new(if wide_row1 {
                                        t(lang, "poe2.tab_type_selection")
                                    } else {
                                        t(lang, "poe2.tab_type_short")
                                    })
                                    .font(Self::font_semibold(11.0))
                                    .color(TEXT_SECONDARY),
                                );
                                let mut cur_kind = crate::db::canonicalize_poe2_tab_kind(&tgt.tab_kind).to_string();
                                egui::ComboBox::from_id_salt("poe2_active_tab_kind_cb")
                                    .selected_text(t_category(lang, cur_kind.as_str()))
                                    .width(if wide_row1 { 108.0 } else { 96.0 })
                                    .show_ui(ui, |ui| {
                                        for &k in crate::poe2_screenshot::POE2_TAB_KINDS {
                                            if ui
                                                .selectable_value(
                                                    &mut cur_kind,
                                                    k.to_string(),
                                                    t_category(lang, k),
                                                )
                                                .changed()
                                            {
                                                if !crate::db::is_poe2_augment_tab_kind(&cur_kind) {
                                                    self.poe2_ui.selected_augment_sub_tab.clear();
                                                }
                                                self.handle.send(
                                                    TrackerCommand::UpdatePoe2TabMeta {
                                                        tab_id: tgt.id.clone(),
                                                        name: tgt.name.clone(),
                                                        tab_kind: cur_kind.clone(),
                                                    },
                                                );
                                            }
                                        }
                                    });
                            } else {
                                ui.label(
                                    RichText::new(t(lang, "poe2.create_tab_hint"))
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_MUTED),
                                );
                            }

                            let capture_btn = egui::Button::new(
                                RichText::new(if capturing {
                                    t(lang, "poe2.capturing")
                                } else {
                                    t(lang, "poe2.capture_area_btn")
                                })
                                .font(Self::font_semibold(11.5))
                                .color(if has_target && !busy {
                                    Color32::from_rgb(16, 18, 24)
                                } else {
                                    TEXT_MUTED
                                }),
                            )
                            .fill(if has_target && !busy {
                                POE2_ACCENT
                            } else {
                                BG_CARD_ALT
                            })
                            .min_size(Vec2::new(98.0, bar_h));
                            if ui
                                .add_enabled(has_target && !busy, capture_btn)
                                .on_hover_text(t(lang, "poe2.capture_area_tip"))
                                .clicked()
                            {
                                if capture_allowed {
                                    self.poe2_ui.capture_consent_prompt_open = false;
                                    if let Some(ref tgt) = active_target {
                                        let sub_tab = self.active_poe2_sub_tab_for(&tgt.tab_kind);
                                        self.spawn_poe2_area_capture_for_tab(
                                            ui.ctx(),
                                            lang,
                                            tgt.id.clone(),
                                            tgt.tab_kind.clone(),
                                            sub_tab,
                                        );
                                    }
                                } else {
                                    self.poe2_ui.capture_consent_prompt_open =
                                        !self.poe2_ui.capture_consent_prompt_open;
                                }
                            }

                            let import_btn = egui::Button::new(
                                RichText::new(if wide_row1 {
                                    t(lang, "poe2.import_screenshot_btn")
                                } else {
                                    t(lang, "common.import")
                                })
                                .font(Self::font_semibold(11.5))
                                .color(if has_target && !busy {
                                    POE2_ACCENT
                                } else {
                                    TEXT_MUTED
                                }),
                            )
                            .fill(BG_CARD_ALT)
                            .stroke(Stroke::new(
                                1.0_f32,
                                if has_target && !busy {
                                    POE2_ACCENT_DIM
                                } else {
                                    BORDER_SUBTLE
                                },
                            ))
                            .min_size(Vec2::new(if wide_row1 { 122.0 } else { 66.0 }, bar_h));
                            if ui
                                .add_enabled(has_target && !busy, import_btn)
                                .on_hover_text(t(lang, "poe2.import_screenshot_tip"))
                                .clicked()
                            {
                                if let Some(ref tgt) = active_target {
                                    let sub_tab = self.active_poe2_sub_tab_for(&tgt.tab_kind);
                                    self.spawn_poe2_file_picker_for_tab(
                                        tgt.id.clone(),
                                        tgt.tab_kind.clone(),
                                        sub_tab,
                                    );
                                }
                            }

                            if ui
                                .add_enabled(
                                    has_target && !busy,
                                    egui::Button::new(if wide_row1 {
                                        t(lang, "poe2.paste_btn")
                                    } else {
                                        t(lang, "poe2.paste_short")
                                    })
                                    .min_size(Vec2::new(if wide_row1 { 96.0 } else { 56.0 }, bar_h)),
                                )
                                .on_hover_text(t(lang, "poe2.paste_tip"))
                                .clicked()
                            {
                                if let Some(ref tgt) = active_target {
                                    let sub_tab = self.active_poe2_sub_tab_for(&tgt.tab_kind);
                                    self.spawn_poe2_clipboard_paste_for_tab(
                                        tgt.id.clone(),
                                        tgt.tab_kind.clone(),
                                        sub_tab,
                                    );
                                }
                            }

                            if ui
                                .add_enabled(
                                    has_target,
                                    egui::Button::new(if self.poe2_ui.manual_add_open {
                                        if wide_row1 {
                                            t(lang, "poe2.hide_add_item")
                                        } else {
                                            t(lang, "common.hide")
                                        }
                                    } else if wide_row1 {
                                        t(lang, "poe2.add_item_btn")
                                    } else {
                                        t(lang, "poe2.add_item_short")
                                    })
                                    .min_size(Vec2::new(if wide_row1 { 86.0 } else { 60.0 }, bar_h)),
                                )
                                .clicked()
                            {
                                self.poe2_ui.manual_add_open = !self.poe2_ui.manual_add_open;
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let can_snap = !state.poe2_priced_items.is_empty();
                                let snap_btn = egui::Button::new(
                                    RichText::new(if wide_row1 {
                                        t(lang, "snapshots.take_snapshot")
                                    } else {
                                        t(lang, "poe2.snapshot_short")
                                    })
                                    .font(Self::font_semibold(11.0))
                                    .color(if can_snap { POE2_ACCENT } else { TEXT_MUTED }),
                                )
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if can_snap { POE2_ACCENT_DIM } else { BORDER_SUBTLE },
                                ))
                                .min_size(Vec2::new(if wide_row1 { 100.0 } else { 76.0 }, bar_h));
                                if ui.add_enabled(can_snap, snap_btn).clicked() {
                                    self.handle.send(TrackerCommand::TakePoe2Snapshot);
                                }
                            });
                        });

                        if self.poe2_ui.capture_consent_prompt_open && !capture_allowed {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(28, 22, 20))
                                .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(t(lang, "poe2.capture_perm_title"))
                                                .font(Self::font_semibold(10.5))
                                                .color(POE2_ACCENT),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let cancel_btn = egui::Button::new(
                                                    RichText::new(t(lang, "common.cancel"))
                                                        .font(FontId::proportional(11.0))
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .fill(BG_CARD_ALT)
                                                .min_size(Vec2::new(62.0, 24.0));
                                                if ui.add(cancel_btn).clicked() {
                                                    self.poe2_ui.capture_consent_prompt_open =
                                                        false;
                                                }
                                                let allow_btn = egui::Button::new(
                                                    RichText::new(t(lang, "poe2.allow_capture_btn"))
                                                        .font(Self::font_semibold(11.0))
                                                        .color(Color32::from_rgb(16, 18, 24)),
                                                )
                                                .fill(POE2_ACCENT)
                                                .min_size(Vec2::new(146.0, 24.0));
                                                if ui.add(allow_btn).clicked() {
                                                    self.poe2_ui.capture_consent_prompt_open =
                                                        false;
                                                    self.handle.send(
                                                        TrackerCommand::SetPoe2ScreenCaptureConsent(
                                                            true,
                                                        ),
                                                    );
                                                    if let Some(ref tgt) = active_target {
                                                        let sub_tab =
                                                            self.active_poe2_sub_tab_for(&tgt.tab_kind);
                                                        self.spawn_poe2_area_capture_for_tab(
                                                            ui.ctx(),
                                                            lang,
                                                            tgt.id.clone(),
                                                            tgt.tab_kind.clone(),
                                                            sub_tab,
                                                        );
                                                    }
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    let dir_s = crate::poe2_screenshot::default_screenshots_dir()
                                        .display()
                                        .to_string();
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "poe2.capture_perm_body_dir",
                                            &[("dir", &dir_s)],
                                        ))
                                        .font(FontId::proportional(10.8))
                                        .color(TEXT_SECONDARY),
                                    );
                                });
                        }

                        if self.poe2_ui.manual_add_open {
                            if let Some(ref tgt) = active_target {
                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(6.0);
                                toolbar_row(ui, bar_h, |ui| {
                                    let add_target_lbl = if crate::db::is_poe2_augment_tab_kind(
                                        &tgt.tab_kind,
                                    ) && !self.poe2_ui.selected_augment_sub_tab.is_empty()
                                    {
                                        format!(
                                            "{} · {}",
                                            tgt.name, self.poe2_ui.selected_augment_sub_tab
                                        )
                                    } else {
                                        tgt.name.clone()
                                    };
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "poe2.add_to_tab",
                                            &[("tab", &add_target_lbl)],
                                        ))
                                        .font(Self::font_semibold(11.0))
                                        .color(TEXT_SECONDARY),
                                    );
                                    let qr = ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.poe2_ui.manual_item_query,
                                        )
                                        .desired_width(220.0),
                                    );
                                    paint_faded_input_hint(
                                        ui,
                                        &qr,
                                        self.poe2_ui.manual_item_query.is_empty(),
                                        "Divine Orb, Exalted Orb, Soul Core...",
                                        11.5,
                                        5.0,
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut self.poe2_ui.manual_item_qty)
                                            .range(1..=999_999)
                                            .prefix(t(lang, "poe2.qty_prefix")),
                                    );
                                    let can_add = !self.poe2_ui.manual_item_query.trim().is_empty();
                                    if ui
                                        .add_enabled(
                                            can_add,
                                            egui::Button::new(t(lang, "common.add"))
                                                .min_size(Vec2::new(54.0, bar_h)),
                                        )
                                        .clicked()
                                    {
                                        self.handle.send(TrackerCommand::AddPoe2ManualItem {
                                            tab_id: tgt.id.clone(),
                                            sub_tab: self.active_poe2_sub_tab_for(&tgt.tab_kind),
                                            name: self.poe2_ui.manual_item_query.trim().to_string(),
                                            quantity: self.poe2_ui.manual_item_qty.max(1),
                                        });
                                        self.poe2_ui.manual_item_query.clear();
                                        self.poe2_ui.manual_item_qty = 1;
                                    }
                                });
                                let q_trim = self.poe2_ui.manual_item_query.trim();
                                if q_trim.len() >= 2 {
                                    let sugg_hit = self
                                        .poe2_ui
                                        .manual_sugg_stamp
                                        .as_ref()
                                        .is_some_and(|(gen, q)| {
                                            *gen == state.poe2_prices_gen && q == q_trim
                                        });
                                    if !sugg_hit {
                                        let q_low = q_trim.to_ascii_lowercase();
                                        let mut suggestions: Vec<(String, f64)> = state
                                            .poe2_prices
                                            .by_name
                                            .values()
                                            .filter(|e| contains_case_insensitive(&e.name, &q_low))
                                            .map(|e| (e.name.clone(), e.exalted_value))
                                            .collect();
                                        suggestions.sort_by(|a, b| b.1.total_cmp(&a.1));
                                        suggestions.truncate(6);
                                        self.poe2_ui.manual_sugg_cache = suggestions;
                                        self.poe2_ui.manual_sugg_stamp =
                                            Some((state.poe2_prices_gen, q_trim.to_string()));
                                    }
                                    if !self.poe2_ui.manual_sugg_cache.is_empty() {
                                        ui.add_space(4.0);
                                        let mut picked_sugg: Option<String> = None;
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                            for (nm, ex) in &self.poe2_ui.manual_sugg_cache {
                                                if ui
                                                    .small_button(format!(
                                                        "{nm} ({})",
                                                        format_exalted_or_div(*ex, div_rate)
                                                    ))
                                                    .clicked()
                                                {
                                                    picked_sugg = Some(nm.clone());
                                                }
                                            }
                                        });
                                        if let Some(nm) = picked_sugg {
                                            self.poe2_ui.manual_item_query = nm;
                                        }
                                    }
                                }
                            }
                        }

                        // Augment 5-sub-tab strip (Runes, Kalguuran Runes, Soul Cores, Idols, Ancient Augments)
                        let active_is_augment = self.poe2_ui.filter_to_selected_tab
                            && active_target
                                .as_ref()
                                .is_some_and(|t| crate::db::is_poe2_augment_tab_kind(&t.tab_kind));
                        if active_is_augment {
                            if let Some(ref tgt) = active_target {
                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(6.0);
                                let mut sub_counts = [0usize; 5];
                                let mut all_sub_cnt = 0usize;
                                for it in state.poe2_raw_items.iter() {
                                    if it.tab_id == tgt.id {
                                        all_sub_cnt += 1;
                                        if let Some(pos) = crate::db::POE2_AUGMENT_SUB_TABS
                                            .iter()
                                            .position(|s| s.eq_ignore_ascii_case(&it.sub_tab))
                                        {
                                            sub_counts[pos] += 1;
                                        }
                                    }
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                    ui.label(
                                        RichText::new(t(lang, "poe2.augment_sub_tabs_hint"))
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    let all_lbl = if all_sub_cnt > 0 {
                                        format!("{} ({all_sub_cnt})", t(lang, "common.all"))
                                    } else {
                                        t(lang, "common.all").to_string()
                                    };
                                    if toolbar_toggle_pill(
                                        ui,
                                        &all_lbl,
                                        self.poe2_ui.selected_augment_sub_tab.is_empty(),
                                        24.0,
                                        ModeTheme::poe2(),
                                    ) {
                                        self.poe2_ui.selected_augment_sub_tab.clear();
                                    }
                                    for (idx, &sub_name) in
                                        crate::db::POE2_AUGMENT_SUB_TABS.iter().enumerate()
                                    {
                                        let cnt = sub_counts[idx];
                                        let pill_lbl = if cnt > 0 {
                                            format!("{sub_name} ({cnt})")
                                        } else {
                                            sub_name.to_string()
                                        };
                                        let is_active = self
                                            .poe2_ui
                                            .selected_augment_sub_tab
                                            .eq_ignore_ascii_case(sub_name);
                                        if toolbar_toggle_pill(
                                            ui,
                                            &pill_lbl,
                                            is_active,
                                            24.0,
                                            ModeTheme::poe2(),
                                        ) {
                                            self.poe2_ui.selected_augment_sub_tab =
                                                sub_name.to_string();
                                        }
                                    }
                                });
                            }
                        }

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        // Filter & unit strip (unified fixed-height vertically centered toolbar)
                        let inner_w = ui.available_width();
                        let cat_cb_w = if lang == AppLanguage::English { 134.0 } else { 150.0 };
                        let non_search_w = if lang == AppLanguage::English { 490.0 } else { 545.0 };
                        let search_w = (inner_w - non_search_w).clamp(115.0, 290.0);
                        toolbar_row(ui, bar_h, |ui| {
                            render_search_input_with_actions(
                                ui,
                                "poe2_stash_search_input",
                                &mut self.poe2_ui.stash_search,
                                t(lang, "poe2.filter_placeholder"),
                                search_w,
                                bar_h,
                            );
                            egui::ComboBox::from_id_salt("poe2_filter_cat_cb")
                                .selected_text(tf(
                                    lang,
                                    "stash.category_filter",
                                    &[("cat", &t_category(lang, &self.poe2_ui.stash_category))],
                                ))
                                .width(cat_cb_w)
                                .show_ui(ui, |ui| {
                                    for &c in POE2_STASH_CATEGORIES {
                                        ui.selectable_value(
                                            &mut self.poe2_ui.stash_category,
                                            c.to_string(),
                                            t_category(lang, c),
                                        );
                                    }
                                });
                            if toolbar_toggle_pill(
                                ui,
                                t(lang, "poe2.selected_tab_btn"),
                                self.poe2_ui.filter_to_selected_tab,
                                bar_h,
                                ModeTheme::poe2(),
                            ) {
                                self.poe2_ui.filter_to_selected_tab = true;
                            }
                            if toolbar_toggle_pill(
                                ui,
                                t(lang, "poe2.all_tabs_btn"),
                                !self.poe2_ui.filter_to_selected_tab,
                                bar_h,
                                ModeTheme::poe2(),
                            ) {
                                self.poe2_ui.filter_to_selected_tab = false;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if toolbar_toggle_pill(
                                    ui,
                                    t(lang, "common.exalted"),
                                    self.poe2_ui.table_unit == Poe2CurrencyUnit::Exalted,
                                    bar_h,
                                    ModeTheme::poe2(),
                                ) {
                                    self.poe2_ui.table_unit = Poe2CurrencyUnit::Exalted;
                                }
                                if toolbar_toggle_pill(
                                    ui,
                                    t(lang, "common.divine"),
                                    self.poe2_ui.table_unit == Poe2CurrencyUnit::Divine,
                                    bar_h,
                                    ModeTheme::poe2(),
                                ) {
                                    self.poe2_ui.table_unit = Poe2CurrencyUnit::Divine;
                                }
                            });
                        });
                    });

                    if hovering_drop {
                        if let Some(ref tgt) = active_target {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(Color32::from_rgb(36, 26, 20))
                                .stroke(Stroke::new(1.0_f32, POE2_ACCENT))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(tf(
                                            lang,
                                            "poe2.drop_banner",
                                            &[
                                                ("tab", &tgt.name),
                                                ("kind", &t_category(lang, &tgt.tab_kind)),
                                            ],
                                        ))
                                        .font(Self::font_semibold(12.0))
                                        .color(POE2_ACCENT),
                                    );
                                });
                        }
                    }

                    if state.poe2_parsing_screenshot {
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(30, 23, 19))
                            .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(t(lang, "poe2.parsing_offline"))
                                        .font(Self::font_semibold(11.5))
                                        .color(POE2_ACCENT),
                                );
                            });
                    } else if let Some(ref err) = state.poe2_parse_error {
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(Color32::from_rgb(38, 20, 22))
                            .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(err)
                                        .font(FontId::proportional(11.5))
                                        .color(ACCENT_RED),
                                );
                            });
                    }

                    ui.add_space(12.0);
                    let main_card_h = ui.available_height().max(220.0);

                    // Interactive Screenshot Verification & Apply Panel
                    if self.poe2_ui.review_preview_tex.is_some()
                        || !self.poe2_ui.review_tab_id.is_empty()
                    {
                        column_card(ui, right_w, main_card_h, |ui| {
                            let review_is_augment =
                                crate::db::is_poe2_augment_tab_kind(&self.poe2_ui.review_tab_kind);
                            let target_tab_name = state
                                .poe2_tabs
                                .iter()
                                .find(|t| t.id == self.poe2_ui.review_tab_id)
                                .map(|t| t.name.clone())
                                .unwrap_or_else(|| t(lang, "poe2.selected_tab_btn").to_string());
                            let target_tab_display =
                                if review_is_augment && !self.poe2_ui.review_sub_tab.is_empty() {
                                    format!("{target_tab_name} · {}", self.poe2_ui.review_sub_tab)
                                } else {
                                    target_tab_name.clone()
                                };

                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(tf(
                                        lang,
                                        "poe2.verify_screenshot",
                                        &[("tab", &target_tab_display)],
                                    ))
                                    .font(Self::font_semibold(11.0))
                                    .color(POE2_ACCENT),
                                );
                                let slots_s = self.poe2_ui.review_detected_slots.to_string();
                                let matched_s = self.poe2_ui.review_rows.len().to_string();
                                let icons_s = self.poe2_ui.review_template_count.to_string();
                                let ms_s = self.poe2_ui.review_elapsed_ms.to_string();
                                ui.label(
                                    RichText::new(tf(
                                        lang,
                                        "poe2.review_stats",
                                        &[
                                            ("src", &self.poe2_ui.review_source),
                                            ("slots", &slots_s),
                                            ("matched", &matched_s),
                                            ("icons", &icons_s),
                                            ("ms", &ms_s),
                                        ],
                                    ))
                                    .font(Self::font_mono(10.5))
                                    .color(TEXT_MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let can_apply = self.poe2_ui.review_quality_warning.is_none()
                                            || !self.poe2_ui.review_rows.is_empty();
                                        let apply_btn = egui::Button::new(
                                            RichText::new(t(lang, "poe2.apply_to_tab"))
                                                .font(Self::font_semibold(11.5))
                                                .color(if can_apply {
                                                    Color32::from_rgb(16, 18, 24)
                                                } else {
                                                    TEXT_MUTED
                                                }),
                                        )
                                        .fill(if can_apply { POE2_ACCENT } else { BG_CARD_ALT })
                                        .min_size(Vec2::new(104.0, 26.0));
                                        if ui.add_enabled(can_apply, apply_btn).clicked() {
                                            let apply_sub = if review_is_augment {
                                                let c = crate::db::canonicalize_poe2_augment_sub_tab(
                                                    &self.poe2_ui.review_sub_tab,
                                                );
                                                if c.is_empty() {
                                                    "Runes".to_string()
                                                } else {
                                                    c.to_string()
                                                }
                                            } else {
                                                String::new()
                                            };
                                            let items: Vec<crate::db::Poe2VirtualItem> = self
                                                .poe2_ui
                                                .review_rows
                                                .iter()
                                                .filter(|r| !r.name.trim().is_empty() && r.quantity > 0)
                                                .map(|r| {
                                                    let key = r.name.trim().to_ascii_lowercase();
                                                    let entry = state.poe2_prices.by_name.get(&key);
                                                    let icon = state
                                                        .poe2_prices
                                                        .icon_for(&r.name)
                                                        .map(str::to_string)
                                                        .unwrap_or_else(|| r.icon.clone());
                                                    let cat = entry
                                                        .map(|e| e.category.clone())
                                                        .filter(|c| !c.is_empty())
                                                        .unwrap_or_else(|| r.category.clone());
                                                    crate::db::Poe2VirtualItem {
                                                        id: 0,
                                                        tab_id: self.poe2_ui.review_tab_id.clone(),
                                                        league: state.config.poe2_league.clone(),
                                                        sub_tab: apply_sub.clone(),
                                                        name: entry
                                                            .map(|e| e.name.clone())
                                                            .unwrap_or_else(|| {
                                                                r.name.trim().to_string()
                                                            }),
                                                        category: cat,
                                                        quantity: r.quantity,
                                                        icon,
                                                        confidence: r.confidence,
                                                    }
                                                })
                                                .collect();
                                            if !apply_sub.is_empty()
                                                && !self.poe2_ui.selected_augment_sub_tab.is_empty()
                                            {
                                                self.poe2_ui.selected_augment_sub_tab =
                                                    apply_sub.clone();
                                            }
                                            self.handle.send(TrackerCommand::ApplyPoe2ParsedTab {
                                                tab_id: self.poe2_ui.review_tab_id.clone(),
                                                sub_tab: apply_sub,
                                                merge: self.poe2_ui.review_merge_mode,
                                                items,
                                                take_snapshot: self.poe2_ui.review_take_snapshot,
                                            });
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(t(lang, "common.discard"))
                                                    .min_size(Vec2::new(68.0, 26.0)),
                                            )
                                            .clicked()
                                        {
                                            self.handle
                                                .send(TrackerCommand::DismissPoe2ScreenshotPreview);
                                        }
                                    },
                                );
                            });

                            ui.add_space(4.0);
                            toolbar_row(ui, 24.0, |ui| {
                                if review_is_augment {
                                    ui.label(
                                        RichText::new(t(lang, "poe2.sub_tab_lbl"))
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_SECONDARY),
                                    );
                                    if self.poe2_ui.review_sub_tab.is_empty() {
                                        self.poe2_ui.review_sub_tab = "Runes".to_string();
                                    }
                                    egui::ComboBox::from_id_salt("poe2_review_sub_tab_cb")
                                        .selected_text(&self.poe2_ui.review_sub_tab)
                                        .width(138.0)
                                        .show_ui(ui, |ui| {
                                            for &s in crate::db::POE2_AUGMENT_SUB_TABS {
                                                ui.selectable_value(
                                                    &mut self.poe2_ui.review_sub_tab,
                                                    s.to_string(),
                                                    s,
                                                );
                                            }
                                        });
                                }
                                ui.checkbox(
                                    &mut self.poe2_ui.review_merge_mode,
                                    RichText::new(t(lang, "poe2.merge_update_mode"))
                                        .font(FontId::proportional(11.0))
                                        .color(TEXT_SECONDARY),
                                )
                                .on_hover_text(t(lang, "poe2.merge_update_tip"));
                                ui.checkbox(
                                    &mut self.poe2_ui.review_take_snapshot,
                                    RichText::new(t(lang, "poe2.record_snapshot"))
                                        .font(FontId::proportional(11.0))
                                        .color(TEXT_SECONDARY),
                                );
                            });

                            if let Some(ref warn_msg) = self.poe2_ui.review_quality_warning {
                                ui.add_space(6.0);
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(44, 24, 22))
                                    .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new(t(lang, "poe2.quality_failed"))
                                                .font(Self::font_semibold(10.5))
                                                .color(ACCENT_RED),
                                        );
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(warn_msg)
                                                .font(FontId::proportional(11.0))
                                                .color(TEXT_PRIMARY),
                                        );
                                    });
                            }

                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    RichText::new(t(lang, "poe2.experimental_prefix"))
                                        .font(Self::font_semibold(10.5))
                                        .color(ACCENT_AMBER),
                                );
                                ui.label(
                                    RichText::new(t(lang, "poe2.experimental_review_note"))
                                        .font(FontId::proportional(10.5))
                                        .color(TEXT_MUTED),
                                );
                                if Self::render_hyperlink_text(
                                    ui,
                                    "dwea@poewealth.cc",
                                    t(lang, "poe2.email_feedback_tip"),
                                ) {
                                    ui.ctx().copy_text("dwea@poewealth.cc".to_string());
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(
                                        "mailto:dwea@poewealth.cc?subject=PoE%202%20Screenshot%20Parser%20Feedback",
                                    ));
                                }
                            });

                            ui.add_space(6.0);
                            let body_w = ui.available_width();
                            let body_h = ui.available_height().max(160.0);
                            let preview_side = if body_w >= 680.0 {
                                232.0_f32.min(body_h - 8.0).max(160.0)
                            } else {
                                0.0
                            };
                            let table_w = if preview_side > 0.0 {
                                (body_w - preview_side - 14.0).max(260.0)
                            } else {
                                body_w
                            };

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 14.0;

                                // Left: Cropped stash preview with live detected slot boxes
                                if preview_side > 0.0 {
                                    if let Some(ref tex) = self.poe2_ui.review_preview_tex {
                                        let (img_rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(preview_side),
                                            egui::Sense::hover(),
                                        );
                                        let p = ui.painter();
                                        p.image(
                                            tex.id(),
                                            img_rect,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                        p.rect_stroke(
                                            img_rect,
                                            CornerRadius::same(2),
                                            Stroke::new(1.0_f32, BORDER_STRONG),
                                            egui::StrokeKind::Inside,
                                        );
                                        for (idx, row) in self.poe2_ui.review_rows.iter().enumerate()
                                        {
                                            let [nx0, ny0, nx1, ny1] = row.norm_rect;
                                            if nx1 <= nx0 || ny1 <= ny0 {
                                                continue;
                                            }
                                            let r = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    img_rect.left() + nx0 * img_rect.width(),
                                                    img_rect.top() + ny0 * img_rect.height(),
                                                ),
                                                egui::pos2(
                                                    img_rect.left() + nx1 * img_rect.width(),
                                                    img_rect.top() + ny1 * img_rect.height(),
                                                ),
                                            );
                                            let is_hov =
                                                self.poe2_ui.review_hovered_idx == Some(idx);
                                            let col = if is_hov {
                                                Color32::from_rgb(255, 224, 150)
                                            } else if row.confidence < 0.55 || row.qty_uncertain {
                                                ACCENT_AMBER
                                            } else {
                                                POE2_ACCENT
                                            };
                                            p.rect_stroke(
                                                r,
                                                CornerRadius::same(1),
                                                Stroke::new(if is_hov { 2.0_f32 } else { 1.1_f32 }, col),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                    }
                                }

                                // Right: Editable detected items list + quick add missed item
                                ui.allocate_ui_with_layout(
                                    Vec2::new(table_w, body_h),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        let mut remove_idx: Option<usize> = None;
                                        let mut hovered_now: Option<usize> = None;
                                        let scroll_h = (body_h - 42.0).max(110.0);
                                        egui::ScrollArea::vertical()
                                            .id_salt("poe2_review_rows_scroll")
                                            .auto_shrink([false, false])
                                            .max_height(scroll_h)
                                            .show(ui, |ui| {
                                                if self.poe2_ui.review_rows.is_empty() {
                                                    let empty_msg = if self
                                                        .poe2_ui
                                                        .review_quality_warning
                                                        .is_some()
                                                    {
                                                        t(lang, "poe2.review_rejected_empty")
                                                    } else {
                                                        t(lang, "poe2.review_no_matches")
                                                    };
                                                    ui.label(
                                                        RichText::new(empty_msg)
                                                            .font(FontId::proportional(11.5))
                                                            .color(TEXT_MUTED),
                                                    );
                                                }
                                                for (idx, row) in
                                                    self.poe2_ui.review_rows.iter_mut().enumerate()
                                                {
                                                    let unit_ex = state
                                                        .poe2_prices
                                                        .by_name
                                                        .get(&row.name.trim().to_ascii_lowercase())
                                                        .map(|e| e.exalted_value)
                                                        .unwrap_or_else(|| {
                                                            if row.name.eq_ignore_ascii_case("Exalted Orb") {
                                                                1.0
                                                            } else if row.name.eq_ignore_ascii_case("Divine Orb") {
                                                                div_rate
                                                            } else {
                                                                row.unit_exalted
                                                            }
                                                        });
                                                    let total_ex = unit_ex * row.quantity as f64;
                                                    let row_resp = egui::Frame::new()
                                                        .fill(if idx % 2 == 1 {
                                                            Color32::from_rgba_unmultiplied(
                                                                255, 255, 255, 4,
                                                            )
                                                        } else {
                                                            Color32::TRANSPARENT
                                                        })
                                                        .inner_margin(Margin::symmetric(4, 3))
                                                        .show(ui, |ui| {
                                                            ui.set_min_width(ui.available_width());
                                                            ui.horizontal(|ui| {
                                                                let (ir, _) = ui.allocate_exact_size(
                                                                    Vec2::splat(20.0),
                                                                    egui::Sense::hover(),
                                                                );
                                                                let ic_url = state
                                                                    .poe2_prices
                                                                    .icon_for(&row.name)
                                                                    .unwrap_or(&row.icon);
                                                                if !ic_url.is_empty() {
                                                                    let _ = self
                                                                        .icons
                                                                        .get_or_request(ic_url);
                                                                    self.icons.paint_icon_in_rect(
                                                                        ui.painter(),
                                                                        ir,
                                                                        ic_url,
                                                                    );
                                                                }
                                                                let name_w =
                                                                    (table_w - 256.0).clamp(110.0, 240.0);
                                                                ui.add(
                                                                    egui::TextEdit::singleline(
                                                                        &mut row.name,
                                                                    )
                                                                    .desired_width(name_w),
                                                                );
                                                                ui.add(
                                                                    egui::DragValue::new(
                                                                        &mut row.quantity,
                                                                    )
                                                                    .range(1..=999_999)
                                                                    .prefix("x"),
                                                                );
                                                                ui.label(
                                                                    RichText::new(
                                                                        format_exalted_or_div(
                                                                            total_ex, div_rate,
                                                                        ),
                                                                    )
                                                                    .font(Self::font_mono(10.5))
                                                                    .color(POE2_ACCENT),
                                                                );
                                                                let conf_col = if row.confidence
                                                                    >= 0.72
                                                                    && !row.qty_uncertain
                                                                {
                                                                    ACCENT_GREEN
                                                                } else if row.confidence >= 0.50 {
                                                                    ACCENT_AMBER
                                                                } else {
                                                                    ACCENT_RED
                                                                };
                                                                let conf_lbl = if row.qty_uncertain {
                                                                    format!(
                                                                        "{:.0}%?",
                                                                        row.confidence * 100.0
                                                                    )
                                                                } else {
                                                                    format!(
                                                                        "{:.0}%",
                                                                        row.confidence * 100.0
                                                                    )
                                                                };
                                                                ui.label(
                                                                    RichText::new(conf_lbl)
                                                                        .font(Self::font_mono(10.0))
                                                                        .color(conf_col),
                                                                );
                                                                ui.with_layout(
                                                                    egui::Layout::right_to_left(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        if ui
                                                                            .small_button("x")
                                                                            .clicked()
                                                                        {
                                                                            remove_idx = Some(idx);
                                                                        }
                                                                    },
                                                                );
                                                            });
                                                        })
                                                        .response;
                                                    if row_resp.hovered() {
                                                        hovered_now = Some(idx);
                                                    }
                                                }
                                            });
                                        self.poe2_ui.review_hovered_idx = hovered_now;
                                        if let Some(ri) = remove_idx {
                                            self.poe2_ui.review_rows.remove(ri);
                                        }

                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            let ar = ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.poe2_ui.review_add_query,
                                                )
                                                .desired_width(180.0),
                                            );
                                            paint_faded_input_hint(
                                                ui,
                                                &ar,
                                                self.poe2_ui.review_add_query.is_empty(),
                                                t(lang, "poe2.add_missed_placeholder"),
                                                11.0,
                                                5.0,
                                            );
                                            ui.add(
                                                egui::DragValue::new(
                                                    &mut self.poe2_ui.review_add_qty,
                                                )
                                                .range(1..=999_999)
                                                .prefix("x"),
                                            );
                                            if ui
                                                .add_enabled(
                                                    !self.poe2_ui.review_add_query.trim().is_empty(),
                                                    egui::Button::new(t(lang, "poe2.add_row_btn")),
                                                )
                                                .clicked()
                                            {
                                                let nm = self
                                                    .poe2_ui
                                                    .review_add_query
                                                    .trim()
                                                    .to_string();
                                                let entry = state
                                                    .poe2_prices
                                                    .by_name
                                                    .get(&nm.to_ascii_lowercase());
                                                self.poe2_ui.review_rows.push(Poe2ReviewRow {
                                                    name: entry
                                                        .map(|e| e.name.clone())
                                                        .unwrap_or(nm),
                                                    category: entry
                                                        .map(|e| e.category.clone())
                                                        .unwrap_or_else(|| "Currency".to_string()),
                                                    icon: entry
                                                        .map(|e| e.icon.clone())
                                                        .unwrap_or_default(),
                                                    quantity: self.poe2_ui.review_add_qty.max(1),
                                                    unit_exalted: entry
                                                        .map(|e| e.exalted_value)
                                                        .unwrap_or(0.0),
                                                    confidence: 1.0,
                                                    qty_uncertain: false,
                                                    norm_rect: [0.0; 4],
                                                });
                                                self.poe2_ui.review_add_query.clear();
                                                self.poe2_ui.review_add_qty = 1;
                                            }
                                        });
                                    },
                                );
                            });
                        });
                    } else {
                        // Live PoE 2 Stash Valuation Table (cached filtered index list; zero per-frame lowercasing)
                        let active_is_augment = self.poe2_ui.filter_to_selected_tab
                            && active_target
                                .as_ref()
                                .is_some_and(|t| crate::db::is_poe2_augment_tab_kind(&t.tab_kind));
                        let active_sub_filter = if active_is_augment {
                            self.poe2_ui.selected_augment_sub_tab.as_str()
                        } else {
                            ""
                        };
                        let filter_hit = self.poe2_ui.stash_filter_stamp.as_ref().is_some_and(|st| {
                            st.items_gen == state.poe2_items_gen
                                && st.items_len == state.poe2_priced_items.len()
                                && st.filter_selected == self.poe2_ui.filter_to_selected_tab
                                && st.selected_tab_id == self.poe2_ui.selected_tab_id
                                && st.augment_sub_tab == active_sub_filter
                                && st.category == self.poe2_ui.stash_category
                                && st.query == self.poe2_ui.stash_search
                        });
                        if !filter_hit {
                            let q_low = self.poe2_ui.stash_search.trim().to_ascii_lowercase();
                            let mut indices = Vec::with_capacity(state.poe2_priced_items.len());
                            let mut tot_ex = 0.0_f64;
                            for (i, r) in state.poe2_priced_items.iter().enumerate() {
                                if self.poe2_ui.filter_to_selected_tab {
                                    if let Some(ref sid) = self.poe2_ui.selected_tab_id {
                                        if &r.tab_id != sid {
                                            continue;
                                        }
                                    }
                                    if !active_sub_filter.is_empty()
                                        && !r.sub_tab.eq_ignore_ascii_case(active_sub_filter)
                                    {
                                        continue;
                                    }
                                }
                                if !poe2_category_matches_filter(
                                    &r.category,
                                    &self.poe2_ui.stash_category,
                                ) {
                                    continue;
                                }
                                if !q_low.is_empty()
                                    && !contains_case_insensitive(&r.name, &q_low)
                                    && !contains_case_insensitive(&r.category, &q_low)
                                    && !contains_case_insensitive(&r.tab_name, &q_low)
                                    && !contains_case_insensitive(&r.sub_tab, &q_low)
                                {
                                    continue;
                                }
                                tot_ex += r.total_exalted;
                                indices.push(i);
                            }
                            self.poe2_ui.stash_filtered_indices = indices;
                            self.poe2_ui.stash_filtered_total_ex = tot_ex;
                            self.poe2_ui.stash_filter_stamp = Some(Poe2StashFilterStamp {
                                items_gen: state.poe2_items_gen,
                                items_len: state.poe2_priced_items.len(),
                                filter_selected: self.poe2_ui.filter_to_selected_tab,
                                selected_tab_id: self.poe2_ui.selected_tab_id.clone(),
                                augment_sub_tab: active_sub_filter.to_string(),
                                category: self.poe2_ui.stash_category.clone(),
                                query: self.poe2_ui.stash_search.clone(),
                            });
                        }
                        let filtered_count = self.poe2_ui.stash_filtered_indices.len();
                        let filtered_total_ex = self.poe2_ui.stash_filtered_total_ex;

                        column_card(ui, right_w, main_card_h, |ui| {
                            let fc_s = filtered_count.to_string();
                            let scope_label = if self.poe2_ui.filter_to_selected_tab {
                                if let Some(ref tgt) = active_target {
                                    let tab_scope = if !active_sub_filter.is_empty() {
                                        format!("{} · {active_sub_filter}", tgt.name)
                                    } else {
                                        tgt.name.clone()
                                    };
                                    tf(
                                        lang,
                                        "poe2.stash_items_tab_hdr",
                                        &[("tab", &tab_scope), ("count", &fc_s)],
                                    )
                                } else {
                                    tf(lang, "poe2.stash_items_hdr", &[("count", &fc_s)])
                                }
                            } else {
                                tf(lang, "poe2.stash_items_all_hdr", &[("count", &fc_s)])
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(scope_label)
                                        .font(Self::font_semibold(10.5))
                                        .color(TEXT_MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let val_s = match self.poe2_ui.table_unit {
                                            Poe2CurrencyUnit::Divine => {
                                                format!("{:.2} div", filtered_total_ex / div_rate)
                                            }
                                            Poe2CurrencyUnit::Exalted => format!(
                                                "{} ex",
                                                crate::tracker::format_grouped_int(filtered_total_ex)
                                            ),
                                        };
                                        let sum_txt =
                                            tf(lang, "poe2.total_lbl", &[("val", &val_s)]);
                                        ui.label(
                                            RichText::new(sum_txt)
                                                .font(Self::font_mono_bold(11.5))
                                                .color(POE2_ACCENT),
                                        );
                                    },
                                );
                            });
                            ui.add_space(8.0);

                            // Shared fixed column widths so header and every row align pixel-for-pixel
                            let col_gap = 10.0_f32;
                            let cat_w = 84.0_f32;
                            let tab_w = 124.0_f32;
                            let qty_w = 54.0_f32;
                            let unit_w = 82.0_f32;
                            let total_w = 88.0_f32;
                            let del_w = 28.0_f32;
                            let fixed_cols_w =
                                cat_w + tab_w + qty_w + unit_w + total_w + del_w + col_gap * 6.0;
                            let header_outer_w = ui.available_width();
                            // Reserve scrollbar gutter on header when rows can scroll so columns stay aligned
                            let scrollbar_gutter = if filtered_count > 0 { 12.0_f32 } else { 0.0_f32 };
                            let table_row_inner_w = (header_outer_w - 16.0 - scrollbar_gutter)
                                .max(fixed_cols_w + 100.0);
                            let item_col_w = (table_row_inner_w - fixed_cols_w).max(100.0);

                            let render_left_col =
                                |ui: &mut egui::Ui, width: f32, height: f32, text: RichText| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(width, height),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_min_width(width);
                                            ui.set_max_width(width);
                                            ui.add(egui::Label::new(text).truncate());
                                        },
                                    );
                                };

                            egui::Frame::new()
                                .fill(BG_CARD_ALT)
                                .corner_radius(CornerRadius::same(2))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.set_min_width((header_outer_w - 16.0).max(100.0));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = col_gap;
                                        render_left_col(
                                            ui,
                                            item_col_w,
                                            16.0,
                                            RichText::new(t(lang, "overview.col_item"))
                                                .font(Self::font_semibold(10.0))
                                                .color(TEXT_MUTED),
                                        );
                                        render_left_col(
                                            ui,
                                            cat_w,
                                            16.0,
                                            RichText::new(t(lang, "overview.col_category"))
                                                .font(Self::font_semibold(10.0))
                                                .color(TEXT_MUTED),
                                        );
                                        render_left_col(
                                            ui,
                                            tab_w,
                                            16.0,
                                            RichText::new(t(lang, "overview.col_tab"))
                                                .font(Self::font_semibold(10.0))
                                                .color(TEXT_MUTED),
                                        );
                                        right_aligned_slot(ui, qty_w, 16.0, |ui| {
                                            ui.label(
                                                RichText::new(t(lang, "overview.col_qty"))
                                                    .font(Self::font_semibold(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                        right_aligned_slot(ui, unit_w, 16.0, |ui| {
                                            ui.label(
                                                RichText::new(t(lang, "overview.col_unit"))
                                                    .font(Self::font_semibold(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                        right_aligned_slot(ui, total_w, 16.0, |ui| {
                                            ui.label(
                                                RichText::new(t(lang, "overview.col_total"))
                                                    .font(Self::font_semibold(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                        right_aligned_slot(ui, del_w, 16.0, |ui| {
                                            ui.label(
                                                RichText::new(t(lang, "overview.col_del"))
                                                    .font(Self::font_semibold(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        });
                                    });
                                });

                            if filtered_count == 0 {
                                ui.add_space(40.0);
                                ui.vertical_centered(|ui| {
                                    let hint = if self.poe2_ui.filter_to_selected_tab {
                                        if let Some(ref tgt) = active_target {
                                            if !tgt.included {
                                                tf(
                                                    lang,
                                                    "poe2.empty_tab_unchecked",
                                                    &[("tab", &tgt.name)],
                                                )
                                            } else if !active_sub_filter.is_empty() {
                                                tf(
                                                    lang,
                                                    "poe2.empty_drop_into_subtab",
                                                    &[("tab", &tgt.name), ("sub", active_sub_filter)],
                                                )
                                            } else {
                                                tf(
                                                    lang,
                                                    "poe2.empty_drop_into_tab",
                                                    &[("tab", &tgt.name)],
                                                )
                                            }
                                        } else {
                                            t(lang, "poe2.empty_create_tab").to_string()
                                        }
                                    } else if let Some(ref tgt) = active_target {
                                        tf(
                                            lang,
                                            "poe2.empty_drop_into_tab",
                                            &[("tab", &tgt.name)],
                                        )
                                    } else {
                                        t(lang, "poe2.empty_create_tab").to_string()
                                    };
                                    ui.label(RichText::new(hint).color(TEXT_MUTED));
                                    ui.add_space(10.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "poe2.experimental_feature_prefix",
                                            ))
                                            .font(Self::font_semibold(10.5))
                                            .color(ACCENT_AMBER),
                                        );
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "poe2.experimental_footer_note",
                                            ))
                                            .font(FontId::proportional(10.5))
                                            .color(TEXT_MUTED),
                                        );
                                        if Self::render_hyperlink_text(
                                            ui,
                                            "dwea@poewealth.cc",
                                            t(lang, "poe2.email_feedback_tip"),
                                        ) {
                                            ui.ctx().copy_text("dwea@poewealth.cc".to_string());
                                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                                "mailto:dwea@poewealth.cc?subject=PoE%202%20Screenshot%20Parser%20Feedback",
                                            ));
                                        }
                                    });
                                });
                            } else {
                                ui.add_space(4.0);
                                let scroll_h = ui.available_height().max(120.0);
                                ui.scope(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    egui::ScrollArea::vertical()
                                        .id_salt("poe2_stash_table_scroll")
                                        .auto_shrink([false, false])
                                        .max_height(scroll_h)
                                        .show_rows(ui, 30.0, filtered_count, |ui, row_range| {
                                            for idx in row_range {
                                                let Some(row) = state.poe2_priced_items.get(
                                                    self.poe2_ui.stash_filtered_indices[idx],
                                                ) else {
                                                    continue;
                                                };
                                                let bg = if idx % 2 == 1 {
                                                    Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 4,
                                                    )
                                                } else {
                                                    Color32::TRANSPARENT
                                                };
                                                let unit_str = match self.poe2_ui.table_unit {
                                                    Poe2CurrencyUnit::Divine => {
                                                        format_exalted_or_div(
                                                            row.unit_exalted,
                                                            div_rate,
                                                        )
                                                    }
                                                    Poe2CurrencyUnit::Exalted => {
                                                        format!("{:.1} ex", row.unit_exalted)
                                                    }
                                                };
                                                let tot_str = match self.poe2_ui.table_unit {
                                                    Poe2CurrencyUnit::Divine => {
                                                        format_exalted_or_div(
                                                            row.total_exalted,
                                                            div_rate,
                                                        )
                                                    }
                                                    Poe2CurrencyUnit::Exalted => format!(
                                                        "{} ex",
                                                        crate::tracker::format_grouped_int(
                                                            row.total_exalted
                                                        )
                                                    ),
                                                };
                                                egui::Frame::new()
                                                    .fill(bg)
                                                    .corner_radius(CornerRadius::same(2))
                                                    .inner_margin(Margin::symmetric(8, 4))
                                                    .show(ui, |ui| {
                                                        ui.set_min_width(table_row_inner_w);
                                                        ui.set_min_height(22.0);
                                                        ui.set_max_height(22.0);
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x =
                                                                col_gap;

                                                            // ITEM column (fixed width = item_col_w)
                                                            ui.allocate_ui_with_layout(
                                                                Vec2::new(item_col_w, 22.0),
                                                                egui::Layout::left_to_right(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.set_min_width(item_col_w);
                                                                    ui.set_max_width(item_col_w);
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .x = 6.0;
                                                                    let (ir, _) =
                                                                        ui.allocate_exact_size(
                                                                            Vec2::splat(22.0),
                                                                            egui::Sense::hover(),
                                                                        );
                                                                    if !row.icon.is_empty() {
                                                                        let _ = self
                                                                            .icons
                                                                            .get_or_request(
                                                                                &row.icon,
                                                                            );
                                                                        self.icons
                                                                            .paint_icon_in_rect(
                                                                                ui.painter(),
                                                                                ir,
                                                                                &row.icon,
                                                                            );
                                                                    }
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(
                                                                                &row.name,
                                                                            )
                                                                            .font(
                                                                                Self::font_semibold(
                                                                                    12.0,
                                                                                ),
                                                                            )
                                                                            .color(TEXT_PRIMARY),
                                                                        )
                                                                        .truncate(),
                                                                    );
                                                                },
                                                            );

                                                            render_left_col(
                                                                ui,
                                                                cat_w,
                                                                22.0,
                                                                RichText::new(t_category(
                                                                    lang,
                                                                    &row.category,
                                                                ))
                                                                .font(FontId::proportional(11.0))
                                                                .color(TEXT_MUTED),
                                                            );
                                                            let tab_display = if row.sub_tab.is_empty() {
                                                                row.tab_name.clone()
                                                            } else {
                                                                format!(
                                                                    "{} · {}",
                                                                    row.tab_name, row.sub_tab
                                                                )
                                                            };
                                                            render_left_col(
                                                                ui,
                                                                tab_w,
                                                                22.0,
                                                                RichText::new(tab_display)
                                                                    .font(FontId::proportional(
                                                                        11.0,
                                                                    ))
                                                                    .color(TEXT_MUTED),
                                                            );
                                                            right_aligned_slot(
                                                                ui,
                                                                qty_w,
                                                                22.0,
                                                                |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "x{}",
                                                                            row.quantity
                                                                        ))
                                                                        .font(Self::font_mono(11.0))
                                                                        .color(TEXT_PRIMARY),
                                                                    );
                                                                },
                                                            );
                                                            right_aligned_slot(
                                                                ui,
                                                                unit_w,
                                                                22.0,
                                                                |ui| {
                                                                    ui.label(
                                                                        RichText::new(unit_str)
                                                                            .font(Self::font_mono(
                                                                                11.0,
                                                                            ))
                                                                            .color(TEXT_SECONDARY),
                                                                    );
                                                                },
                                                            );
                                                            right_aligned_slot(
                                                                ui,
                                                                total_w,
                                                                22.0,
                                                                |ui| {
                                                                    ui.label(
                                                                        RichText::new(tot_str)
                                                                            .font(
                                                                                Self::font_mono_bold(
                                                                                    11.5,
                                                                                ),
                                                                            )
                                                                            .color(POE2_ACCENT),
                                                                    );
                                                                },
                                                            );
                                                            right_aligned_slot(
                                                                ui,
                                                                del_w,
                                                                22.0,
                                                                |ui| {
                                                                    if ui
                                                                        .small_button(
                                                                            RichText::new("x")
                                                                                .font(
                                                                                    Self::font_mono(
                                                                                        10.0,
                                                                                    ),
                                                                                )
                                                                                .color(TEXT_MUTED),
                                                                        )
                                                                        .on_hover_text(t(
                                                                            lang,
                                                                            "poe2.remove_item_tip",
                                                                        ))
                                                                        .clicked()
                                                                    {
                                                                        self.handle.send(
                                                                            TrackerCommand::DeletePoe2Item(
                                                                                row.id,
                                                                            ),
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        });
                                                    });
                                            }
                                        });
                                });
                            }
                        });
                    }
                },
            );
        });
    }

    /// Snapshots tab in PoE 2 mode: live snapshot recording from virtual tabs, chronological list,
    /// and interactive Item Flow & Held Items breakdown.
    pub(super) fn render_poe2_snapshots(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        apply_mode_visuals(ui.ctx(), GameMode::Poe2);
        let lang = state.config.language;
        let avail_w = (ui.available_width() - 2.0).max(320.0);
        let snap_btn_size = Vec2::new(112.0, 24.0);
        let div_rate = state.poe2_divine_exalted();
        let can_take_snap = !state.poe2_priced_items.is_empty();

        // Keep selected snapshot pointing at an existing PoE 2 snapshot (default: newest)
        if self
            .poe2_ui
            .selected_snapshot_id
            .is_none_or(|sid| !state.poe2_snapshots.iter().any(|s| s.id == sid))
        {
            self.poe2_ui.selected_snapshot_id = state.poe2_snapshots.first().map(|s| s.id);
        }

        let latest_delta_div = state
            .poe2_snapshots
            .first()
            .map(|s| s.delta_exalted / div_rate)
            .unwrap_or(0.0);
        let best_gain_div = state
            .poe2_snapshots
            .iter()
            .map(|s| s.delta_exalted / div_rate)
            .fold(0.0_f64, f64::max);
        let rate_div_hr = state.poe2_session_div_per_hour();

        // Top Summary & Control Strip
        column_card(ui, avail_w, 0.0, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), snap_btn_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.header"))
                            .font(Self::font_semibold(10.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let snap_btn = egui::Button::new(
                            RichText::new(t(lang, "snapshots.take_snapshot"))
                                .font(Self::font_semibold(11.5))
                                .color(if can_take_snap { POE2_ACCENT } else { TEXT_MUTED }),
                        )
                        .fill(BG_CARD_ALT)
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_take_snap {
                                POE2_ACCENT_DIM
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .min_size(snap_btn_size);
                        if ui
                            .add_enabled(can_take_snap, snap_btn)
                            .on_disabled_hover_text(t(lang, "snapshots.poe2_populate_tab_first"))
                            .clicked()
                        {
                            self.handle.send(TrackerCommand::TakePoe2Snapshot);
                        }
                    });
                },
            );
            ui.add_space(8.0);
            let last_sign = if latest_delta_div >= 0.0 { "+" } else { "" };
            let cnt_s = state.poe2_snapshots.len().to_string();
            let last_s = format!("{last_sign}{latest_delta_div:.2}");
            let best_s = format!("{best_gain_div:.2}");
            let rate_s = format!("{rate_div_hr:.2}");
            ui.label(
                RichText::new(tf(
                    lang,
                    "snapshots.poe2_summary_bar",
                    &[
                        ("count", &cnt_s),
                        ("last", &last_s),
                        ("best", &best_s),
                        ("rate", &rate_s),
                    ],
                ))
                .font(Self::font_mono(11.0))
                .color(TEXT_SECONDARY),
            );
        });

        ui.add_space(14.0);

        let split_gap = 14.0_f32;
        let list_h = ui.available_height().max(240.0);
        let left_w = ((avail_w - split_gap) * 0.44).floor().max(260.0);
        let right_w = (avail_w - split_gap - left_w).floor().max(280.0);
        let selected_snap = self
            .poe2_ui
            .selected_snapshot_id
            .and_then(|sid| state.poe2_snapshots.iter().find(|s| s.id == sid));

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = split_gap;

            // Left Card: Chronological Snapshots (newest first)
            column_card(ui, left_w, list_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.list_title"))
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "snapshots.poe2_league_lbl",
                                &[("league", &state.config.poe2_league)],
                            ))
                            .font(FontId::proportional(10.0))
                            .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(8.0);
                if state.poe2_snapshots.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(t(lang, "snapshots.poe2_empty"))
                                .font(FontId::proportional(11.5))
                                .color(TEXT_MUTED),
                        );
                    });
                } else {
                    let sh = ui.available_height().max(140.0);
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        egui::ScrollArea::vertical()
                            .id_salt("poe2_snapshots_list_scroll")
                            .auto_shrink([false, false])
                            .max_height(sh)
                            .show_rows(
                                ui,
                                50.0,
                                state.poe2_snapshots.len(),
                                |ui, row_range| {
                                    for snap in &state.poe2_snapshots[row_range] {
                                        let is_sel =
                                            self.poe2_ui.selected_snapshot_id == Some(snap.id);
                                        let d_div =
                                            snap.delta_exalted / snap.divine_exalted.max(1.0);
                                        let d_col = if snap.delta_exalted > 0.5 {
                                            ACCENT_GREEN
                                        } else if snap.delta_exalted < -0.5 {
                                            ACCENT_RED
                                        } else {
                                            TEXT_MUTED
                                        };
                                        let sign = if d_div >= 0.0 { "+" } else { "" };
                                        let tot_div =
                                            snap.total_exalted / snap.divine_exalted.max(1.0);
                                        let ts_str = snap
                                            .timestamp
                                            .with_timezone(&Local)
                                            .format("%b %d  %H:%M")
                                            .to_string();

                                        let card_resp = egui::Frame::new()
                                            .fill(if is_sel {
                                                Color32::from_rgb(31, 24, 21)
                                            } else {
                                                BG_CARD_ALT
                                            })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if is_sel {
                                                    POE2_ACCENT_DIM
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(Margin::symmetric(10, 7))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.set_min_height(36.0);
                                                ui.set_max_height(36.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(ts_str)
                                                            .font(Self::font_mono_bold(11.0))
                                                            .color(TEXT_PRIMARY),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "[{}]",
                                                            snap.trigger_kind
                                                        ))
                                                        .font(Self::font_mono(10.0))
                                                        .color(TEXT_MUTED),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            if ui
                                                                .small_button(
                                                                    RichText::new("x")
                                                                        .font(Self::font_mono(10.0))
                                                                        .color(TEXT_MUTED),
                                                                )
                                                                .on_hover_text(t(
                                                                    lang,
                                                                    "snapshots.delete_short_tip",
                                                                ))
                                                                .clicked()
                                                            {
                                                                self.handle.send(
                                                                    TrackerCommand::DeletePoe2Snapshot(
                                                                        snap.id,
                                                                    ),
                                                                );
                                                            }
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{sign}{d_div:.2} div"
                                                                ))
                                                                .font(Self::font_mono_bold(11.5))
                                                                .color(d_col),
                                                            );
                                                        },
                                                    );
                                                });
                                                ui.horizontal(|ui| {
                                                    let div_s = format!("{tot_div:.2}");
                                                    let ex_s = crate::tracker::format_grouped_int(
                                                        snap.total_exalted,
                                                    );
                                                    let st_s = snap.item_count.to_string();
                                                    let ch_s = snap.flows.len().to_string();
                                                    ui.label(
                                                        RichText::new(tf(
                                                            lang,
                                                            "snapshots.poe2_card_meta",
                                                            &[
                                                                ("div", &div_s),
                                                                ("ex", &ex_s),
                                                                ("stacks", &st_s),
                                                                ("changes", &ch_s),
                                                            ],
                                                        ))
                                                        .font(Self::font_mono(10.5))
                                                        .color(TEXT_SECONDARY),
                                                    );
                                                });
                                            })
                                            .response;
                                        if card_resp.interact(egui::Sense::click()).clicked() {
                                            self.poe2_ui.selected_snapshot_id = Some(snap.id);
                                        }
                                    }
                                },
                            );
                    });
                }
            });

            // Right Card: Economy Diff Breakdown (Item Flow + Snapshot Holdings)
            column_card(ui, right_w, list_h, |ui| {
                let (delta_str, delta_col, sub_line, flow_cnt, item_cnt) =
                    if let Some(snap) = selected_snap {
                        let d_div = snap.delta_exalted / snap.divine_exalted.max(1.0);
                        let sign = if d_div >= 0.0 { "+" } else { "" };
                        let col = if snap.delta_exalted > 0.5 {
                            ACCENT_GREEN
                        } else if snap.delta_exalted < -0.5 {
                            ACCENT_RED
                        } else {
                            TEXT_MUTED
                        };
                        let ts = snap
                            .timestamp
                            .with_timezone(&Local)
                            .format("%b %d, %H:%M")
                            .to_string();
                        let div_s =
                            format!("{:.2}", snap.total_exalted / snap.divine_exalted.max(1.0));
                        let ex_s = crate::tracker::format_grouped_int(snap.total_exalted);
                        let ch_s = snap.flows.len().to_string();
                        (
                            format!("{sign}{d_div:.2} div"),
                            col,
                            tf(
                                lang,
                                "snapshots.poe2_diff_meta",
                                &[
                                    ("ts", &ts),
                                    ("league", &snap.league),
                                    ("div", &div_s),
                                    ("ex", &ex_s),
                                    ("changes", &ch_s),
                                ],
                            ),
                            snap.flows.len(),
                            snap.items.len(),
                        )
                    } else {
                        (
                            "+0.00 div".to_string(),
                            TEXT_MUTED,
                            t(lang, "snapshots.poe2_diff_none").to_string(),
                            0,
                            0,
                        )
                    };

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "snapshots.diff_title"))
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(delta_str)
                                .font(Self::font_mono_bold(13.0))
                                .color(delta_col),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(sub_line)
                        .font(Self::font_mono(11.0))
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let fc_s = flow_cnt.to_string();
                    let ic_s = item_cnt.to_string();
                    if poe2_subtab_button(
                        ui,
                        &tf(lang, "snapshots.tab_item_flow", &[("count", &fc_s)]),
                        self.poe2_ui.snapshot_diff_tab == SnapshotDiffTab::ItemFlow,
                        24.0,
                    ) {
                        self.poe2_ui.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
                    }
                    if poe2_subtab_button(
                        ui,
                        &tf(lang, "snapshots.tab_snapshot_items", &[("count", &ic_s)]),
                        self.poe2_ui.snapshot_diff_tab == SnapshotDiffTab::PriceChanges,
                        24.0,
                    ) {
                        self.poe2_ui.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
                    }
                });
                ui.add_space(10.0);

                let detail_h = ui.available_height().max(120.0);
                match self.poe2_ui.snapshot_diff_tab {
                    SnapshotDiffTab::ItemFlow => {
                        if let Some(snap) = selected_snap.filter(|s| !s.flows.is_empty()) {
                            let s_div = snap.divine_exalted.max(1.0);
                            ui.scope(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                egui::ScrollArea::vertical()
                                    .id_salt("poe2_snap_flows_scroll")
                                    .auto_shrink([false, false])
                                    .max_height(detail_h)
                                    .show_rows(ui, 28.0, snap.flows.len(), |ui, row_range| {
                                        for idx in row_range {
                                            let fl = &snap.flows[idx];
                                            let bg = if idx % 2 == 1 {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                                            } else {
                                                Color32::TRANSPARENT
                                            };
                                            let col = if fl.qty_delta > 0 {
                                                ACCENT_GREEN
                                            } else {
                                                ACCENT_RED
                                            };
                                            let q_sign = if fl.qty_delta > 0 { "+" } else { "" };
                                            egui::Frame::new()
                                                .fill(bg)
                                                .inner_margin(Margin::symmetric(6, 4))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    ui.set_min_height(20.0);
                                                    ui.set_max_height(20.0);
                                                    ui.horizontal(|ui| {
                                                        let (ir, _) = ui.allocate_exact_size(
                                                            Vec2::splat(20.0),
                                                            egui::Sense::hover(),
                                                        );
                                                        let ic_url = state
                                                            .poe2_prices
                                                            .icon_for(&fl.name)
                                                            .unwrap_or(&fl.icon);
                                                        if !ic_url.is_empty() {
                                                            self.icons.paint_icon_in_rect(
                                                                ui.painter(),
                                                                ir,
                                                                ic_url,
                                                            );
                                                        }
                                                        ui.label(
                                                            RichText::new(&fl.name)
                                                                .font(Self::font_semibold(11.5))
                                                                .color(TEXT_PRIMARY),
                                                        );
                                                        ui.label(
                                                            RichText::new(t_category(
                                                                lang,
                                                                &fl.category,
                                                            ))
                                                            .font(FontId::proportional(10.0))
                                                            .color(TEXT_MUTED),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.spacing_mut().item_spacing.x =
                                                                    10.0;
                                                                right_aligned_slot(ui, 72.0, 20.0, |ui| {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            format_signed_exalted_or_div(
                                                                                fl.value_delta_exalted,
                                                                                s_div,
                                                                            ),
                                                                        )
                                                                        .font(Self::font_mono_bold(11.0))
                                                                        .color(col),
                                                                    );
                                                                });
                                                                right_aligned_slot(ui, 56.0, 20.0, |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "{q_sign}{}",
                                                                            fl.qty_delta
                                                                        ))
                                                                        .font(Self::font_mono(11.0))
                                                                        .color(col),
                                                                    )
                                                                    .on_hover_text({
                                                                        let u_s =
                                                                            format_exalted_or_div(
                                                                                fl.unit_exalted,
                                                                                s_div,
                                                                            );
                                                                        tf(
                                                                            lang,
                                                                            "snapshots.unit_hover",
                                                                            &[("val", &u_s)],
                                                                        )
                                                                    });
                                                                });
                                                            },
                                                        );
                                                    });
                                                });
                                        }
                                    });
                            });
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(t(lang, "snapshots.poe2_no_flow"))
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_MUTED),
                                )
                                .wrap(),
                            );
                        }
                    }
                    SnapshotDiffTab::PriceChanges | SnapshotDiffTab::GearUpgrades => {
                        if let Some(snap) = selected_snap.filter(|s| !s.items.is_empty()) {
                            let s_div = snap.divine_exalted.max(1.0);
                            ui.scope(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                egui::ScrollArea::vertical()
                                    .id_salt("poe2_snap_items_scroll")
                                    .auto_shrink([false, false])
                                    .max_height(detail_h)
                                    .show_rows(ui, 28.0, snap.items.len(), |ui, row_range| {
                                        for idx in row_range {
                                            let it = &snap.items[idx];
                                            let bg = if idx % 2 == 1 {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                                            } else {
                                                Color32::TRANSPARENT
                                            };
                                            let tot = it.unit_exalted * it.quantity as f64;
                                            egui::Frame::new()
                                                .fill(bg)
                                                .inner_margin(Margin::symmetric(6, 4))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    ui.set_min_height(20.0);
                                                    ui.set_max_height(20.0);
                                                    ui.horizontal(|ui| {
                                                        let (ir, _) = ui.allocate_exact_size(
                                                            Vec2::splat(20.0),
                                                            egui::Sense::hover(),
                                                        );
                                                        let ic_url = state
                                                            .poe2_prices
                                                            .icon_for(&it.name)
                                                            .unwrap_or(&it.icon);
                                                        if !ic_url.is_empty() {
                                                            self.icons.paint_icon_in_rect(
                                                                ui.painter(),
                                                                ir,
                                                                ic_url,
                                                            );
                                                        }
                                                        ui.label(
                                                            RichText::new(&it.name)
                                                                .font(Self::font_semibold(11.5))
                                                                .color(TEXT_PRIMARY),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                ui.spacing_mut().item_spacing.x =
                                                                    10.0;
                                                                right_aligned_slot(ui, 72.0, 20.0, |ui| {
                                                                    ui.label(
                                                                        RichText::new(
                                                                            format_exalted_or_div(
                                                                                tot, s_div,
                                                                            ),
                                                                        )
                                                                        .font(Self::font_mono_bold(11.0))
                                                                        .color(POE2_ACCENT),
                                                                    );
                                                                });
                                                                right_aligned_slot(ui, 56.0, 20.0, |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "x{}",
                                                                            it.quantity
                                                                        ))
                                                                        .font(Self::font_mono(11.0))
                                                                        .color(TEXT_SECONDARY),
                                                                    );
                                                                });
                                                            },
                                                        );
                                                    });
                                                });
                                        }
                                    });
                            });
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(t(lang, "snapshots.poe2_no_items"))
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_MUTED),
                                )
                                .wrap(),
                            );
                        }
                    }
                }
            });
        });
    }

    /// Character tab in PoE 2 mode (1:1 structural parity with PoE 1 `render_character`,
    /// paired with the authentic Path of Exile 2 inventory silhouette: 2 Flasks + 3 Charms + Weapon Sets I/II).
    pub(super) fn render_poe2_character(&mut self, ui: &mut egui::Ui, lang: AppLanguage) {
        let avail_w = ui.available_width().max(480.0);
        let body_h = ui.available_height().max(420.0);
        let col_gap = 16.0_f32;
        let frame_pad_w = 34.0_f32;
        let frame_pad_h = 26.0_f32;

        let max_inv_card_w = (avail_w * 0.52)
            .max(560.0)
            .min((avail_w - col_gap - 360.0).max(480.0))
            .min(avail_w);
        let inv_card_h = body_h.round();
        let inner_h = (inv_card_h - frame_pad_h).max(180.0).round();
        let max_canvas_w = (max_inv_card_w - frame_pad_w).max(440.0);

        let h_units = 9.95_f32;
        let u_w = (max_canvas_w - 20.0) / 9.56;
        let u_h = (inner_h - 54.0) / h_units;
        let mut u = u_w.min(u_h).clamp(34.0, 120.0).floor();
        let mut scale_k = (u / 64.0).clamp(1.0, 1.32);
        let mut title_h = (26.0 * scale_k).round();
        let mut canvas_h = (inner_h - title_h - 6.0).max(140.0).round();
        let mut probe = compute_poe2_inventory_layout(egui::Pos2::ZERO, u);
        while u > 34.0
            && (probe.total_bounds.width() + 20.0 > max_canvas_w
                || probe.total_bounds.height() + 16.0 > canvas_h)
        {
            u -= 1.0;
            scale_k = (u / 64.0).clamp(1.0, 1.32);
            title_h = (26.0 * scale_k).round();
            canvas_h = (inner_h - title_h - 6.0).max(140.0).round();
            probe = compute_poe2_inventory_layout(egui::Pos2::ZERO, u);
        }

        let min_canvas_w = 460.0_f32.min(max_canvas_w);
        let inner_w = (probe.total_bounds.width() + 26.0)
            .clamp(min_canvas_w, max_canvas_w)
            .round();
        let inv_card_w = (inner_w + frame_pad_w).min(avail_w).round();
        let left_w = (avail_w - inv_card_w - col_gap).floor().max(260.0);

        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, body_h),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = col_gap;

                // Left Card: `GEAR ESTIMATES` matching PoE 1 cleanly
                column_card(ui, left_w, inv_card_h, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(t(lang, "character.gear_estimates"))
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new(t(lang, "poe2.char_summary_zero"))
                                    .font(Self::font_mono(10.5))
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let est_btn = egui::Button::new(
                                RichText::new(t(lang, "character.estimate_gear"))
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_MUTED),
                            )
                            .fill(BG_CARD_ALT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(4))
                            .min_size(Vec2::new(0.0, 26.0));
                            ui.add_enabled(false, est_btn)
                                .on_disabled_hover_text(t(lang, "poe2.char_trade_pending"));
                        });
                    });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if poe2_subtab_button(
                            ui,
                            &tf(lang, "character.subtab_gear", &[("count", "0")]),
                            self.poe2_ui.char_tab == Poe2CharEstimatesTab::Gear,
                            24.0,
                        ) {
                            self.poe2_ui.char_tab = Poe2CharEstimatesTab::Gear;
                        }
                        if poe2_subtab_button(
                            ui,
                            t(lang, "poe2.char_skills_subtab"),
                            self.poe2_ui.char_tab == Poe2CharEstimatesTab::SkillsAndSpirit,
                            24.0,
                        ) {
                            self.poe2_ui.char_tab = Poe2CharEstimatesTab::SkillsAndSpirit;
                        }
                    });
                    ui.add_space(16.0);

                    let msg = match self.poe2_ui.char_tab {
                        Poe2CharEstimatesTab::Gear => t(lang, "poe2.char_gear_empty"),
                        Poe2CharEstimatesTab::SkillsAndSpirit => t(lang, "poe2.char_skills_empty"),
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(msg)
                                .font(FontId::proportional(11.5))
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                });

                // Right Card: Authentic Path of Exile 2 Paperdoll (`Life Flask + 3 Charms + Mana Flask`)
                ui.allocate_ui_with_layout(
                    Vec2::new(inv_card_w, inv_card_h),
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

                                let (title_r, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, title_h),
                                    egui::Sense::hover(),
                                );
                                let tp = ui.painter();
                                let plaque_w = (196.0 * scale_k).min(inner_w * 0.55);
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
                                        Color32::from_rgba_unmultiplied(150, 90, 56, 130),
                                    ),
                                );
                                tp.line_segment(
                                    [
                                        egui::pos2(plaque.right() + 10.0, title_r.center().y),
                                        egui::pos2(title_r.right() - 8.0, title_r.center().y),
                                    ],
                                    Stroke::new(
                                        1.0_f32,
                                        Color32::from_rgba_unmultiplied(150, 90, 56, 130),
                                    ),
                                );
                                tp.rect_filled(plaque, CornerRadius::same(3), POE2_ACCENT_FILL);
                                tp.rect_stroke(
                                    plaque,
                                    CornerRadius::same(3),
                                    Stroke::new(1.0_f32, POE2_ACCENT_DIM),
                                    egui::StrokeKind::Inside,
                                );
                                tp.text(
                                    plaque.center(),
                                    egui::Align2::CENTER_CENTER,
                                    t(lang, "character.inventory"),
                                    Self::font_poe_smallcaps((14.0 * scale_k).clamp(14.0, 18.0)),
                                    POE2_ACCENT,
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
                                let layout = compute_poe2_inventory_layout(origin, u);

                                // Interactive Weapon Set I | II tabs mounted flush above Weapon & Offhand
                                for (idx, (t1, t2)) in [layout.weapon_tabs, layout.offhand_tabs]
                                    .into_iter()
                                    .enumerate()
                                {
                                    let r1 = ui.interact(
                                        t1,
                                        egui::Id::new(("poe2_wset_1", idx)),
                                        egui::Sense::click(),
                                    );
                                    let r2 = ui.interact(
                                        t2,
                                        egui::Id::new(("poe2_wset_2", idx)),
                                        egui::Sense::click(),
                                    );
                                    if r1.clicked() {
                                        self.poe2_ui.weapon_set_two = false;
                                    }
                                    if r2.clicked() {
                                        self.poe2_ui.weapon_set_two = true;
                                    }
                                    let p = ui.painter();
                                    for (tr, roman, active, hovered) in [
                                        (t1, "I", !self.poe2_ui.weapon_set_two, r1.hovered()),
                                        (t2, "II", self.poe2_ui.weapon_set_two, r2.hovered()),
                                    ] {
                                        p.rect_filled(
                                            tr,
                                            CornerRadius {
                                                nw: 2,
                                                ne: 2,
                                                sw: 0,
                                                se: 0,
                                            },
                                            if active {
                                                POE2_ACCENT_FILL
                                            } else if hovered {
                                                BG_HOVER
                                            } else {
                                                BG_INPUT
                                            },
                                        );
                                        p.rect_stroke(
                                            tr,
                                            CornerRadius {
                                                nw: 2,
                                                ne: 2,
                                                sw: 0,
                                                se: 0,
                                            },
                                            Stroke::new(
                                                1.0_f32,
                                                if active {
                                                    POE2_ACCENT_DIM
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                        p.text(
                                            tr.center(),
                                            egui::Align2::CENTER_CENTER,
                                            roman,
                                            Self::font_semibold(10.0),
                                            if active { POE2_ACCENT } else { TEXT_MUTED },
                                        );
                                    }
                                }

                                let paint_slot = |ui: &mut egui::Ui,
                                                  id_key: &str,
                                                  rect: egui::Rect,
                                                  short_lbl: &str,
                                                  tip: &str,
                                                  tint_border: Option<Color32>| {
                                    let resp = ui.interact(
                                        rect,
                                        egui::Id::new(("poe2_inv_slot", id_key)),
                                        egui::Sense::hover(),
                                    );
                                    let hovered = resp.hovered();
                                    let p = ui.painter();
                                    p.rect_filled(
                                        rect,
                                        CornerRadius::same(3),
                                        if hovered {
                                            Color32::from_rgb(26, 22, 22)
                                        } else {
                                            BG_INPUT
                                        },
                                    );
                                    let border = if hovered {
                                        POE2_ACCENT
                                    } else {
                                        tint_border.unwrap_or(BORDER_STRONG)
                                    };
                                    p.rect_stroke(
                                        rect,
                                        CornerRadius::same(3),
                                        Stroke::new(1.0_f32, border),
                                        egui::StrokeKind::Inside,
                                    );
                                    if rect.width() >= 28.0 && rect.height() >= 28.0 {
                                        p.rect_stroke(
                                            rect.shrink(3.5),
                                            CornerRadius::same(2),
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(56, 65, 84, 55),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let font_sz = (u * 0.165).clamp(8.5, 11.0);
                                    p.text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        short_lbl,
                                        FontId::proportional(font_sz),
                                        if hovered { TEXT_PRIMARY } else { TEXT_MUTED },
                                    );
                                    resp.on_hover_text(tip);
                                };

                                let set_tag = if self.poe2_ui.weapon_set_two {
                                    t(lang, "poe2.slot.set2")
                                } else {
                                    t(lang, "poe2.slot.set1")
                                };
                                paint_slot(
                                    ui,
                                    "weapon",
                                    layout.weapon,
                                    &tf(lang, "poe2.slot.main_hand", &[("set", set_tag)]),
                                    &format!("Main Hand ({set_tag}) - PoE 2 Weapon Set"),
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "offhand",
                                    layout.offhand,
                                    &tf(lang, "poe2.slot.offhand_focus", &[("set", set_tag)]),
                                    &format!(
                                        "Offhand / Focus / Shield / Quiver ({set_tag}) - PoE 2 Weapon Set"
                                    ),
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "helm",
                                    layout.helm,
                                    t(lang, "poe2.slot.helmet"),
                                    "Helmet slot (supports PoE 2 Runes & Soul Cores)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "body",
                                    layout.body,
                                    t(lang, "poe2.slot.body_armour"),
                                    "Body Armour slot (supports PoE 2 Runes & Soul Cores)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "belt",
                                    layout.belt,
                                    t(lang, "character.slot.belt"),
                                    "Belt slot (unlocks up to 3 Charm slots below)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "gloves",
                                    layout.gloves,
                                    t(lang, "character.slot.gloves"),
                                    "Gloves slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "boots",
                                    layout.boots,
                                    t(lang, "character.slot.boots"),
                                    "Boots slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "ring_l",
                                    layout.ring_l,
                                    t(lang, "character.slot.ring"),
                                    "Left Ring slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "ring_r",
                                    layout.ring_r,
                                    t(lang, "character.slot.ring"),
                                    "Right Ring slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "amulet",
                                    layout.amulet,
                                    t(lang, "character.slot.amulet"),
                                    "Amulet slot (supports Distilled Emotion anoints)",
                                    None,
                                );

                                // PoE 2 Flask & Charm Tray
                                ui.painter().rect_filled(
                                    layout.tray,
                                    CornerRadius::same(4),
                                    Color32::from_rgb(12, 14, 19),
                                );
                                ui.painter().rect_stroke(
                                    layout.tray,
                                    CornerRadius::same(4),
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                    egui::StrokeKind::Inside,
                                );

                                paint_slot(
                                    ui,
                                    "life_flask",
                                    layout.life_flask,
                                    t(lang, "poe2.slot.life_flask"),
                                    "Life Flask (PoE 2 uses 1 Life Flask + 1 Mana Flask)",
                                    Some(Color32::from_rgb(112, 52, 56)),
                                );
                                paint_slot(
                                    ui,
                                    "mana_flask",
                                    layout.mana_flask,
                                    t(lang, "poe2.slot.mana_flask"),
                                    "Mana Flask (PoE 2 uses 1 Life Flask + 1 Mana Flask)",
                                    Some(Color32::from_rgb(52, 78, 122)),
                                );
                                for (ci, c_rect) in layout.charms.iter().enumerate() {
                                    let cn = (ci + 1).to_string();
                                    paint_slot(
                                        ui,
                                        &format!("charm_{ci}"),
                                        *c_rect,
                                        &tf(lang, "poe2.slot.charm", &[("n", &cn)]),
                                        &format!(
                                            "Belt Charm Slot {} (PoE 2 automatic defensive charm)",
                                            ci + 1
                                        ),
                                        Some(POE2_ACCENT_DIM),
                                    );
                                }

                                ui.painter().line_segment(
                                    [
                                        egui::pos2(layout.tray.left(), layout.jewel_divider_y),
                                        egui::pos2(layout.tray.right(), layout.jewel_divider_y),
                                    ],
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                );
                                for (ji, j_rect) in layout.jewel_slots.iter().enumerate() {
                                    paint_slot(
                                        ui,
                                        &format!("jewel_{ji}"),
                                        *j_rect,
                                        t(lang, "character.slot.jewel"),
                                        "Passive Tree Jewel slot (PoE 2)",
                                        None,
                                    );
                                }
                            });
                    },
                );
            },
        );
    }

    /// Settings tab in PoE 2 mode (1:1 structural parity with PoE 1 `render_settings`:
    /// onboarding banner + equal 50/50 Account & Tracking cards + shared About footer bar).
    pub(super) fn render_poe2_settings(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        apply_mode_visuals(ui.ctx(), GameMode::Poe2);
        let lang = state.config.language;
        let vis = *self.visibility.for_mode(GameMode::Poe2);
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(400.0);
        let gap = 14.0_f32;
        let mut jump_to_stash = false;
        let has_oauth_cid = !crate::oauth::effective_client_id().is_empty();
        let has_shared_acct = state.is_account_bound();
        let web_busy = state.busy_message.is_some();

        egui::ScrollArea::vertical()
            .id_salt("poe2_settings_scroll")
            .auto_shrink([false, false])
            .max_height(avail_h)
            .show(ui, |ui| {
                // Onboarding banner when OAuth 2.1 is enabled and not yet connected
                if !vis.settings_onboarding_banner.is_hidden && !state.oauth_connected {
                    let (title_txt, body_txt) = if has_oauth_cid {
                        (
                            t(lang, "poe2.settings_onboard_oauth_title"),
                            t(lang, "poe2.settings_onboard_oauth_body"),
                        )
                    } else if has_shared_acct {
                        (
                            t(lang, "poe2.settings_onboard_linked_title"),
                            t(lang, "poe2.settings_onboard_linked_body"),
                        )
                    } else {
                        (
                            t(lang, "poe2.settings_onboard_bind_title"),
                            t(lang, "poe2.settings_onboard_bind_body"),
                        )
                    };
                    let mut banner_cmd: Option<TrackerCommand> = None;
                    Self::render_settings_onboarding_banner(
                        ui,
                        avail_w,
                        GameMode::Poe2,
                        title_txt,
                        body_txt,
                        192.0,
                        |ui, btn_w| {
                            if state.oauth_in_flight {
                                let cancel_btn = egui::Button::new(
                                    RichText::new(t(lang, "poe2.settings_cancel_oauth"))
                                        .font(Self::font_semibold(12.0))
                                        .color(ACCENT_RED),
                                )
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(btn_w, 34.0));
                                if ui.add(cancel_btn).clicked() {
                                    banner_cmd = Some(TrackerCommand::CancelOAuthLogin);
                                }
                            } else if has_oauth_cid {
                                let cta_btn = egui::Button::new(
                                    RichText::new(t(lang, "settings.sign_in_poe"))
                                        .font(Self::font_semibold(12.0))
                                        .color(Color32::from_rgb(16, 18, 24)),
                                )
                                .fill(POE2_ACCENT)
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(244, 186, 134)))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(btn_w, 34.0));
                                if ui.add(cta_btn).clicked() {
                                    banner_cmd = Some(TrackerCommand::LaunchOAuthLogin);
                                }
                            } else if !has_shared_acct {
                                let cta_btn = egui::Button::new(
                                    RichText::new(t(lang, "settings.sign_in_poe"))
                                        .font(Self::font_semibold(12.0))
                                        .color(if web_busy {
                                            TEXT_MUTED
                                        } else {
                                            Color32::from_rgb(16, 18, 24)
                                        }),
                                )
                                .fill(if web_busy { BG_CARD_ALT } else { POE2_ACCENT })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if web_busy {
                                        BORDER_SUBTLE
                                    } else {
                                        Color32::from_rgb(244, 186, 134)
                                    },
                                ))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(btn_w, 34.0));
                                if ui.add_enabled(!web_busy, cta_btn).clicked() {
                                    banner_cmd = Some(TrackerCommand::LaunchWebLogin);
                                }
                            } else {
                                let refresh_btn = egui::Button::new(
                                    RichText::new(t(lang, "poe2.settings_refresh_poe2_leagues"))
                                        .font(Self::font_semibold(12.0))
                                        .color(POE2_ACCENT),
                                )
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                                .corner_radius(CornerRadius::same(3))
                                .min_size(Vec2::new(btn_w, 34.0));
                                if ui.add(refresh_btn).clicked() {
                                    banner_cmd = Some(TrackerCommand::FetchPoe2Leagues);
                                }
                            }
                        },
                    );
                    if let Some(cmd) = banner_cmd {
                        self.handle.send(cmd);
                    }
                }

                // Equal 50/50 2-column cards (`ACCOUNT / LEAGUE` | `TRACKING & PRICING`)
                let show_left_card = !vis.settings_account_auth.is_hidden
                    || !vis.settings_league_selector.is_hidden
                    || !vis.settings_character_selector.is_hidden
                    || !vis.settings_client_log_path.is_hidden;
                let show_right_card = !vis.settings_tracking_card.is_hidden;
                let two_col = show_left_card && show_right_card && avail_w >= 760.0;
                let col_w = if two_col {
                    ((avail_w - gap) / 2.0).floor()
                } else {
                    avail_w.floor()
                };

                if two_col {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        self.render_poe2_settings_auth_card(ui, state, vis, col_w, 420.0);
                        self.render_poe2_settings_tracking_card(
                            ui,
                            state,
                            vis,
                            col_w,
                            420.0,
                            &mut jump_to_stash,
                        );
                    });
                } else {
                    if show_left_card {
                        self.render_poe2_settings_auth_card(ui, state, vis, col_w, 0.0);
                    }
                    if show_left_card && show_right_card {
                        ui.add_space(gap);
                    }
                    if show_right_card {
                        self.render_poe2_settings_tracking_card(
                            ui,
                            state,
                            vis,
                            col_w,
                            0.0,
                            &mut jump_to_stash,
                        );
                    }
                }

                ui.add_space(14.0);
                self.render_about_footer_bar(ui, state);
            });

        if jump_to_stash {
            self.switch_tab(NavTab::Inventory);
        }
    }

    fn render_poe2_settings_auth_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        vis: ModeUiVisibility,
        col_w: f32,
        min_h: f32,
    ) {
        let lang = state.config.language;
        let has_oauth_cid = !crate::oauth::effective_client_id().is_empty();
        let web_busy = state.busy_message.is_some();
        let show_auth = !vis.settings_account_auth.is_hidden;

        column_card(ui, col_w, min_h, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if show_auth {
                        t(lang, "settings.account_auth")
                    } else {
                        t(lang, "poe2.settings_league_env")
                    })
                    .font(Self::font_semibold(10.5))
                    .color(TEXT_MUTED),
                );
                if show_auth {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (badge_txt, badge_col) = if state.oauth_connected {
                            (t(lang, "poe2.settings_badge_oauth_conn"), ACCENT_GREEN)
                        } else if state.oauth_in_flight {
                            (t(lang, "poe2.settings_badge_waiting_browser"), POE2_ACCENT)
                        } else if state.is_account_bound() {
                            (t(lang, "poe2.settings_badge_acct_linked"), POE2_ACCENT)
                        } else {
                            (t(lang, "common.not_signed_in"), ACCENT_AMBER)
                        };
                        ui.label(
                            RichText::new(badge_txt)
                                .font(Self::font_mono_bold(10.0))
                                .color(badge_col),
                        );
                    });
                }
            });
            ui.add_space(12.0);

            if show_auth {
                if state.oauth_in_flight {
                    let cancel_btn = egui::Button::new(
                        RichText::new(t(lang, "poe2.settings_cancel_oauth_full"))
                            .font(Self::font_semibold(12.5))
                            .color(ACCENT_RED),
                    )
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui.add(cancel_btn).clicked() {
                        self.handle.send(TrackerCommand::CancelOAuthLogin);
                    }
                } else if has_oauth_cid {
                    let lbl = if state.oauth_connected {
                        t(lang, "settings.reauth_poe")
                    } else {
                        t(lang, "settings.sign_in_poe")
                    };
                    let login_btn = egui::Button::new(
                        RichText::new(lbl)
                            .font(Self::font_semibold(12.5))
                            .color(POE2_ACCENT),
                    )
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui.add(login_btn).clicked() {
                        self.handle.send(TrackerCommand::LaunchOAuthLogin);
                    }
                } else {
                    let lbl = if state.is_account_bound() {
                        t(lang, "poe2.settings_reauth_acct")
                    } else {
                        t(lang, "settings.sign_in_poe")
                    };
                    let login_btn = egui::Button::new(
                        RichText::new(lbl)
                            .font(Self::font_semibold(12.5))
                            .color(if web_busy { TEXT_MUTED } else { POE2_ACCENT }),
                    )
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if web_busy {
                            BORDER_SUBTLE
                        } else {
                            POE2_ACCENT_DIM
                        },
                    ))
                    .corner_radius(CornerRadius::same(3))
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui.add_enabled(!web_busy, login_btn).clicked() {
                        self.handle.send(TrackerCommand::LaunchWebLogin);
                    }
                }
                ui.add_space(4.0);
                let auth_hint = if has_oauth_cid {
                    t(lang, "poe2.settings_auth_hint_oauth")
                } else {
                    t(lang, "poe2.settings_auth_hint_shared")
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(auth_hint)
                            .font(FontId::proportional(10.5))
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );

                if let Some(ref err) = state.oauth_error {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(err)
                                .font(FontId::proportional(11.0))
                                .color(ACCENT_RED),
                        )
                        .wrap(),
                    );
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                ui.label(
                    RichText::new(t(lang, "settings.account_name"))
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
                    t(lang, "poe2.settings_acct_placeholder"),
                    12.5,
                    6.0,
                );
                if acct_resp.changed() {
                    self.settings_dirty = true;
                }
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(t(lang, "poe2.settings_league_desc"))
                            .font(FontId::proportional(11.5))
                            .color(TEXT_SECONDARY),
                    )
                    .wrap(),
                );
            }

            if !vis.settings_league_selector.is_hidden
                || !vis.settings_character_selector.is_hidden
            {
                let selected_league = if self.draft_cfg.poe2_league.trim().is_empty() {
                    t(lang, "settings.select_league").to_string()
                } else {
                    self.draft_cfg.poe2_league.clone()
                };
                let league_placeholder = self.draft_cfg.poe2_league.trim().is_empty();
                let has_league_chars = state
                    .poe2_characters
                    .iter()
                    .any(|c| c.league.eq_ignore_ascii_case(&self.draft_cfg.poe2_league));
                let (selected_char, char_placeholder) = if state.poe2_characters_loading {
                    (t(lang, "poe2.settings_loading_chars").to_string(), true)
                } else if !self.draft_cfg.poe2_character_name.trim().is_empty() {
                    (self.draft_cfg.poe2_character_name.clone(), false)
                } else if !state.oauth_connected && state.poe2_characters.is_empty() {
                    (t(lang, "poe2.settings_connect_oauth").to_string(), true)
                } else if state.poe2_characters.is_empty() {
                    (t(lang, "settings.load_characters_ell").to_string(), true)
                } else if !has_league_chars {
                    (
                        tf(
                            lang,
                            "settings.no_league_chars",
                            &[("league", &self.draft_cfg.poe2_league)],
                        ),
                        true,
                    )
                } else {
                    (t(lang, "settings.select_character").to_string(), true)
                };
                self.render_settings_league_char_row(
                    ui,
                    ModeTheme::poe2(),
                    &selected_league,
                    league_placeholder,
                    &selected_char,
                    char_placeholder,
                    !vis.settings_character_selector.is_hidden,
                );
            }

            if !vis.settings_client_log_path.is_hidden {
                Self::render_settings_client_log_row(
                    ui,
                    lang,
                    t(lang, "poe2.settings_log_path"),
                    &mut self.draft_cfg.poe2_client_log_path,
                    Some(t(lang, "poe2.settings_autodetect_log_tip")),
                    &mut self.settings_dirty,
                    crate::config::guess_poe2_client_log_path,
                );
            }

            ui.add_space(18.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let save_btn = egui::Button::new(
                    RichText::new(t(lang, "settings.save_settings"))
                        .font(Self::font_semibold(12.0))
                        .color(POE2_ACCENT),
                )
                .fill(BG_CARD_ALT)
                .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                .min_size(Vec2::new(108.0, 30.0));
                if ui.add(save_btn).clicked() {
                    self.handle.send(TrackerCommand::SavePoe2Settings {
                        account_name: self.draft_cfg.account_name.clone(),
                        poe2_league: self.draft_cfg.poe2_league.clone(),
                        poe2_character_name: self.draft_cfg.poe2_character_name.clone(),
                        poe2_client_log_path: self.draft_cfg.poe2_client_log_path.clone(),
                    });
                    self.settings_dirty = false;
                }

                if ui
                    .add(
                        egui::Button::new(t(lang, "poe2.settings_refresh_leagues"))
                            .min_size(Vec2::new(112.0, 30.0)),
                    )
                    .clicked()
                {
                    self.handle.send(TrackerCommand::FetchPoe2Leagues);
                }

                if !vis.settings_load_characters_btn.is_hidden {
                    let can_load_chars = state.oauth_connected && !state.poe2_characters_loading;
                    let char_btn_resp = ui.add_enabled(
                        can_load_chars,
                        egui::Button::new(t(lang, "settings.load_characters"))
                            .min_size(Vec2::new(112.0, 30.0)),
                    );
                    if char_btn_resp
                        .on_disabled_hover_text(t(lang, "poe2.settings_requires_oauth_tip"))
                        .clicked()
                    {
                        self.handle.send(TrackerCommand::FetchPoe2Characters);
                    }
                }
            });

            if !vis.settings_disconnect_account.is_hidden
                && (state.oauth_connected
                    || state.poesessid_configured
                    || !state.config.account_name.trim().is_empty())
            {
                self.render_settings_disconnect_section(
                    ui,
                    t(lang, "poe2.settings_disconnect_tip"),
                    t(lang, "poe2.settings_disconnect_confirm"),
                );
            }
        });
    }

    fn render_poe2_settings_tracking_card(
        &mut self,
        ui: &mut egui::Ui,
        state: &TrackerState,
        vis: ModeUiVisibility,
        col_w: f32,
        min_h: f32,
        go_stash: &mut bool,
    ) {
        let lang = state.config.language;
        let (mut rate_pairs, cur_names) = Self::collect_poe2_rate_pairs_and_names(state);
        let mut rates_changed = false;
        let mut revoke_consent = false;
        let mut revoke_capture_only = false;
        let inc_tabs = state.poe2_tabs.iter().filter(|t| t.included).count();
        let tot_tabs = state.poe2_tabs.len();
        column_card(ui, col_w, min_h, |ui| {
            ui.label(
                RichText::new(t(lang, "poe2.settings_tracking_pricing"))
                    .font(Self::font_semibold(10.0))
                    .color(TEXT_MUTED),
            );
            ui.add_space(12.0);

            self.render_settings_language_row(ui, state, POE2_ACCENT, POE2_ACCENT_DIM);
            ui.add_space(10.0);

            let inc_s = inc_tabs.to_string();
            let tot_s = tot_tabs.to_string();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tf(
                        lang,
                        "poe2.settings_virtual_tabs",
                        &[("inc", &inc_s), ("tot", &tot_s)],
                    ))
                    .font(FontId::proportional(12.0))
                    .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(t(lang, "common.configure"))
                                .font(FontId::proportional(11.5))
                                .color(POE2_ACCENT),
                        )
                        .clicked()
                    {
                        *go_stash = true;
                    }
                });
            });
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.min_item_value"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.poe2_ui.draft_min_exalted)
                            .range(0.0..=500.0)
                            .speed(0.5)
                            .suffix(" ex"),
                    );
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.auto_snapshot_interval"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.poe2_ui.draft_auto_snapshot_mins)
                            .range(0..=180)
                            .suffix(" min"),
                    );
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "settings.auto_price_interval"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.poe2_ui.draft_auto_price_mins)
                            .range(0..=60)
                            .suffix(" min"),
                    );
                });
            });
            if !vis.settings_include_gear_toggle.is_hidden {
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.poe2_ui.draft_include_gear,
                    RichText::new(t(lang, "poe2.settings_include_gear"))
                        .font(FontId::proportional(12.0))
                        .color(TEXT_SECONDARY),
                );
            }

            if !vis.settings_currency_rates.is_hidden {
                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);

                if Self::render_settings_rates_section(
                    ui,
                    lang,
                    &mut rate_pairs,
                    &cur_names,
                    "poe2_set_rate",
                    crate::config::default_poe2_currency_rate_pairs,
                    |_| CurrencyRatePair {
                        base: "Divine Orb".to_string(),
                        quote: "Mirror of Kalandra".to_string(),
                    },
                ) {
                    rates_changed = true;
                }
            }

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(t(lang, "poe2.settings_consent_title"))
                        .font(Self::font_semibold(10.0))
                        .color(TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (b_txt, b_col) = if state.screenshot_consent.is_some() {
                        (t(lang, "common.enabled"), ACCENT_GREEN)
                    } else {
                        (t(lang, "poe2.settings_not_enabled"), TEXT_MUTED)
                    };
                    ui.label(
                        RichText::new(b_txt)
                            .font(Self::font_mono_bold(10.0))
                            .color(b_col),
                    );
                });
            });
            ui.add_space(6.0);
            if let Some(ref consent) = state.screenshot_consent {
                let path_s = crate::config::screenshot_consent_path().display().to_string();
                ui.label(
                    RichText::new(tf(lang, "poe2.settings_artifact", &[("path", &path_s)]))
                        .font(Self::font_mono(10.0))
                        .color(TEXT_MUTED),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "poe2.settings_accepted",
                            &[("ts", &consent.accepted_at)],
                        ))
                        .font(FontId::proportional(10.5))
                        .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let rev_btn = egui::Button::new(
                            RichText::new(t(lang, "poe2.settings_revoke_consent"))
                                .font(Self::font_semibold(11.0))
                                .color(ACCENT_RED),
                        )
                        .fill(BG_CARD_ALT)
                        .stroke(Stroke::new(
                            1.0_f32,
                            Color32::from_rgba_unmultiplied(224, 108, 117, 130),
                        ))
                        .min_size(Vec2::new(152.0, 24.0));
                        if ui.add(rev_btn).clicked() {
                            revoke_consent = true;
                        }
                        if consent.screen_capture_allowed {
                            let cap_btn = egui::Button::new(
                                RichText::new(t(lang, "poe2.settings_revoke_capture"))
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_CARD_ALT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .min_size(Vec2::new(102.0, 24.0));
                            if ui
                                .add(cap_btn)
                                .on_hover_text(t(lang, "poe2.settings_revoke_capture_tip"))
                                .clicked()
                            {
                                revoke_capture_only = true;
                            }
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if consent.screen_capture_allowed {
                        t(lang, "poe2.settings_capture_allowed")
                    } else {
                        t(lang, "poe2.settings_capture_prompt")
                    })
                    .font(FontId::proportional(10.5))
                    .color(if consent.screen_capture_allowed {
                        POE2_ACCENT
                    } else {
                        TEXT_MUTED
                    }),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(lang, "poe2.settings_consent_disabled"))
                            .font(FontId::proportional(11.0))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(
                                RichText::new(t(lang, "poe2.settings_open_stash"))
                                    .font(FontId::proportional(11.0))
                                    .color(POE2_ACCENT),
                            )
                            .clicked()
                        {
                            *go_stash = true;
                        }
                    });
                });
            }
        });
        if rates_changed {
            self.draft_cfg.poe2_currency_rate_pairs = rate_pairs.clone();
            self.handle
                .send(TrackerCommand::UpdatePoe2CurrencyRatePairs(rate_pairs));
        }
        if revoke_consent {
            self.handle.send(TrackerCommand::RevokeScreenshotConsent);
        } else if revoke_capture_only {
            self.handle
                .send(TrackerCommand::SetPoe2ScreenCaptureConsent(false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::make_test_app;

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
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

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        fn walk(s: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match s {
                egui::Shape::Text(t) if t.galley.text().trim() == needle => {
                    Some(s.visual_bounding_rect().center())
                }
                egui::Shape::Vec(v) => v.iter().find_map(|ch| walk(ch, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    /// Returns the text layout box center (`galley.rect`) rather than glyph ink bounds so
    /// vertical toolbar alignment checks remain invariant across OS font ascender/descender
    /// metrics (e.g., Windows `Segoe UI` + `Consolas` vs. Linux `Noto Sans` + `Liberation Mono`).
    fn find_text_layout_center(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn walk(s: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match s {
                egui::Shape::Text(t) if t.galley.text().trim() == needle => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                egui::Shape::Vec(v) => v.iter().find_map(|ch| walk(ch, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    #[test]
    fn poe2_inventory_layout_is_symmetrical_non_overlapping_and_has_two_flasks_and_three_charms() {
        for u in [38.0_f32, 54.0, 72.0, 96.0] {
            let l = compute_poe2_inventory_layout(egui::pos2(20.0, 20.0), u);
            let cx = l.helm.center().x;

            assert!((l.weapon.center().x + l.offhand.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.gloves.center().x + l.boots.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.ring_l.center().x + l.ring_r.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.life_flask.center().x + l.mana_flask.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.charms[1].center().x - cx).abs() <= 1.5);

            let mut all = vec![
                ("weapon", l.weapon),
                ("offhand", l.offhand),
                ("helm", l.helm),
                ("body", l.body),
                ("belt", l.belt),
                ("gloves", l.gloves),
                ("boots", l.boots),
                ("ring_l", l.ring_l),
                ("ring_r", l.ring_r),
                ("amulet", l.amulet),
                ("life_flask", l.life_flask),
                ("mana_flask", l.mana_flask),
                ("charm_0", l.charms[0]),
                ("charm_1", l.charms[1]),
                ("charm_2", l.charms[2]),
            ];
            for (idx, r) in l.jewel_slots.iter().enumerate() {
                all.push((
                    if idx == 0 {
                        "j0"
                    } else if idx == 1 {
                        "j1"
                    } else {
                        "j2"
                    },
                    *r,
                ));
            }
            for i in 0..all.len() {
                for j in (i + 1)..all.len() {
                    let inter = all[i].1.intersect(all[j].1);
                    assert!(
                        !inter.is_positive(),
                        "PoE 2 slots {} and {} overlap at u={u}: {:?} vs {:?}",
                        all[i].0,
                        all[j].0,
                        all[i].1,
                        all[j].1
                    );
                }
            }
        }
    }

    #[test]
    fn game_mode_switcher_toggles_poe1_and_poe2_renders_all_six_tabs_and_emits_zero_commands() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.visibility = UiVisibilityConfig::all_visible();
        app.handle.cmd_tx = cmd_tx;
        app.active_tab = NavTab::Overview;
        assert_eq!(app.game_mode, GameMode::Poe1);

        let state = app.handle.state.lock().clone();
        let sz = Vec2::new(1360.0, 860.0);

        let run_frame = |app: &mut PoeWealthApp, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default().show(ctx, |ui| match app.game_mode {
                        GameMode::Poe1 => app.render_overview(ui, &state),
                        GameMode::Poe2 => match app.active_tab {
                            NavTab::Overview => app.render_poe2_overview(ui, &state),
                            NavTab::Inventory => app.render_poe2_inventory(ui, &state),
                            NavTab::Goals => app.render_goals(ui, &state),
                            NavTab::Snapshots => app.render_poe2_snapshots(ui, &state),
                            NavTab::Character => app.render_poe2_character(ui, state.config.language),
                            NavTab::Settings => app.render_poe2_settings(ui, &state),
                        },
                    });
                },
            )
        };

        let click_at = |app: &mut PoeWealthApp, pos: egui::Pos2| {
            let _ = run_frame(app, vec![egui::Event::PointerMoved(pos)]);
            let _ = run_frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
        };

        // 1. PoE 1 Overview displays united LAST SNAPSHOT + rate and ACTIVE GOAL card
        let initial = run_frame(&mut app, Vec::new());
        let p1_texts = collect_texts(&initial.shapes);
        assert!(
            p1_texts.iter().any(|s| s == "ACTIVE GOAL")
                && p1_texts.iter().any(|s| s.ends_with("div/hr"))
                && p1_texts.iter().any(|s| s == "CURRENCY RATES")
                && p1_texts.iter().any(|s| s.starts_with("TOP HOLDINGS")),
            "PoE 1 Overview must render ACTIVE GOAL, united div/hr rate, CURRENCY RATES, and TOP HOLDINGS; saw: {p1_texts:?}"
        );

        // 2. Click `PoE 2` on the right side of the folder-tab strip
        let poe2_pos = find_text_center(&initial.shapes, "PoE 2")
            .expect("Folder-tab strip must render PoE 2 switcher pill");
        let poe1_pos = find_text_center(&initial.shapes, "PoE 1")
            .expect("Folder-tab strip must render PoE 1 switcher pill");
        assert!(poe2_pos.x > sz.x * 0.75);

        let _ = click_at(&mut app, poe2_pos);
        assert_eq!(app.game_mode, GameMode::Poe2);
        assert_eq!(app.window_geom.game_mode, GameMode::Poe2);
        let after_p2 = run_frame(&mut app, Vec::new());
        let p2_texts = collect_texts(&after_p2.shapes);
        assert!(
            p2_texts.iter().any(|s| s == "[PoE 2 Ready]")
                && p2_texts.iter().any(|s| s == "ACTIVE GOAL")
                && p2_texts.iter().any(|s| s == "ASSET ALLOCATION")
                && p2_texts.iter().any(|s| s == "TOP HOLDINGS (0)")
                && p2_texts.iter().any(|s| s == "1,208")
                && p2_texts.iter().any(|s| s == "650")
                && !p2_texts.iter().any(|s| s == "RECENT SNAPSHOTS"),
            "PoE 2 Overview must render live exchange rates (1,208 / 650), Active Goal, Asset Allocation, Top Holdings; saw: {p2_texts:?}"
        );

        // 3. Disabled PoE 2 header buttons emit ZERO commands; enabled `Update Prices` emits RefreshPoe2Prices
        for btn_lbl in ["Sync Stash", "Sync Char"] {
            let pos = find_text_center(&after_p2.shapes, btn_lbl)
                .unwrap_or_else(|| panic!("Header button {btn_lbl} missing in PoE 2 mode"));
            let _ = click_at(&mut app, pos);
        }
        assert!(cmd_rx.try_recv().is_err());

        let price_pos = find_text_center(&after_p2.shapes, "Update Prices")
            .expect("Update Prices button must render in PoE 2 mode");
        let _ = click_at(&mut app, price_pos);
        match cmd_rx
            .try_recv()
            .expect("Update Prices must dispatch RefreshPoe2Prices")
        {
            TrackerCommand::RefreshPoe2Prices { force } => assert!(force),
            other => panic!("Unexpected command: {other:?}"),
        }

        // 4. All remaining 5 PoE 2 tabs render cleanly (PoE 2 Stash shows opt-in consent gate when unconsented)
        app.active_tab = NavTab::Inventory;
        let stash_texts = collect_texts(&run_frame(&mut app, Vec::new()).shapes);
        assert!(
            stash_texts.iter().any(|s| s == "Virtual tabs (0/0)")
                && stash_texts
                    .iter()
                    .any(|s| s == "POE 2 STASH API NOT YET AVAILABLE")
                && stash_texts
                    .iter()
                    .any(|s| s == "Opt-In Offline Screenshot Stash Import"),
            "PoE 2 Stash must show opt-in screenshot consent gate before consent; saw: {stash_texts:?}"
        );

        app.active_tab = NavTab::Goals;
        let goals_texts = collect_texts(&run_frame(&mut app, Vec::new()).shapes);
        assert!(
            goals_texts.iter().any(|s| s == "TRACK AN ITEM")
                && goals_texts.iter().any(|s| s == "TRACKED LIST (0)")
                && goals_texts
                    .iter()
                    .any(|s| s == "Goal Tracking & Economy Inspector"),
            "PoE 2 Goals must mirror PoE 1 layout; saw: {goals_texts:?}"
        );

        app.active_tab = NavTab::Snapshots;
        let snap_texts = collect_texts(&run_frame(&mut app, Vec::new()).shapes);
        assert!(
            snap_texts.iter().any(|s| s == "FULL-ECONOMY SNAPSHOTS")
                && snap_texts.iter().any(|s| s == "SNAPSHOTS (NEWEST FIRST)")
                && snap_texts.iter().any(|s| s == "ECONOMY DIFF BREAKDOWN"),
            "PoE 2 Snapshots must mirror PoE 1 layout; saw: {snap_texts:?}"
        );

        app.active_tab = NavTab::Character;
        let char_texts = collect_texts(&run_frame(&mut app, Vec::new()).shapes);
        assert!(
            char_texts.iter().any(|s| s == "INVENTORY")
                && char_texts.iter().any(|s| s.contains("Skills & Spirit Gems"))
                && char_texts.iter().any(|s| s.contains("Charm")),
            "PoE 2 Character must render PoE 2 paperdoll; saw: {char_texts:?}"
        );

        app.active_tab = NavTab::Settings;
        let set_texts = collect_texts(&run_frame(&mut app, Vec::new()).shapes);
        assert!(
            set_texts.iter().any(|s| s == "ACCOUNT & AUTHENTICATION")
                && set_texts.iter().any(|s| s == "TRACKING & PRICING")
                && set_texts
                    .iter()
                    .any(|s| s.starts_with("OVERVIEW CURRENCY RATES")),
            "PoE 2 Settings must mirror PoE 1 layout; saw: {set_texts:?}"
        );

        assert!(cmd_rx.try_recv().is_err());

        // 5. Switch back to PoE 1 cleanly
        let _ = click_at(&mut app, poe1_pos);
        assert_eq!(app.game_mode, GameMode::Poe1);
        assert_eq!(app.window_geom.game_mode, GameMode::Poe1);
    }

    #[test]
    fn poe2_settings_enumerates_character_leagues_and_character_dropdown_and_dispatches_auth_commands()
    {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.visibility = UiVisibilityConfig::all_visible();
        app.handle.cmd_tx = cmd_tx;
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Settings;

        // Seed authenticated OAuth 2.1 state with PoE 2 characters across 2 leagues + 1 empty league
        let mut state = app.handle.state.lock().clone();
        state.oauth_connected = true;
        state.oauth_account_name = "ExileHero#4242".to_string();
        state.config.account_name = "ExileHero#4242".to_string();
        state.config.poe2_league = "Dawn of the Hunt".to_string();
        state.config.poe2_character_name = "MonkTwo".to_string();
        state.poe2_characters = std::sync::Arc::new(vec![
            crate::poe_api::CharacterSummary {
                name: "MonkTwo".to_string(),
                league: "Dawn of the Hunt".to_string(),
                class: "Invoker".to_string(),
                level: 95,
            },
            crate::poe_api::CharacterSummary {
                name: "HuntressOne".to_string(),
                league: "Dawn of the Hunt".to_string(),
                class: "Amazon".to_string(),
                level: 88,
            },
            crate::poe_api::CharacterSummary {
                name: "SparkMage".to_string(),
                league: "Standard".to_string(),
                class: "Stormweaver".to_string(),
                level: 91,
            },
        ]);
        state.poe2_available_leagues = vec![
            "Dawn of the Hunt".to_string(),
            "Standard".to_string(),
            "Hardcore".to_string(),
        ];
        app.draft_cfg = state.config.clone();

        let sz = Vec2::new(1360.0, 860.0);
        let run_frame = |app: &mut PoeWealthApp, st: &TrackerState, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, st);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_poe2_settings(ui, st);
                    });
                    if app.settings_league_open {
                        app.render_settings_league_popup(ctx, st);
                    }
                    if app.settings_char_open {
                        app.render_settings_char_popup(ctx, st);
                    }
                },
            )
        };
        let click_at = |app: &mut PoeWealthApp, st: &TrackerState, pos: egui::Pos2| {
            let _ = run_frame(app, st, vec![egui::Event::PointerMoved(pos)]);
            let _ = run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
        };

        // 1. Initial frame renders OAuth 2.1 status, top-bar PoE 2 char metadata, and active dropdown labels
        let frame1 = run_frame(&mut app, &state, Vec::new());
        let texts1 = collect_texts(&frame1.shapes);
        assert!(
            texts1.iter().any(|s| s == "OAUTH 2.1 CONNECTED")
                && texts1.iter().any(|s| s == "[OAuth 2.1]")
                && texts1.iter().any(|s| s == "Lv. 95, Invoker")
                && texts1.iter().any(|s| s == "Dawn of the Hunt")
                && texts1.iter().any(|s| s == "MonkTwo"),
            "PoE 2 Settings & top bar must show OAuth 2.1 connected badge, active league, and active character metadata; saw: {texts1:?}"
        );

        // 2. Open PoE 2 League dropdown: must enumerate ONLY character-bearing leagues with counts
        let lg_center = app.settings_league_rect.center();
        let _ = click_at(&mut app, &state, lg_center);
        assert!(app.settings_league_open);
        let lg_frame = run_frame(&mut app, &state, Vec::new());
        let lg_texts = collect_texts(&lg_frame.shapes);
        assert!(
            lg_texts.iter().any(|s| s == "Dawn of the Hunt (2)")
                && lg_texts.iter().any(|s| s == "Standard (1)")
                && !lg_texts.iter().any(|s| s == "Hardcore"),
            "PoE 2 League dropdown must enumerate leagues with characters and omit empty leagues; saw: {lg_texts:?}"
        );

        // 3. Click `Standard (1)` -> switches draft league, auto-picks `SparkMage`, emits SelectPoe2League
        let std_pos = find_text_center(&lg_frame.shapes, "Standard (1)")
            .expect("Standard (1) row must appear in PoE 2 league dropdown");
        let _ = click_at(&mut app, &state, std_pos);
        assert!(!app.settings_league_open);
        assert_eq!(app.draft_cfg.poe2_league, "Standard");
        assert_eq!(app.draft_cfg.poe2_character_name, "SparkMage");
        match cmd_rx.try_recv().expect("SelectPoe2League command expected") {
            TrackerCommand::SelectPoe2League(lg) => assert_eq!(lg, "Standard"),
            other => panic!("Unexpected command: {other:?}"),
        }

        // 4. Switch back to Dawn of the Hunt, open Character dropdown, pick HuntressOne -> emits SelectPoe2Character
        app.draft_cfg.poe2_league = "Dawn of the Hunt".to_string();
        app.draft_cfg.poe2_character_name = "MonkTwo".to_string();
        let _ = run_frame(&mut app, &state, Vec::new());
        let ch_center = app.settings_char_rect.center();
        let _ = click_at(&mut app, &state, ch_center);
        assert!(app.settings_char_open);
        let ch_frame = run_frame(&mut app, &state, Vec::new());
        let ch_texts = collect_texts(&ch_frame.shapes);
        assert!(
            ch_texts.iter().any(|s| s == "MonkTwo")
                && ch_texts.iter().any(|s| s == "HuntressOne")
                && !ch_texts.iter().any(|s| s == "SparkMage"),
            "PoE 2 Character dropdown must filter to active league; saw: {ch_texts:?}"
        );
        let hunt_pos = find_text_center(&ch_frame.shapes, "HuntressOne")
            .expect("HuntressOne must appear in PoE 2 character dropdown");
        let _ = click_at(&mut app, &state, hunt_pos);
        assert!(!app.settings_char_open);
        assert_eq!(app.draft_cfg.poe2_character_name, "HuntressOne");
        match cmd_rx
            .try_recv()
            .expect("SelectPoe2Character command expected")
        {
            TrackerCommand::SelectPoe2Character(ch) => assert_eq!(ch, "HuntressOne"),
            other => panic!("Unexpected command: {other:?}"),
        }

        // 5. Client ID must never be exposed in user Settings UI, and clicking Save Settings dispatches SavePoe2Settings
        let after_frame = run_frame(&mut app, &state, Vec::new());
        let after_texts = collect_texts(&after_frame.shapes);
        assert!(
            !after_texts.iter().any(|s| s.contains("Client ID")),
            "OAuth Client ID must remain an internal compiled-in value, never exposed in Settings UI; saw: {after_texts:?}"
        );
        let save_pos = find_text_center(&after_frame.shapes, "Save Settings")
            .expect("Save Settings button must render in PoE 2 Settings");
        let _ = click_at(&mut app, &state, save_pos);
        match cmd_rx.try_recv().expect("SavePoe2Settings command expected") {
            TrackerCommand::SavePoe2Settings {
                account_name,
                poe2_league,
                poe2_character_name,
                ..
            } => {
                assert_eq!(account_name, "ExileHero#4242");
                assert_eq!(poe2_league, "Dawn of the Hunt");
                assert_eq!(poe2_character_name, "HuntressOne");
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }

    #[test]
    fn poe2_goals_search_tooltip_history_chart_and_overview_active_goal_work() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Goals;

        let mut state = app.handle.state.lock().clone();
        let sz = Vec2::new(1360.0, 860.0);

        let run_frame = |app: &mut PoeWealthApp, st: &TrackerState, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, st);
                    egui::CentralPanel::default().show(ctx, |ui| match app.active_tab {
                        NavTab::Overview => app.render_poe2_overview(ui, st),
                        NavTab::Goals => app.render_goals(ui, st),
                        _ => {}
                    });
                    if app.goal_search_open && app.active_tab == NavTab::Goals {
                        app.render_goal_search_popup(ctx, st);
                    }
                },
            )
        };
        let click_at = |app: &mut PoeWealthApp, st: &TrackerState, pos: egui::Pos2| {
            let _ = run_frame(app, st, vec![egui::Event::PointerMoved(pos)]);
            let _ = run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
        };

        // 1. Typing "Mage" opens floating dropdown with PoE 2 Unique catalog & base type
        app.goal_search_query = "Mage".to_string();
        app.goal_search_open = true;
        let _ = run_frame(&mut app, &state, Vec::new());
        let search_frame = run_frame(&mut app, &state, Vec::new());
        let search_texts = collect_texts(&search_frame.shapes);
        assert!(
            search_texts.iter().any(|s| s == "Mageblood")
                && search_texts.iter().any(|s| s == "280 div")
                && search_texts.iter().any(|s| s.contains("Utility Belt")),
            "PoE 2 Goals dropdown must list Mageblood (Utility Belt) at 280 div; saw: {search_texts:?}"
        );

        // 2. Clicking Mageblood dispatches AddPoe2TrackedGoal with UniqueAccessory
        let mb_pos = find_text_center(&search_frame.shapes, "Mageblood")
            .expect("Mageblood row must be clickable in PoE 2 Goals dropdown");
        let _ = click_at(&mut app, &state, mb_pos);
        match cmd_rx
            .try_recv()
            .expect("Clicking PoE 2 unique match must emit AddPoe2TrackedGoal")
        {
            TrackerCommand::AddPoe2TrackedGoal { name, raw_category } => {
                assert_eq!(name, "Mageblood");
                assert_eq!(raw_category, "UniqueAccessory");
            }
            other => panic!("Unexpected command: {other:?}"),
        }

        // 2b. Typing "Head" also matches Headhunter immediately in the PoE 2 Unique catalog
        app.goal_search_query = "Head".to_string();
        app.goal_search_open = true;
        let _ = run_frame(&mut app, &state, Vec::new());
        let hh_frame = run_frame(&mut app, &state, Vec::new());
        let hh_texts = collect_texts(&hh_frame.shapes);
        assert!(
            hh_texts.iter().any(|s| s == "Headhunter")
                && hh_texts.iter().any(|s| s.contains("Heavy Belt")),
            "PoE 2 Goals dropdown must list Headhunter (Heavy Belt); saw: {hh_texts:?}"
        );
        app.goal_search_query.clear();
        app.goal_search_open = false;

        // 3. Seed an active PoE 2 tracked goal with poe2db tooltip mods + daily history
        let now = Utc::now();
        state.poe2_goals = std::sync::Arc::new(vec![crate::goals::TrackedGoal {
            id: 77,
            league: crate::goals::poe2_goal_db_league_key(&state.config.poe2_league),
            name: "Soul Core of Azcapa".to_string(),
            variant: String::new(),
            raw_category: "SoulCores".to_string(),
            base_type: "Soul Core".to_string(),
            item_class: 5,
            icon: String::new(),
            target_qty: 1,
            is_active_goal: true,
            notify_on_reach: false,
            notified_reached: false,
            last_unit_chaos: 604.0,
            listing_count: 0,
            level_required: None,
            properties: vec!["Stack Size: 1/10".to_string()],
            enchant_mods: Vec::new(),
            implicit_mods: Vec::new(),
            explicit_mods: vec!["Martial Weapons: +15 to Spirit".to_string()],
            mutated_mods: Vec::new(),
            corrupted: false,
            sec_descr: String::new(),
            flavour_text: String::new(),
            description: "Place into an empty Rune Socket.".to_string(),
            history: vec![
                crate::goals::GoalHistoryPoint {
                    timestamp: now - chrono::Duration::days(2),
                    chaos_value: 540.0,
                    listing_count: 0,
                },
                crate::goals::GoalHistoryPoint {
                    timestamp: now,
                    chaos_value: 604.0,
                    listing_count: 0,
                },
            ],
            tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
            added_at: now,
        }]);

        let goal_frame = run_frame(&mut app, &state, Vec::new());
        let goal_texts = collect_texts(&goal_frame.shapes);
        assert!(
            goal_texts.iter().any(|s| s == "TRACKED LIST (1)")
                && goal_texts.iter().any(|s| s == "Soul Core of Azcapa")
                && goal_texts.iter().any(|s| s == "ACTIVE")
                && goal_texts.iter().any(|s| s == "Exalted")
                && goal_texts.iter().any(|s| s == "Divine")
                && goal_texts
                    .iter()
                    .any(|s| s.contains("Martial Weapons: +15 to Spirit")),
            "PoE 2 Goals tab must render tracked goal, ACTIVE badge, Exalted/Divine chart toggle, and poe2db tooltip mods; saw: {goal_texts:?}"
        );

        // 4. Switch to PoE 2 Overview: ACTIVE GOAL KPI card must display Soul Core of Azcapa & 604 ex target
        app.active_tab = NavTab::Overview;
        let ov_frame = run_frame(&mut app, &state, Vec::new());
        let ov_texts = collect_texts(&ov_frame.shapes);
        assert!(
            ov_texts.iter().any(|s| s == "ACTIVE GOAL")
                && ov_texts.iter().any(|s| s == "Soul Core of Azcapa")
                && ov_texts.iter().any(|s| s == "0 / 604 ex"),
            "PoE 2 Overview ACTIVE GOAL KPI card must render active PoE 2 goal name and Exalted target; saw: {ov_texts:?}"
        );
    }

    #[test]
    fn poe2_mageblood_goal_renders_affix_selector_live_trade2_price_and_source_badge() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, _cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Goals;

        let mut state = app.handle.state.lock().clone();
        state.config.poe2_league = "Standard".to_string();
        let mut prices = crate::poe2_pricing::Poe2PriceTable {
            league: "Standard".to_string(),
            divine_exalted: 1492.0,
            scout_league: "Forbidden Rites".to_string(),
            scout_divine_exalted: 292.7,
            ..Default::default()
        };
        prices.by_name.insert(
            "mageblood".to_string(),
            crate::poe2_pricing::Poe2PriceEntry {
                name: "Mageblood".to_string(),
                id: "14035".to_string(),
                details_id: String::new(),
                api_type: "poe2scout:accessory".to_string(),
                category: "UniqueAccessory".to_string(),
                divine_value: 280.0,
                exalted_value: 280.0 * 1492.0,
                volume_divine: 0.0,
                change_7d_pct: Some(4.0),
                sparkline: vec![0.0, 2.0, 4.0],
                icon: String::new(),
                base_type: "Utility Belt".to_string(),
                scout_item_id: Some(14035),
                listing_count: 4537,
            },
        );
        prices.finalize();
        state.poe2_prices = std::sync::Arc::new(prices);

        let now = Utc::now();
        state.poe2_goals = std::sync::Arc::new(vec![crate::goals::TrackedGoal {
            id: 91,
            league: crate::goals::poe2_goal_db_league_key("Standard"),
            name: "Mageblood".to_string(),
            variant: "2x Quicksilver, Silver".to_string(),
            raw_category: "UniqueAccessory".to_string(),
            base_type: "Utility Belt".to_string(),
            item_class: 3,
            icon: String::new(),
            target_qty: 1,
            is_active_goal: true,
            notify_on_reach: false,
            notified_reached: false,
            last_unit_chaos: 988.0 * 1492.0,
            listing_count: 152,
            level_required: Some(68),
            properties: vec!["Belts".to_string()],
            enchant_mods: Vec::new(),
            implicit_mods: vec!["Has (1-3) Charm Slots".to_string()],
            explicit_mods: vec![
                "2x Legacy of Quicksilver (30% inc. Move Speed)".to_string(),
                "Legacy of Silver (30% inc. Skill Speed)".to_string(),
                "All Mage's Legacies have (25-50)% increased effect per duplicate Mage's Legacy you have"
                    .to_string(),
            ],
            mutated_mods: Vec::new(),
            corrupted: false,
            sec_descr: String::new(),
            flavour_text: String::new(),
            description: String::new(),
            history: vec![
                crate::goals::GoalHistoryPoint {
                    timestamp: now - chrono::Duration::days(7),
                    chaos_value: 260.0 * 1492.0,
                    listing_count: 4200,
                },
                crate::goals::GoalHistoryPoint {
                    timestamp: now,
                    chaos_value: 280.0 * 1492.0,
                    listing_count: 4537,
                },
            ],
            tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
            added_at: now,
        }]);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 820.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |c| {
            egui::CentralPanel::default().show(c, |ui| {
                app.render_goals(ui, &state);
            });
        });
        let texts = collect_texts(&out.shapes);
        assert!(
            texts.iter().any(|s| s == "MAGE'S LEGACY AFFIXES")
                && texts.iter().any(|s| s == "1: Quicksilver")
                && texts.iter().any(|s| s == "2: Quicksilver")
                && texts.iter().any(|s| s == "3: Silver")
                && texts.iter().any(|s| s == "4: Any")
                && texts.iter().any(|s| s.contains("152 on Trade 2"))
                && texts.iter().any(|s| s.contains("Roll: Trade 2 (Standard)"))
                && texts.iter().any(|s| s.contains("988")),
            "PoE 2 Mageblood Goals inspector must render 4-slot affix selector, Trade 2 count/price, and source badge; saw: {texts:?}"
        );
    }

    #[test]
    fn currency_rates_icons_are_enlarged_and_prices_align_with_peer_kpi_row3_in_both_games() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        let state = app.handle.state.lock().clone();
        // Seed test textures for PoE 2 currency icons so icon meshes emit
        for name in ["Divine Orb", "Exalted Orb", "Chaos Orb", "Mirror of Kalandra"] {
            if let Some(url) = state.poe2_prices.icon_for(name) {
                app.icons.insert_test_texture(&ctx, url, 94, 94);
            }
        }
        // Seed test textures for PoE 1 currency icons too
        for pair in &state.config.currency_rate_pairs {
            let bu = state.prices.currency_icon_url(&pair.base);
            let qu = state.prices.currency_icon_url(&pair.quote);
            if !bu.is_empty() {
                app.icons.insert_test_texture(&ctx, &bu, 47, 47);
            }
            if !qu.is_empty() {
                app.icons.insert_test_texture(&ctx, &qu, 47, 47);
            }
        }

        let sz = Vec2::new(1360.0, 860.0);
        let find_y_containing = |shapes: &[egui::epaint::ClippedShape], needle: &str| -> Option<f32> {
            fn walk(s: &egui::Shape, needle: &str) -> Option<f32> {
                match s {
                    egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                        Some(s.visual_bounding_rect().center().y)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|ch| walk(ch, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        };
        let collect_icon_widths = |shapes: &[egui::epaint::ClippedShape]| -> Vec<f32> {
            fn walk(s: &egui::Shape, out: &mut Vec<f32>) {
                match s {
                    egui::Shape::Mesh(m)
                        if m.texture_id != egui::TextureId::Managed(0) && m.vertices.len() == 4 =>
                    {
                        let min_x = m.vertices.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                        let max_x = m
                            .vertices
                            .iter()
                            .map(|v| v.pos.x)
                            .fold(f32::NEG_INFINITY, f32::max);
                        out.push(max_x - min_x);
                    }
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
        };

        // 1. PoE 2 Overview at 1360px: Currency Rates icons >= 33px and rate text aligns with `No snapshots yet` (<= 1.5px delta)
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Overview;
        let p2_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_poe2_overview(ui, &state);
                });
            },
        );
        let p2_peer_y = find_y_containing(&p2_out.shapes, "No snapshots yet")
            .expect("PoE 2 LAST SNAPSHOT Row 3 caption missing");
        let p2_rate_y = find_y_containing(&p2_out.shapes, "1,208")
            .expect("PoE 2 CURRENCY RATES rate label missing");
        assert!(
            (p2_peer_y - p2_rate_y).abs() <= 1.5,
            "PoE 2 Currency Rates price Y ({p2_rate_y:.1}) must align with peer KPI Row 3 Y ({p2_peer_y:.1})"
        );
        let p2_widths = collect_icon_widths(&p2_out.shapes);
        assert!(
            p2_widths.iter().filter(|&&w| w >= 33.0).count() >= 6,
            "Expected all 6 PoE 2 Currency Rates icons at 1360px to be >= 34px, got: {p2_widths:?}"
        );

        // 2. PoE 1 Overview at 1360px: Currency Rates icons >= 33px and rate text aligns with `valued stacks` Row 3 caption
        app.set_game_mode(GameMode::Poe1);
        app.active_tab = NavTab::Overview;
        let p1_out = ctx.run(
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
        let p1_peer_y = find_y_containing(&p1_out.shapes, "valued stacks")
            .expect("PoE 1 NET WORTH Row 3 caption missing");
        let first_p1_rate = state
            .config
            .currency_rate_pairs
            .first()
            .and_then(|p| state.prices.convert_currency(&p.base, &p.quote))
            .map(format_rate_value)
            .expect("PoE 1 test state must have currency rate");
        let p1_rate_y = find_y_containing(&p1_out.shapes, &first_p1_rate)
            .expect("PoE 1 CURRENCY RATES rate label missing");
        assert!(
            (p1_peer_y - p1_rate_y).abs() <= 1.5,
            "PoE 1 Currency Rates price Y ({p1_rate_y:.1}) must align with peer KPI Row 3 Y ({p1_peer_y:.1})"
        );
        let p1_widths = collect_icon_widths(&p1_out.shapes);
        assert!(
            p1_widths.iter().filter(|&&w| w >= 33.0).count() >= 6,
            "Expected all 6 PoE 1 Currency Rates icons at 1360px to be >= 34px, got: {p1_widths:?}"
        );
    }

    #[test]
    fn poe2_screenshot_consent_gate_review_apply_live_overview_and_snapshots_work() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Inventory;

        let mut state = app.handle.state.lock().clone();
        let sz = Vec2::new(1360.0, 860.0);

        let run_frame = |app: &mut PoeWealthApp, st: &TrackerState, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| match app.active_tab {
                        NavTab::Overview => app.render_poe2_overview(ui, st),
                        NavTab::Inventory => app.render_poe2_inventory(ui, st),
                        NavTab::Snapshots => app.render_poe2_snapshots(ui, st),
                        NavTab::Settings => app.render_poe2_settings(ui, st),
                        _ => {}
                    });
                },
            )
        };
        let click_at = |app: &mut PoeWealthApp, st: &TrackerState, pos: egui::Pos2| {
            let _ = run_frame(app, st, vec![egui::Event::PointerMoved(pos)]);
            let _ = run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
        };

        // 1. Partial consent phrase keeps Enable button disabled and emits zero commands
        app.poe2_ui.consent_input = "I agree".to_string();
        let f_partial = run_frame(&mut app, &state, Vec::new());
        let consent_texts = collect_texts(&f_partial.shapes);
        assert!(
            consent_texts.iter().any(|s| s == "EXPERIMENTAL FEATURE")
                && consent_texts.iter().any(|s| s == "dwea@poewealth.cc")
                && !consent_texts.iter().any(|s| s == "."),
            "Consent gate must show experimental disclaimer and email without stray period; saw: {consent_texts:?}"
        );
        // Hovering the feedback email must draw a compact underline hugging only the email text
        let email_pos = find_text_center(&f_partial.shapes, "dwea@poewealth.cc")
            .expect("dwea@poewealth.cc hyperlink must render");
        let f_hover_email = run_frame(&mut app, &state, vec![egui::Event::PointerMoved(email_pos)]);
        let poe2_lines: Vec<f32> = f_hover_email
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::epaint::Shape::LineSegment { points, stroke }
                    if stroke.color == POE2_ACCENT =>
                {
                    Some((points[1].x - points[0].x).abs())
                }
                _ => None,
            })
            .collect();
        assert!(
            poe2_lines.len() == 1 && poe2_lines[0] > 60.0 && poe2_lines[0] < 140.0,
            "Email hover underline must use PoE 2 accent and match only email width, got: {poe2_lines:?}"
        );
        let enable_pos = find_text_center(&f_partial.shapes, "Enable Screenshot Import")
            .expect("Enable Screenshot Import button must render");
        let _ = click_at(&mut app, &state, enable_pos);
        assert!(cmd_rx.try_recv().is_err());

        // 2. Exact consent phrase enables button and dispatches AcceptScreenshotConsent
        app.poe2_ui.consent_input = crate::config::SCREENSHOT_CONSENT_PHRASE.to_string();
        let f_exact = run_frame(&mut app, &state, Vec::new());
        let enable_pos2 = find_text_center(&f_exact.shapes, "Enable Screenshot Import")
            .expect("Enable Screenshot Import button must render");
        let _ = click_at(&mut app, &state, enable_pos2);
        match cmd_rx.try_recv().expect("AcceptScreenshotConsent expected") {
            TrackerCommand::AcceptScreenshotConsent(phrase) => {
                assert!(crate::config::screenshot_consent_matches(&phrase));
            }
            other => panic!("Unexpected command: {other:?}"),
        }

        // 2b. Consented state with 0 virtual tabs shows the creator form without a no-op `+ New` / `Close` toggle
        let now = Utc::now();
        state.screenshot_consent = Some(crate::config::ScreenshotConsent {
            schema_version: 1,
            accepted: true,
            statement: crate::config::SCREENSHOT_CONSENT_PHRASE.to_string(),
            accepted_at: now.to_rfc3339(),
            app_version: crate::app_info::APP_VERSION.to_string(),
            scope: "user_provided_screenshots_only_offline_local_processing".to_string(),
            screen_capture_allowed: false,
        });
        let f_zero_tabs = run_frame(&mut app, &state, Vec::new());
        let zero_tab_texts = collect_texts(&f_zero_tabs.shapes);
        assert!(
            zero_tab_texts.iter().any(|s| s == "NEW VIRTUAL TAB")
                && zero_tab_texts.iter().any(|s| s == "Create Tab")
                && !zero_tab_texts.iter().any(|s| s == "+ New")
                && !zero_tab_texts.iter().any(|s| s == "Close"),
            "Empty PoE 2 virtual tabs rail must keep creator open without a dead + New / Close button; saw: {zero_tab_texts:?}"
        );

        // 3. Consented state with virtual tab + pending screenshot review renders preview & dispatches ApplyPoe2ParsedTab
        state.poe2_tabs = std::sync::Arc::new(vec![crate::db::Poe2VirtualTab {
            id: "p2_curr".to_string(),
            league: "Standard".to_string(),
            name: "Currency".to_string(),
            tab_kind: "Currency".to_string(),
            sort_order: 0,
            included: true,
            last_scanned_at: None,
        }]);
        state.poe2_parse_seq = 1;
        state.poe2_pending_parse = Some(std::sync::Arc::new(
            crate::poe2_screenshot::ScreenshotParseResult {
                tab_id: "p2_curr".to_string(),
                tab_kind: "Currency".to_string(),
                sub_tab: String::new(),
                source_label: "currency_tab.png".to_string(),
                preview_rgba: [18, 20, 26, 255].repeat(64 * 64),
                preview_size: [64, 64],
                slots: vec![
                    crate::poe2_screenshot::ParsedScreenshotSlot {
                        name: "Divine Orb".to_string(),
                        category: "Currency".to_string(),
                        icon: String::new(),
                        quantity: 12,
                        unit_exalted: 1208.0,
                        match_confidence: 0.91,
                        qty_uncertain: false,
                        norm_rect: [0.1, 0.1, 0.25, 0.25],
                    },
                    crate::poe2_screenshot::ParsedScreenshotSlot {
                        name: "Exalted Orb".to_string(),
                        category: "Currency".to_string(),
                        icon: String::new(),
                        quantity: 350,
                        unit_exalted: 1.0,
                        match_confidence: 0.88,
                        qty_uncertain: false,
                        norm_rect: [0.3, 0.1, 0.45, 0.25],
                    },
                ],
                detected_slot_count: 2,
                template_count: 24,
                elapsed_ms: 42,
                quality_warning: None,
            },
        ));
        let f_review = run_frame(&mut app, &state, Vec::new());
        let review_texts = collect_texts(&f_review.shapes);
        assert!(
            review_texts.iter().any(|s| s == "VERIFY SCREENSHOT -> Currency")
                && review_texts.iter().any(|s| s == "Apply to Tab")
                && review_texts.iter().any(|s| s == "dwea@poewealth.cc"),
            "Pending screenshot parse must render verification panel and feedback email; saw: {review_texts:?}"
        );
        let apply_pos = find_text_center(&f_review.shapes, "Apply to Tab")
            .expect("Apply to Tab button must render");
        let _ = click_at(&mut app, &state, apply_pos);
        match cmd_rx.try_recv().expect("ApplyPoe2ParsedTab expected") {
            TrackerCommand::ApplyPoe2ParsedTab {
                tab_id,
                sub_tab,
                merge,
                items,
                take_snapshot,
            } => {
                assert_eq!(tab_id, "p2_curr");
                assert!(sub_tab.is_empty());
                assert!(!merge);
                assert_eq!(items.len(), 2);
                assert!(take_snapshot);
            }
            other => panic!("Unexpected command: {other:?}"),
        }

        // 4. Applied virtual items + snapshots power live PoE 2 Overview, Snapshots, and Settings consent revocation
        state.poe2_pending_parse = None;
        state.poe2_raw_items = std::sync::Arc::new(vec![
            crate::db::Poe2VirtualItem {
                id: 1,
                tab_id: "p2_curr".to_string(),
                league: "Standard".to_string(),
                sub_tab: String::new(),
                name: "Divine Orb".to_string(),
                category: "Currency".to_string(),
                quantity: 12,
                icon: String::new(),
                confidence: 0.91,
            },
            crate::db::Poe2VirtualItem {
                id: 2,
                tab_id: "p2_curr".to_string(),
                league: "Standard".to_string(),
                sub_tab: String::new(),
                name: "Exalted Orb".to_string(),
                category: "Currency".to_string(),
                quantity: 350,
                icon: String::new(),
                confidence: 0.88,
            },
        ]);
        state.poe2_snapshots = std::sync::Arc::new(vec![
            crate::db::Poe2Snapshot {
                id: 2,
                league: "Standard".to_string(),
                timestamp: now,
                total_exalted: 12.0 * 1208.0 + 350.0,
                divine_exalted: 1208.0,
                delta_exalted: 2.0 * 1208.0,
                item_count: 2,
                trigger_kind: "screenshot".to_string(),
                items: vec![crate::db::Poe2SnapshotItemEntry {
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 12,
                    unit_exalted: 1208.0,
                    icon: String::new(),
                }],
                flows: vec![crate::db::Poe2SnapshotItemFlow {
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    icon: String::new(),
                    qty_delta: 2,
                    unit_exalted: 1208.0,
                    value_delta_exalted: 2416.0,
                }],
            },
            crate::db::Poe2Snapshot {
                id: 1,
                league: "Standard".to_string(),
                timestamp: now - chrono::Duration::minutes(30),
                total_exalted: 10.0 * 1208.0 + 350.0,
                divine_exalted: 1208.0,
                delta_exalted: 0.0,
                item_count: 2,
                trigger_kind: "screenshot".to_string(),
                items: Vec::new(),
                flows: Vec::new(),
            },
        ]);
        state.recompute_poe2_valuation();

        app.active_tab = NavTab::Overview;
        let ov_texts = collect_texts(&run_frame(&mut app, &state, Vec::new()).shapes);
        assert!(
            ov_texts.iter().any(|s| s == "TOP HOLDINGS (2)")
                && ov_texts.iter().any(|s| s == "Divine Orb")
                && ov_texts.iter().any(|s| s == "+2.00 div"),
            "Live PoE 2 Overview must display valued holdings and snapshot delta; saw: {ov_texts:?}"
        );

        app.active_tab = NavTab::Snapshots;
        let sn_texts = collect_texts(&run_frame(&mut app, &state, Vec::new()).shapes);
        assert!(
            sn_texts.iter().any(|s| s == "Item Flow (1)")
                && sn_texts.iter().any(|s| s == "Divine Orb")
                && sn_texts.iter().any(|s| s == "+2"),
            "Live PoE 2 Snapshots must display Item Flow diff; saw: {sn_texts:?}"
        );

        app.active_tab = NavTab::Settings;
        let set_frame = run_frame(&mut app, &state, Vec::new());
        let rev_pos = find_text_center(&set_frame.shapes, "Revoke & Delete Consent")
            .expect("Revoke & Delete Consent button must render in PoE 2 Settings");
        let _ = click_at(&mut app, &state, rev_pos);
        assert!(matches!(
            cmd_rx.try_recv(),
            Ok(TrackerCommand::RevokeScreenshotConsent)
        ));
    }

    #[test]
    fn poe2_build_visibility_hides_api_surfaces_keeps_league_and_applies_poe2_theme() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let mut app = make_test_app();
        // Verify compile-time build configuration matches Cargo features
        let p2_vis = *app.visibility.for_mode(GameMode::Poe2);
        assert_eq!(p2_vis.tab_character.is_hidden, !cfg!(feature = "poe2-character-tab"));
        assert_eq!(p2_vis.settings_account_auth.is_hidden, !cfg!(feature = "poe2-account-auth"));
        assert_eq!(p2_vis.header_sync_stash_btn.is_hidden, !cfg!(feature = "poe2-header-sync"));
        assert!(!p2_vis.settings_league_selector.is_hidden);
        assert!(!p2_vis.tab_overview.is_hidden);
        assert!(!p2_vis.tab_stash.is_hidden);
        assert!(!p2_vis.tab_goals.is_hidden);
        assert!(!p2_vis.tab_snapshots.is_hidden);
        assert!(!p2_vis.tab_settings.is_hidden);

        let mut state = app.handle.state.lock().clone();
        state.config.poe2_league = "Dawn of the Hunt".to_string();
        state.poe2_available_leagues = vec!["Dawn of the Hunt".to_string(), "Standard".to_string()];
        app.draft_cfg = state.config.clone();

        // Start in PoE 1 on the Character tab, then switch to PoE 2
        app.active_tab = NavTab::Character;
        app.set_game_mode(GameMode::Poe2);
        if p2_vis.tab_character.is_hidden {
            assert_eq!(
                app.active_tab,
                NavTab::Overview,
                "Switching from PoE 1 Character tab to PoE 2 must fall back to Overview when Character tab is hidden"
            );
        }

        let sz = Vec2::new(1360.0, 860.0);
        let run_frame = |app: &mut PoeWealthApp| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    ..Default::default()
                },
                |ctx| {
                    app.render_top_panels(ctx, &state);
                    egui::CentralPanel::default().show(ctx, |ui| match app.active_tab {
                        NavTab::Overview => app.render_poe2_overview(ui, &state),
                        NavTab::Settings => app.render_poe2_settings(ui, &state),
                        _ => {}
                    });
                },
            )
        };

        // 1. Overview in PoE 2 uses PoE 2 copper selection theme on Divine / Exalted toggles
        app.active_tab = NavTab::Overview;
        let ov_out = run_frame(&mut app);
        let ov_texts = collect_texts(&ov_out.shapes);
        assert!(ov_texts.iter().any(|s| s == "Divine") && ov_texts.iter().any(|s| s == "Exalted"));
        assert_eq!(ctx.style().visuals.selection.stroke.color, POE2_ACCENT);
        assert_eq!(
            ctx.style().visuals.selection.bg_fill,
            ModeTheme::poe2().selection_bg
        );
        let has_poe2_sel_pill = ov_out.shapes.iter().any(|cs| match &cs.shape {
            egui::epaint::Shape::Rect(rs) => rs.fill == ModeTheme::poe2().selection_bg,
            _ => false,
        });
        let has_gold_sel_pill = ov_out.shapes.iter().any(|cs| match &cs.shape {
            egui::epaint::Shape::Rect(rs) => rs.fill == ACCENT_GOLD_DIM,
            _ => false,
        });
        assert!(
            has_poe2_sel_pill && !has_gold_sel_pill,
            "PoE 2 Overview Divine/Exalted toggle must use PoE 2 ember selection fill, never PoE 1 gold"
        );

        // 2. Default build hides Character tab, Sync Stash/Char, and Account Auth while keeping League
        if p2_vis.tab_character.is_hidden {
            assert!(!ov_texts.iter().any(|s| s == "Character"));
        }
        if p2_vis.header_sync_stash_btn.is_hidden {
            assert!(!ov_texts.iter().any(|s| s == "Sync Stash"));
            assert!(!ov_texts.iter().any(|s| s == "Sync Char"));
            assert!(ov_texts.iter().any(|s| s == "Update Prices"));
        }

        app.active_tab = NavTab::Settings;
        let set_out = run_frame(&mut app);
        let set_texts = collect_texts(&set_out.shapes);
        assert!(set_texts.iter().any(|s| s == "League"));
        assert!(set_texts.iter().any(|s| s == "Dawn of the Hunt"));
        assert!(set_texts.iter().any(|s| s == "Refresh Leagues"));
        if p2_vis.settings_account_auth.is_hidden {
            assert!(set_texts.iter().any(|s| s == "LEAGUE & ENVIRONMENT"));
            assert!(!set_texts.iter().any(|s| s == "ACCOUNT & AUTHENTICATION"));
            assert!(!set_texts.iter().any(|s| s == "Sign in with Path of Exile"));
            assert!(!set_texts.iter().any(|s| s == "Load Characters"));
        }

        // 3. Switching back to PoE 1 restores Character tab and gold selection theme
        app.set_game_mode(GameMode::Poe1);
        app.active_tab = NavTab::Overview;
        let p1_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                app.render_top_panels(ctx, &state);
            },
        );
        let p1_texts = collect_texts(&p1_out.shapes);
        assert!(p1_texts.iter().any(|s| s == "Character"));
        assert_eq!(ctx.style().visuals.selection.stroke.color, ACCENT_GOLD);
        assert_eq!(ctx.style().visuals.selection.bg_fill, ACCENT_GOLD_DIM);
    }

    #[test]
    fn poe2_virtual_tab_card_click_selects_and_filters_tab_and_quality_warning_blocks_apply() {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);

        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = make_test_app();
        app.handle.cmd_tx = cmd_tx;
        app.set_game_mode(GameMode::Poe2);
        app.active_tab = NavTab::Inventory;

        let mut state = app.handle.state.lock().clone();
        state.screenshot_consent = Some(crate::config::ScreenshotConsent {
            schema_version: 1,
            accepted: true,
            statement: crate::config::SCREENSHOT_CONSENT_PHRASE.to_string(),
            accepted_at: Utc::now().to_rfc3339(),
            app_version: crate::app_info::APP_VERSION.to_string(),
            scope: "user_provided_screenshots_only_offline_local_processing".to_string(),
            screen_capture_allowed: false,
        });
        state.poe2_tabs = std::sync::Arc::new(vec![
            crate::db::Poe2VirtualTab {
                id: "p2_curr".to_string(),
                league: "Standard".to_string(),
                name: "Currency".to_string(),
                tab_kind: "Currency".to_string(),
                sort_order: 0,
                included: true,
                last_scanned_at: None,
            },
            crate::db::Poe2VirtualTab {
                id: "p2_sock".to_string(),
                league: "Standard".to_string(),
                name: "Augment".to_string(),
                tab_kind: "Augment".to_string(),
                sort_order: 1,
                included: true,
                last_scanned_at: None,
            },
            crate::db::Poe2VirtualTab {
                id: "p2_deli".to_string(),
                league: "Standard".to_string(),
                name: "Delirium".to_string(),
                tab_kind: "Delirium".to_string(),
                sort_order: 2,
                included: true,
                last_scanned_at: None,
            },
        ]);
        state.poe2_raw_items = std::sync::Arc::new(vec![
            crate::db::Poe2VirtualItem {
                id: 1,
                tab_id: "p2_curr".to_string(),
                league: "Standard".to_string(),
                sub_tab: String::new(),
                name: "Divine Orb".to_string(),
                category: "Currency".to_string(),
                quantity: 5,
                icon: String::new(),
                confidence: 0.99,
            },
            crate::db::Poe2VirtualItem {
                id: 2,
                tab_id: "p2_sock".to_string(),
                league: "Standard".to_string(),
                sub_tab: "Runes".to_string(),
                name: "Greater Body Rune".to_string(),
                category: "Rune".to_string(),
                quantity: 57,
                icon: String::new(),
                confidence: 0.92,
            },
        ]);
        state.recompute_poe2_valuation();

        let sz = Vec2::new(1360.0, 860.0);
        let run_frame = |app: &mut PoeWealthApp, st: &TrackerState, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                    events,
                    ..Default::default()
                },
                |c| {
                    egui::CentralPanel::default().show(c, |ui| {
                        app.render_poe2_inventory(ui, st);
                    });
                },
            )
        };
        let click_at = |app: &mut PoeWealthApp, st: &TrackerState, pos: egui::Pos2| {
            let _ = run_frame(
                app,
                st,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let _ = run_frame(
                app,
                st,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            run_frame(app, st, Vec::new())
        };

        // 1. Default view filters to the first selected tab ("Currency")
        let f1 = run_frame(&mut app, &state, Vec::new());
        let t1 = collect_texts(&f1.shapes);
        assert_eq!(app.poe2_ui.selected_tab_id.as_deref(), Some("p2_curr"));
        assert!(t1.iter().any(|s| s == "Divine Orb"));
        assert!(
            !t1.iter().any(|s| s == "Greater Body Rune"),
            "Selected Tab filter must show only Currency items initially; saw: {t1:?}"
        );
        assert!(
            t1.iter().any(|s| s == "Tab Type Selection"),
            "PoE 2 Stash toolbar must clearly label Tab Type Selection; saw: {t1:?}"
        );

        // 1b. Geometric alignment verification:
        // - All 3 virtual tab cards share the exact same left/right bounds and match `+ New` right edge
        // - Row 1 controls share one vertical centerline; Row 2 controls share one vertical centerline
        let mut tab_card_rects: Vec<egui::Rect> = f1
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::epaint::Shape::Rect(rs)
                    if rs.rect.width() > 180.0
                        && rs.rect.width() < 260.0
                        && rs.rect.height() > 40.0
                        && rs.rect.height() < 75.0
                        && (rs.fill == Color32::from_rgb(31, 24, 21) || rs.fill == BG_CARD_ALT) =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .collect();
        tab_card_rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
        assert_eq!(
            tab_card_rects.len(),
            3,
            "Expected 3 virtual tab card rects, got {tab_card_rects:?}"
        );
        for r in &tab_card_rects[1..] {
            assert!(
                (r.left() - tab_card_rects[0].left()).abs() < 0.5
                    && (r.right() - tab_card_rects[0].right()).abs() < 0.5,
                "All virtual tab cards must share identical left/right edges; got {tab_card_rects:?}"
            );
        }
        let plus_new_rect = f1
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                egui::epaint::Shape::Rect(rs)
                    if rs.stroke.color == POE2_ACCENT_DIM
                        && rs.rect.width() > 45.0
                        && rs.rect.width() < 70.0
                        && rs.rect.left() < 280.0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .next()
            .expect("+ New button rect must render");
        assert!(
            (plus_new_rect.right() - tab_card_rects[0].right()).abs() < 1.0,
            "+ New button right edge ({}) must align with virtual tab cards right edge ({})",
            plus_new_rect.right(),
            tab_card_rects[0].right()
        );

        let row1_labels = [
            "Tab Type Selection",
            "Capture Area",
            "Import Screenshot",
            "Paste (Ctrl+V)",
            "+ Add Item",
            "Take Snapshot",
        ];
        let row1_ys: Vec<(&str, f32)> = row1_labels
            .iter()
            .map(|&l| (l, find_text_layout_center(&f1.shapes, l).expect(l).y))
            .collect();
        let row1_ref = row1_ys[0].1;
        for (lbl, y) in &row1_ys {
            assert!(
                (*y - row1_ref).abs() <= 0.5,
                "Toolbar Row 1 control '{lbl}' misaligned vertically: y={y} vs ref={row1_ref} ({row1_ys:?})"
            );
        }

        let row2_labels = ["Category: All", "Selected Tab", "All Tabs", "Divine", "Exalted"];
        let row2_ys: Vec<(&str, f32)> = row2_labels
            .iter()
            .map(|&l| (l, find_text_layout_center(&f1.shapes, l).expect(l).y))
            .collect();
        let row2_ref = row2_ys[0].1;
        for (lbl, y) in &row2_ys {
            assert!(
                (*y - row2_ref).abs() <= 0.5,
                "Toolbar Row 2 control '{lbl}' misaligned vertically: y={y} vs ref={row2_ref} ({row2_ys:?})"
            );
        }

        // 2. Clicking the second virtual tab's metadata row selects Augment and filters items
        let sock_meta = "Augment  ·  1 items  ·  Not scanned";
        let sock_pos = find_text_center(&f1.shapes, sock_meta)
            .expect("Augment virtual tab metadata row must render");
        let f2 = click_at(&mut app, &state, sock_pos);
        let t2 = collect_texts(&f2.shapes);
        assert_eq!(app.poe2_ui.selected_tab_id.as_deref(), Some("p2_sock"));
        assert!(t2.iter().any(|s| s == "Greater Body Rune"));
        assert!(
            t2.iter().any(|s| s == "Runes (1)")
                && t2.iter().any(|s| s == "Kalguuran Runes")
                && t2.iter().any(|s| s == "Soul Cores")
                && t2.iter().any(|s| s == "Idols")
                && t2.iter().any(|s| s == "Ancient Augments"),
            "Selecting Augment tab must render all 5 Augment sub-tab pills; saw: {t2:?}"
        );
        assert!(
            !t2.iter().any(|s| s == "Divine Orb"),
            "Clicking Augment card must show only Augment items; saw: {t2:?}"
        );

        // 3. Clicking the virtual tabs rail "All" button (next to "+ New") checks any unchecked
        // tabs and displays all tabs together, aligned on the exact same row as "+ New"
        state.poe2_tabs = std::sync::Arc::new({
            let mut tabs = (*state.poe2_tabs).clone();
            tabs[2].included = false;
            tabs
        });
        let f2b = run_frame(&mut app, &state, Vec::new());
        let all_rail_pos = find_text_layout_center(&f2b.shapes, "All")
            .expect("Virtual tabs All button must render");
        let new_rail_pos = find_text_layout_center(&f2b.shapes, "+ New")
            .expect("+ New button must render");
        assert!(
            (all_rail_pos.y - new_rail_pos.y).abs() <= 0.5 && all_rail_pos.x < new_rail_pos.x,
            "All button must sit immediately left of + New on the same centerline: all={all_rail_pos:?}, new={new_rail_pos:?}"
        );
        let f3 = click_at(&mut app, &state, all_rail_pos);
        match cmd_rx
            .try_recv()
            .expect("All button must dispatch TogglePoe2TabIncluded for unchecked tab")
        {
            TrackerCommand::TogglePoe2TabIncluded { tab_id, included } => {
                assert_eq!(tab_id, "p2_deli");
                assert!(included);
            }
            other => panic!("Unexpected command: {other:?}"),
        }
        let t3 = collect_texts(&f3.shapes);
        assert!(t3.iter().any(|s| s == "Divine Orb") && t3.iter().any(|s| s == "Greater Body Rune"));
        let sel_cards_after_all = f3
            .shapes
            .iter()
            .filter(|cs| match &cs.shape {
                egui::epaint::Shape::Rect(rs) => rs.fill == Color32::from_rgb(31, 24, 21),
                _ => false,
            })
            .count();
        assert_eq!(
            sel_cards_after_all, 0,
            "Pressing All must clear single-tab highlight from every individual virtual tab card"
        );

        // 4. Quality-rejected screenshot shows warning banner and disables Apply to Tab
        state.poe2_parse_seq = 2;
        state.poe2_pending_parse = Some(std::sync::Arc::new(
            crate::poe2_screenshot::ScreenshotParseResult {
                tab_id: "p2_sock".to_string(),
                tab_kind: "Augment".to_string(),
                sub_tab: "Runes".to_string(),
                source_label: "wrong.png".to_string(),
                preview_rgba: [18, 20, 26, 255].repeat(64 * 64),
                preview_size: [64, 64],
                slots: Vec::new(),
                detected_slot_count: 12,
                template_count: 40,
                elapsed_ms: 19,
                quality_warning: Some(
                    "The screenshot was imported, but scan quality did not meet the verification standard."
                        .to_string(),
                ),
            },
        ));
        let f4 = run_frame(&mut app, &state, Vec::new());
        let t4 = collect_texts(&f4.shapes);
        assert!(
            t4.iter()
                .any(|s| s == "SCAN QUALITY CHECK FAILED · ITEMS REJECTED")
                && t4
                    .iter()
                    .any(|s| s.contains("verification standard")),
            "Rejected scan must render quality warning card; saw: {t4:?}"
        );
        let apply_pos =
            find_text_center(&f4.shapes, "Apply to Tab").expect("Apply to Tab button must render");
        let _ = click_at(&mut app, &state, apply_pos);
        assert!(
            cmd_rx.try_recv().is_err(),
            "Apply to Tab must stay disabled when a rejected scan has 0 review rows"
        );

        // 5. Clicking Capture Area before screen_capture_allowed is granted opens the explicit
        // permission prompt; confirming dispatches SetPoe2ScreenCaptureConsent(true).
        state.poe2_pending_parse = None;
        let f5 = run_frame(&mut app, &state, Vec::new());
        let cap_pos = find_text_layout_center(&f5.shapes, "Capture Area")
            .expect("Capture Area button must render");
        let f5_prompt = click_at(&mut app, &state, cap_pos);
        let t5 = collect_texts(&f5_prompt.shapes);
        assert!(
            t5.iter()
                .any(|s| s == "ALLOW INTERACTIVE SCREEN AREA CAPTURE?")
                && t5.iter().any(|s| s == "Allow & Capture Area"),
            "Capture Area must prompt for explicit permission before first capture; saw: {t5:?}"
        );
        assert!(
            cmd_rx.try_recv().is_err(),
            "Opening Capture Area permission prompt must not dispatch capture consent yet"
        );
        let allow_pos = find_text_layout_center(&f5_prompt.shapes, "Allow & Capture Area")
            .expect("Allow & Capture Area button must render");
        let _ = click_at(&mut app, &state, allow_pos);
        match cmd_rx
            .try_recv()
            .expect("Confirming prompt must dispatch SetPoe2ScreenCaptureConsent(true)")
        {
            TrackerCommand::SetPoe2ScreenCaptureConsent(allowed) => assert!(allowed),
            other => panic!("Unexpected command: {other:?}"),
        }

        // 6. Augment sub-tab pills filter independently and Review panel dispatches sub_tab + merge flag
        state.poe2_raw_items = std::sync::Arc::new(vec![
            crate::db::Poe2VirtualItem {
                id: 1,
                tab_id: "p2_curr".to_string(),
                league: "Standard".to_string(),
                sub_tab: String::new(),
                name: "Divine Orb".to_string(),
                category: "Currency".to_string(),
                quantity: 5,
                icon: String::new(),
                confidence: 0.99,
            },
            crate::db::Poe2VirtualItem {
                id: 2,
                tab_id: "p2_sock".to_string(),
                league: "Standard".to_string(),
                sub_tab: "Runes".to_string(),
                name: "Greater Body Rune".to_string(),
                category: "Rune".to_string(),
                quantity: 57,
                icon: String::new(),
                confidence: 0.92,
            },
            crate::db::Poe2VirtualItem {
                id: 3,
                tab_id: "p2_sock".to_string(),
                league: "Standard".to_string(),
                sub_tab: "Soul Cores".to_string(),
                name: "Soul Core of Azcapa".to_string(),
                category: "Soul Core".to_string(),
                quantity: 4,
                icon: String::new(),
                confidence: 0.94,
            },
        ]);
        state.recompute_poe2_valuation();
        app.poe2_ui.selected_tab_id = Some("p2_sock".to_string());
        app.poe2_ui.filter_to_selected_tab = true;
        app.poe2_ui.selected_augment_sub_tab.clear();
        let f6_all = run_frame(&mut app, &state, Vec::new());
        let sc_pill_pos = find_text_layout_center(&f6_all.shapes, "Soul Cores (1)")
            .expect("Soul Cores (1) sub-tab pill must render");
        let f6_sc = click_at(&mut app, &state, sc_pill_pos);
        let t6_sc = collect_texts(&f6_sc.shapes);
        assert_eq!(app.poe2_ui.selected_augment_sub_tab, "Soul Cores");
        assert!(t6_sc.iter().any(|s| s == "Soul Core of Azcapa"));
        assert!(
            !t6_sc.iter().any(|s| s == "Greater Body Rune"),
            "Selecting Soul Cores sub-tab must hide Runes items; saw: {t6_sc:?}"
        );

        state.poe2_parse_seq = 3;
        state.poe2_pending_parse = Some(std::sync::Arc::new(
            crate::poe2_screenshot::ScreenshotParseResult {
                tab_id: "p2_sock".to_string(),
                tab_kind: "Augment".to_string(),
                sub_tab: "Soul Cores".to_string(),
                source_label: "soul_cores.png".to_string(),
                preview_rgba: [18, 20, 26, 255].repeat(64 * 64),
                preview_size: [64, 64],
                slots: vec![crate::poe2_screenshot::ParsedScreenshotSlot {
                    name: "Soul Core of Atmohua".to_string(),
                    category: "Soul Core".to_string(),
                    icon: String::new(),
                    quantity: 3,
                    unit_exalted: 12.0,
                    match_confidence: 0.93,
                    qty_uncertain: false,
                    norm_rect: [0.1, 0.1, 0.25, 0.25],
                }],
                detected_slot_count: 1,
                template_count: 52,
                elapsed_ms: 15,
                quality_warning: None,
            },
        ));
        let f7 = run_frame(&mut app, &state, Vec::new());
        let t7 = collect_texts(&f7.shapes);
        assert!(
            t7.iter().any(|s| s == "VERIFY SCREENSHOT -> Augment · Soul Cores"),
            "Augment review header must display target sub-tab; saw: {t7:?}"
        );
        let merge_cb_pos = find_text_layout_center(&f7.shapes, "Update / merge")
            .expect("Update / merge checkbox must render in review bar");
        let f7_merged = click_at(&mut app, &state, merge_cb_pos);
        assert!(app.poe2_ui.review_merge_mode);
        let apply_pos = find_text_center(&f7_merged.shapes, "Apply to Tab")
            .expect("Apply to Tab button must render");
        let _ = click_at(&mut app, &state, apply_pos);
        match cmd_rx
            .try_recv()
            .expect("Apply to Tab must dispatch ApplyPoe2ParsedTab")
        {
            TrackerCommand::ApplyPoe2ParsedTab {
                tab_id,
                sub_tab,
                merge,
                items,
                ..
            } => {
                assert_eq!(tab_id, "p2_sock");
                assert_eq!(sub_tab, "Soul Cores");
                assert!(merge);
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].sub_tab, "Soul Cores");
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }
}
