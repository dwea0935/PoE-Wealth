use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Poe2CurrencyUnit {
    #[default]
    Divine,
    Exalted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Poe2ChartWindow {
    H1,
    H24,
    D7,
    #[default]
    All,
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
    "Skill & Spirit Gems",
    "Waystones & Tablets",
    "Runes & Soul Cores",
    "Charms",
    "Uniques",
    "Jewels",
    "Gear",
];

pub(super) const POE2_DRAFT_LEAGUES: &[&str] = &[
    "Standard",
    "PoE 2 1.0 League",
    "Hardcore",
    "Solo Self-Found",
    "Hardcore SSF",
];

#[derive(Debug, Clone)]
pub(super) struct Poe2UiState {
    pub league: String,
    pub overview_unit: Poe2CurrencyUnit,
    pub chart_window: Poe2ChartWindow,
    pub stash_unit: Poe2CurrencyUnit,
    pub stash_search: String,
    pub stash_category: String,
    pub goal_search: String,
    pub goal_unit: Poe2CurrencyUnit,
    pub snapshot_diff_tab: SnapshotDiffTab,
    pub price_changes_show_filtered: bool,
    pub gear_upgrades_all_history: bool,
    pub weapon_set_two: bool,
    pub char_tab: Poe2CharEstimatesTab,
    pub draft_account: String,
    pub draft_client_log: String,
    pub draft_min_exalted: String,
    pub draft_auto_snapshot_mins: u32,
    pub draft_auto_price_mins: u32,
    pub draft_include_gear: bool,
    pub rate_pairs: Vec<CurrencyRatePair>,
}

impl Default for Poe2UiState {
    fn default() -> Self {
        Self {
            league: "Standard".to_string(),
            overview_unit: Poe2CurrencyUnit::Divine,
            chart_window: Poe2ChartWindow::All,
            stash_unit: Poe2CurrencyUnit::Exalted,
            stash_search: String::new(),
            stash_category: "All".to_string(),
            goal_search: String::new(),
            goal_unit: Poe2CurrencyUnit::Divine,
            snapshot_diff_tab: SnapshotDiffTab::ItemFlow,
            price_changes_show_filtered: false,
            gear_upgrades_all_history: false,
            weapon_set_two: false,
            char_tab: Poe2CharEstimatesTab::Gear,
            draft_account: String::new(),
            draft_client_log: String::new(),
            draft_min_exalted: "1".to_string(),
            draft_auto_snapshot_mins: 30,
            draft_auto_price_mins: 5,
            draft_include_gear: false,
            rate_pairs: vec![
                CurrencyRatePair {
                    base: "Divine Orb".to_string(),
                    quote: "Exalted Orb".to_string(),
                },
                CurrencyRatePair {
                    base: "Chaos Orb".to_string(),
                    quote: "Exalted Orb".to_string(),
                },
                CurrencyRatePair {
                    base: "Mirror of Kalandra".to_string(),
                    quote: "Divine Orb".to_string(),
                },
            ],
        }
    }
}

fn poe2_pill_button(ui: &mut egui::Ui, label: &str, active: bool, height: f32) -> bool {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(if active {
                PoeWealthApp::font_semibold(10.5)
            } else {
                FontId::proportional(10.5)
            })
            .color(if active { POE2_ACCENT } else { TEXT_SECONDARY }),
    )
    .fill(if active { POE2_ACCENT_FILL } else { BG_CARD_ALT })
    .stroke(Stroke::new(
        1.0_f32,
        if active { POE2_ACCENT_DIM } else { BORDER_SUBTLE },
    ))
    .corner_radius(CornerRadius::same(3))
    .min_size(Vec2::new(0.0, height));
    ui.add(btn).clicked()
}

fn poe2_disabled_button(ui: &mut egui::Ui, label: &str, height: f32, tip: &str) {
    let btn = egui::Button::new(
        RichText::new(label)
            .font(FontId::proportional(11.0))
            .color(TEXT_MUTED),
    )
    .fill(BG_CARD_ALT)
    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
    .corner_radius(CornerRadius::same(4))
    .min_size(Vec2::new(0.0, height));
    ui.add_enabled(false, btn).on_disabled_hover_text(tip);
}

fn poe2_status_chip(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(POE2_ACCENT_FILL)
        .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .font(PoeWealthApp::font_semibold(9.5))
                    .color(POE2_ACCENT),
            );
        });
}

fn render_poe2_kpi_card(
    ui: &mut egui::Ui,
    width: f32,
    eyebrow: &str,
    header_right: Option<&str>,
    value: &str,
    value_color: Color32,
    sub: &str,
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
                        ui.label(
                            RichText::new(hr)
                                .font(FontId::proportional(10.0))
                                .color(POE2_ACCENT),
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
                ui.add(
                    egui::Label::new(
                        RichText::new(sub)
                            .font(FontId::proportional(11.0))
                            .color(TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            },
        );
    });
}

fn render_poe2_ready_block(ui: &mut egui::Ui, title: &str, body: &str) {
    ui.add_space(10.0);
    egui::Frame::new()
        .fill(BG_CARD_ALT)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .font(PoeWealthApp::font_semibold(11.5))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    poe2_status_chip(ui, "API PENDING");
                });
            });
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(body)
                        .font(FontId::proportional(11.5))
                        .color(TEXT_SECONDARY),
                )
                .wrap(),
            );
        });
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

    // Centered Passive Jewels row beneath the Flask & Charm tray (3 preview sockets)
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
    pub(super) fn render_poe2_overview(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(400.0);
        let gap = 14.0_f32;
        let card_w = ((avail_w - gap * 3.0) * 0.25).floor().max(150.0);

        // 1. Top 4-Card KPI Row
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            render_poe2_kpi_card(
                ui,
                card_w,
                "NET WORTH",
                Some("PoE 2"),
                match self.poe2_ui.overview_unit {
                    Poe2CurrencyUnit::Divine => "0.00 div",
                    Poe2CurrencyUnit::Exalted => "0 ex",
                },
                TEXT_PRIMARY,
                "0 Exalted · Awaiting PoE 2 stash sync",
            );
            render_poe2_kpi_card(
                ui,
                card_w,
                "LAST SNAPSHOT",
                Some("Not synced"),
                "0 ex",
                TEXT_MUTED,
                "No PoE 2 snapshots recorded yet",
            );
            render_poe2_kpi_card(
                ui,
                card_w,
                "TRACKED ITEMS",
                Some(&self.poe2_ui.league),
                "0",
                TEXT_PRIMARY,
                "0 PoE 2 stash tabs selected",
            );
            render_poe2_kpi_card(
                ui,
                card_w,
                "ACTIVE GOAL",
                None,
                "None",
                TEXT_MUTED,
                "Add a PoE 2 item target in Goals",
            );
        });

        ui.add_space(14.0);

        // 2. Middle Row: Net Worth History Chart (left) + PoE 2 Currency Rates (right)
        let rem_h = (avail_h - 104.0 - 28.0).max(320.0);
        let mid_h = (rem_h * 0.56).floor().clamp(210.0, 340.0);
        let bot_h = (rem_h - mid_h - 14.0).max(160.0);
        let rates_w = (avail_w * 0.31).clamp(280.0, 390.0).floor();
        let chart_w = (avail_w - rates_w - gap).max(320.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            column_card(ui, chart_w, mid_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("NET WORTH HISTORY")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if poe2_pill_button(
                            ui,
                            "Exalted",
                            self.poe2_ui.overview_unit == Poe2CurrencyUnit::Exalted,
                            20.0,
                        ) {
                            self.poe2_ui.overview_unit = Poe2CurrencyUnit::Exalted;
                        }
                        if poe2_pill_button(
                            ui,
                            "Divine",
                            self.poe2_ui.overview_unit == Poe2CurrencyUnit::Divine,
                            20.0,
                        ) {
                            self.poe2_ui.overview_unit = Poe2CurrencyUnit::Divine;
                        }
                        ui.add_space(6.0);
                        for (win, lbl) in [
                            (Poe2ChartWindow::All, "All"),
                            (Poe2ChartWindow::D7, "7d"),
                            (Poe2ChartWindow::H24, "24h"),
                            (Poe2ChartWindow::H1, "1h"),
                        ] {
                            if poe2_pill_button(ui, lbl, self.poe2_ui.chart_window == win, 20.0) {
                                self.poe2_ui.chart_window = win;
                            }
                        }
                    });
                });
                ui.add_space(10.0);

                let plot_h = (mid_h - 68.0).max(120.0);
                let plot_w = ui.available_width();
                let (plot_rect, _) =
                    ui.allocate_exact_size(Vec2::new(plot_w, plot_h), egui::Sense::hover());
                let p = ui.painter_at(plot_rect);
                p.rect_filled(plot_rect, CornerRadius::same(4), BG_INPUT);
                p.rect_stroke(
                    plot_rect,
                    CornerRadius::same(4),
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                    egui::StrokeKind::Inside,
                );
                for row in 1..4 {
                    let y = plot_rect.top() + plot_rect.height() * (row as f32 / 4.0);
                    p.line_segment(
                        [
                            egui::pos2(plot_rect.left() + 12.0, y),
                            egui::pos2(plot_rect.right() - 12.0, y),
                        ],
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(56, 65, 84, 55)),
                    );
                }
                let unit_lbl = match self.poe2_ui.overview_unit {
                    Poe2CurrencyUnit::Divine => "Divine Orbs",
                    Poe2CurrencyUnit::Exalted => "Exalted Orbs",
                };
                p.text(
                    egui::pos2(plot_rect.center().x, plot_rect.center().y - 9.0),
                    egui::Align2::CENTER_CENTER,
                    format!("PoE 2 Net Worth Chart ({unit_lbl})"),
                    Self::font_semibold(12.0),
                    TEXT_SECONDARY,
                );
                p.text(
                    egui::pos2(plot_rect.center().x, plot_rect.center().y + 11.0),
                    egui::Align2::CENTER_CENTER,
                    "Take snapshots once PoE 2 API adapters are wired to plot live wealth history.",
                    FontId::proportional(11.0),
                    TEXT_MUTED,
                );
            });

            column_card(ui, rates_w, mid_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("CURRENCY RATES")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        poe2_status_chip(ui, "EXALTED BASE");
                    });
                });
                ui.add_space(10.0);
                for pair in &self.poe2_ui.rate_pairs {
                    egui::Frame::new()
                        .fill(BG_CARD_ALT)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("1 {}", pair.base))
                                        .font(Self::font_semibold(11.5))
                                        .color(TEXT_PRIMARY),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!("-- {}", pair.quote))
                                                .font(Self::font_mono(11.0))
                                                .color(POE2_ACCENT),
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "PoE 2 currency exchange rates will populate here automatically once the PoE 2 economy feed is connected.",
                        )
                        .font(FontId::proportional(10.5))
                        .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            });
        });

        ui.add_space(14.0);

        // 3. Bottom Row: Top Movers + Recent Snapshots
        let half_w = ((avail_w - gap) * 0.5).floor().max(260.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            column_card(ui, half_w, bot_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("TOP MOVERS (HELD ITEMS)")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Exalted / Divine")
                                .font(Self::font_mono(10.0))
                                .color(TEXT_MUTED),
                        );
                    });
                });
                render_poe2_ready_block(
                    ui,
                    "Market price shifts ready",
                    "Tracks held PoE 2 currency, Waystone, Soul Core, and Unique repricing between snapshots with spike protection.",
                );
            });

            column_card(ui, half_w, bot_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("RECENT SNAPSHOTS")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("0.00 div/hr · 0 ex/hr")
                                .font(Self::font_mono(10.0))
                                .color(POE2_ACCENT),
                        );
                    });
                });
                render_poe2_ready_block(
                    ui,
                    "PoE 2 session ledger ready",
                    "Recent PoE 2 snapshots and hourly Exalted/Divine farming rates will appear here once synced.",
                );
            });
        });
    }

    pub(super) fn render_poe2_inventory(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(380.0);
        let gap = 14.0_f32;
        let rail_w = 232.0_f32;
        let main_w = (avail_w - rail_w - gap).max(360.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left Card: PoE 2 Stash Tabs selector rail
            column_card(ui, rail_w, avail_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("STASH TABS")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("0 selected")
                                .font(Self::font_mono(10.0))
                                .color(POE2_ACCENT),
                        );
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    poe2_disabled_button(ui, "Select All", 22.0, "PoE 2 stash API pending");
                    poe2_disabled_button(ui, "Clear", 22.0, "PoE 2 stash API pending");
                });
                ui.add_space(8.0);
                render_poe2_ready_block(
                    ui,
                    "No PoE 2 tabs loaded",
                    "Currency, Delirium, Gem, Waystone, Unique, and Quad tabs for Path of Exile 2 will list here once connected.",
                );
            });

            // Right Card: PoE 2 Stash Valuation table shell
            column_card(ui, main_w, avail_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("STASH VALUATION")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(8.0);
                    poe2_status_chip(ui, "POE 2");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if poe2_pill_button(
                            ui,
                            "Divine",
                            self.poe2_ui.stash_unit == Poe2CurrencyUnit::Divine,
                            22.0,
                        ) {
                            self.poe2_ui.stash_unit = Poe2CurrencyUnit::Divine;
                        }
                        if poe2_pill_button(
                            ui,
                            "Exalted",
                            self.poe2_ui.stash_unit == Poe2CurrencyUnit::Exalted,
                            22.0,
                        ) {
                            self.poe2_ui.stash_unit = Poe2CurrencyUnit::Exalted;
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("0 items · 0 ex")
                                .font(Self::font_mono(10.5))
                                .color(TEXT_SECONDARY),
                        );
                    });
                });

                ui.add_space(10.0);
                let search_w = (ui.available_width()).min(360.0);
                render_search_input_with_actions(
                    ui,
                    "poe2_stash_filter_input",
                    &mut self.poe2_ui.stash_search,
                    "Filter PoE 2 item...",
                    search_w,
                    26.0,
                );

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    for &cat in POE2_STASH_CATEGORIES {
                        if poe2_pill_button(ui, cat, self.poe2_ui.stash_category == cat, 22.0) {
                            self.poe2_ui.stash_category = cat.to_string();
                        }
                    }
                });

                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let unit_col = match self.poe2_ui.stash_unit {
                            Poe2CurrencyUnit::Exalted => "Unit (Ex)",
                            Poe2CurrencyUnit::Divine => "Unit (Div)",
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Item")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 24.0;
                                    ui.label(
                                        RichText::new("Total")
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new(unit_col)
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new("Qty")
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new("Category")
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.label(
                                        RichText::new("Tab")
                                            .font(Self::font_semibold(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                },
                            );
                        });
                    });

                render_poe2_ready_block(
                    ui,
                    "PoE 2 Stash Valuation ready",
                    "Category filters (Currency, Skill & Spirit Gems, Waystones & Tablets, Runes & Soul Cores, Charms) and Exalted/Divine valuation columns are ready for the PoE 2 Stash API adapter.",
                );
            });
        });
    }

    pub(super) fn render_poe2_goals(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(380.0);
        let gap = 14.0_f32;
        let left_w = (avail_w * 0.32).clamp(300.0, 390.0).floor();
        let right_w = (avail_w - left_w - gap).max(360.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left Card: Tracked PoE 2 Goals
            column_card(ui, left_w, avail_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("TRACKED GOALS")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("0 targets")
                                .font(Self::font_mono(10.0))
                                .color(POE2_ACCENT),
                        );
                    });
                });
                ui.add_space(10.0);
                let input_w = (ui.available_width() - 62.0).max(160.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    render_search_input_with_actions(
                        ui,
                        "poe2_goal_search_input",
                        &mut self.poe2_ui.goal_search,
                        "Search a PoE 2 item...",
                        input_w,
                        26.0,
                    );
                    poe2_disabled_button(ui, "Add", 26.0, "PoE 2 item catalog API pending");
                });
                render_poe2_ready_block(
                    ui,
                    "PoE 2 Item Goals ready",
                    "Search and pin chase items (Astramentis, Ingenuity, Temporalis, Dream Fragments, Mirror of Kalandra) once the PoE 2 economy catalog is connected.",
                );
            });

            // Right Card: Goal Detail & Farming ETA
            column_card(ui, right_w, avail_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("GOAL DETAIL & FARMING ETA")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if poe2_pill_button(
                            ui,
                            "Exalted",
                            self.poe2_ui.goal_unit == Poe2CurrencyUnit::Exalted,
                            20.0,
                        ) {
                            self.poe2_ui.goal_unit = Poe2CurrencyUnit::Exalted;
                        }
                        if poe2_pill_button(
                            ui,
                            "Divine",
                            self.poe2_ui.goal_unit == Poe2CurrencyUnit::Divine,
                            20.0,
                        ) {
                            self.poe2_ui.goal_unit = Poe2CurrencyUnit::Divine;
                        }
                    });
                });
                ui.add_space(10.0);

                // Progress bar skeleton
                egui::Frame::new()
                    .fill(BG_CARD_ALT)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("No PoE 2 goal selected")
                                    .font(Self::font_semibold(13.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let unit = match self.poe2_ui.goal_unit {
                                        Poe2CurrencyUnit::Divine => "0.00 / -- div",
                                        Poe2CurrencyUnit::Exalted => "0 / -- ex",
                                    };
                                    ui.label(
                                        RichText::new(unit)
                                            .font(Self::font_mono(11.5))
                                            .color(POE2_ACCENT),
                                    );
                                },
                            );
                        });
                        ui.add_space(8.0);
                        let (bar_r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 6.0),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(bar_r, CornerRadius::same(3), BG_INPUT);
                        ui.painter().rect_stroke(
                            bar_r,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, BORDER_SUBTLE),
                            egui::StrokeKind::Inside,
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "7-day price history, liquid Exalted/Divine coverage, and farming ETA will render here automatically.",
                            )
                            .font(FontId::proportional(11.0))
                            .color(TEXT_MUTED),
                        );
                    });
            });
        });
    }

    pub(super) fn render_poe2_snapshots(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(420.0);
        let gap = 14.0_f32;

        // Top toolbar matching PoE 1 Snapshots view
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(3))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("FULL-ECONOMY SNAPSHOTS")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    poe2_disabled_button(
                        ui,
                        "Take Snapshot",
                        24.0,
                        "PoE 2 snapshot recording pending API wiring",
                    );
                    poe2_disabled_button(ui, "Reset Session", 24.0, "PoE 2 session ledger pending");
                    poe2_disabled_button(
                        ui,
                        "Compact DB",
                        24.0,
                        "Isolated PoE 2 SQLite database pending",
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        poe2_status_chip(ui, "ISOLATED POE 2 LEDGER");
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Snapshots: 0   |   Last: --   |   Best Gain: --   |   Rate: 0.00 div/hr   |   Auto: every 30m (standby)",
                    )
                    .font(Self::font_mono(10.5))
                    .color(TEXT_SECONDARY),
                );
            });

        ui.add_space(12.0);

        let list_h = (avail_h - 86.0).max(260.0);
        let left_w = (avail_w * 0.47).floor().max(300.0);
        let right_w = (avail_w - left_w - gap).max(340.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // Left Card: Chronological PoE 2 Snapshots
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
                        );
                    });
                });
                render_poe2_ready_block(
                    ui,
                    "No PoE 2 snapshots recorded",
                    "PoE 2 snapshots will persist in their own isolated history so your Path of Exile 1 snapshots stay completely untouched.",
                );
            });

            // Right Card: Economy Diff Breakdown with full interactive sub-tabs
            column_card(ui, right_w, list_h, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ECONOMY DIFF BREAKDOWN")
                            .font(Self::font_semibold(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("0.00 div")
                                .font(Self::font_mono_bold(12.5))
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("No snapshot selected  |  Net Worth: 0 ex  |  0 item changes")
                        .font(Self::font_mono(11.0))
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if poe2_pill_button(
                        ui,
                        "Item Flow (0)",
                        self.poe2_ui.snapshot_diff_tab == SnapshotDiffTab::ItemFlow,
                        24.0,
                    ) {
                        self.poe2_ui.snapshot_diff_tab = SnapshotDiffTab::ItemFlow;
                    }
                    if poe2_pill_button(
                        ui,
                        "Price Changes (0)",
                        self.poe2_ui.snapshot_diff_tab == SnapshotDiffTab::PriceChanges,
                        24.0,
                    ) {
                        self.poe2_ui.snapshot_diff_tab = SnapshotDiffTab::PriceChanges;
                    }
                    if poe2_pill_button(
                        ui,
                        "Gear Upgrades (0)",
                        self.poe2_ui.snapshot_diff_tab == SnapshotDiffTab::GearUpgrades,
                        24.0,
                    ) {
                        self.poe2_ui.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
                    }
                });
                ui.add_space(8.0);

                match self.poe2_ui.snapshot_diff_tab {
                    SnapshotDiffTab::ItemFlow => {
                        render_poe2_ready_block(
                            ui,
                            "Item Flow ready",
                            "Displays physical stack gains and spends across PoE 2 stash tabs (Exalted Orbs, Divine Orbs, Waystones, Tablets, Soul Cores, Uniques).",
                        );
                    }
                    SnapshotDiffTab::PriceChanges => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if poe2_pill_button(
                                ui,
                                "Market Shifts (0)",
                                !self.poe2_ui.price_changes_show_filtered,
                                22.0,
                            ) {
                                self.poe2_ui.price_changes_show_filtered = false;
                            }
                            if poe2_pill_button(
                                ui,
                                "Filtered Spikes (0)",
                                self.poe2_ui.price_changes_show_filtered,
                                22.0,
                            ) {
                                self.poe2_ui.price_changes_show_filtered = true;
                            }
                        });
                        if self.poe2_ui.price_changes_show_filtered {
                            render_poe2_ready_block(
                                ui,
                                "Filtered Spikes audit ready",
                                "Speculative PoE 2 price spikes quarantined by the price guard will log here without bloating Net Worth.",
                            );
                        } else {
                            render_poe2_ready_block(
                                ui,
                                "Market Shifts & FX Watchdog ready",
                                "Held-item Exalted/Divine repricing and buying-power divergence popups will populate here automatically.",
                            );
                        }
                    }
                    SnapshotDiffTab::GearUpgrades => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if poe2_pill_button(
                                ui,
                                "This Snapshot (0)",
                                !self.poe2_ui.gear_upgrades_all_history,
                                22.0,
                            ) {
                                self.poe2_ui.gear_upgrades_all_history = false;
                            }
                            if poe2_pill_button(
                                ui,
                                "All History (0)",
                                self.poe2_ui.gear_upgrades_all_history,
                                22.0,
                            ) {
                                self.poe2_ui.gear_upgrades_all_history = true;
                            }
                        });
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(BG_CARD_ALT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(3))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("PoE 2 Character")
                                            .font(Self::font_semibold(11.0))
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!("·  {}", self.poe2_ui.league))
                                            .font(FontId::proportional(10.5))
                                            .color(TEXT_MUTED),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new("Gear ~0 ex · Skills ~0 ex")
                                                    .font(Self::font_mono(10.0))
                                                    .color(TEXT_MUTED),
                                            );
                                        },
                                    );
                                });
                            });
                        render_poe2_ready_block(
                            ui,
                            "PoE 2 Gear & Skill Upgrades ready",
                            "Per-character PoE 2 equipment, Charm, Rune, and Skill/Spirit Gem upgrades will record here per snapshot.",
                        );
                    }
                }
            });
        });
    }

    pub(super) fn render_poe2_character(&mut self, ui: &mut egui::Ui) {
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

                // Left Card: PoE 2 Gear & Skills/Spirit Estimates
                column_card(ui, left_w, inv_card_h, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new("GEAR ESTIMATES")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new("0 items · Spirit -- / -- · Est. 0 ex")
                                    .font(Self::font_mono(10.5))
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            poe2_disabled_button(
                                ui,
                                "Estimate Gear",
                                26.0,
                                "PoE 2 Trade API valuation pending",
                            );
                        });
                    });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if poe2_pill_button(
                            ui,
                            "Gear (0)",
                            self.poe2_ui.char_tab == Poe2CharEstimatesTab::Gear,
                            24.0,
                        ) {
                            self.poe2_ui.char_tab = Poe2CharEstimatesTab::Gear;
                        }
                        if poe2_pill_button(
                            ui,
                            "Skills & Spirit Gems (0)",
                            self.poe2_ui.char_tab == Poe2CharEstimatesTab::SkillsAndSpirit,
                            24.0,
                        ) {
                            self.poe2_ui.char_tab = Poe2CharEstimatesTab::SkillsAndSpirit;
                        }
                    });

                    match self.poe2_ui.char_tab {
                        Poe2CharEstimatesTab::Gear => {
                            render_poe2_ready_block(
                                ui,
                                "PoE 2 Equipped Gear valuation ready",
                                "Valuates equipped weapons, Focus/Offhand, armour, jewellery, Runes, Soul Cores, Life/Mana Flasks, and 3 Belt Charms against PoE 2 Trade.",
                            );
                        }
                        Poe2CharEstimatesTab::SkillsAndSpirit => {
                            render_poe2_ready_block(
                                ui,
                                "PoE 2 Skills & Spirit Gems ready",
                                "In Path of Exile 2, skills live in their own Skill & Spirit Gem panel rather than gear sockets. Gem levels, jeweller sockets, quality, and Spirit reservations will list here.",
                            );
                        }
                    }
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

                                // Ornate PoE 2 INVENTORY header plaque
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
                                    "INVENTORY · POE 2",
                                    Self::font_poe_smallcaps((13.0 * scale_k).clamp(13.0, 17.0)),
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
                                for (idx, (t1, t2)) in
                                    [layout.weapon_tabs, layout.offhand_tabs].into_iter().enumerate()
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
                                    // Subtle inner socket frame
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
                                    "Set II"
                                } else {
                                    "Set I"
                                };
                                paint_slot(
                                    ui,
                                    "weapon",
                                    layout.weapon,
                                    &format!("Main Hand\n({set_tag})"),
                                    &format!("Main Hand ({set_tag}) - PoE 2 Weapon Set"),
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "offhand",
                                    layout.offhand,
                                    &format!("Offhand /\nFocus ({set_tag})"),
                                    &format!(
                                        "Offhand / Focus / Shield / Quiver ({set_tag}) - PoE 2 Weapon Set"
                                    ),
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "helm",
                                    layout.helm,
                                    "Helmet",
                                    "Helmet slot (supports PoE 2 Runes & Soul Cores)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "body",
                                    layout.body,
                                    "Body\nArmour",
                                    "Body Armour slot (supports PoE 2 Runes & Soul Cores)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "belt",
                                    layout.belt,
                                    "Belt",
                                    "Belt slot (unlocks up to 3 Charm slots below)",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "gloves",
                                    layout.gloves,
                                    "Gloves",
                                    "Gloves slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "boots",
                                    layout.boots,
                                    "Boots",
                                    "Boots slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "ring_l",
                                    layout.ring_l,
                                    "Ring",
                                    "Left Ring slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "ring_r",
                                    layout.ring_r,
                                    "Ring",
                                    "Right Ring slot",
                                    None,
                                );
                                paint_slot(
                                    ui,
                                    "amulet",
                                    layout.amulet,
                                    "Amulet",
                                    "Amulet slot (supports Distilled Emotion anoints)",
                                    None,
                                );

                                // PoE 2 Flask & Charm Tray background frame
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
                                    "Life\nFlask",
                                    "Life Flask (PoE 2 uses 1 Life Flask + 1 Mana Flask)",
                                    Some(Color32::from_rgb(112, 52, 56)),
                                );
                                paint_slot(
                                    ui,
                                    "mana_flask",
                                    layout.mana_flask,
                                    "Mana\nFlask",
                                    "Mana Flask (PoE 2 uses 1 Life Flask + 1 Mana Flask)",
                                    Some(Color32::from_rgb(52, 78, 122)),
                                );
                                for (ci, c_rect) in layout.charms.iter().enumerate() {
                                    paint_slot(
                                        ui,
                                        &format!("charm_{ci}"),
                                        *c_rect,
                                        &format!("Charm\n{}", ci + 1),
                                        &format!(
                                            "Belt Charm Slot {} (PoE 2 automatic defensive charm)",
                                            ci + 1
                                        ),
                                        Some(POE2_ACCENT_DIM),
                                    );
                                }

                                // Tapered divider & Passive Tree Jewel preview sockets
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
                                        "Jewel",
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

    pub(super) fn render_poe2_settings(&mut self, ui: &mut egui::Ui) {
        let avail_w = ui.available_width().max(320.0);
        let avail_h = ui.available_height().max(400.0);
        let gap = 14.0_f32;
        let left_w = (avail_w * 0.56).floor().max(380.0);
        let right_w = (avail_w - left_w - gap).max(300.0);

        egui::ScrollArea::vertical()
            .id_salt("poe2_settings_scroll")
            .auto_shrink([false, false])
            .max_height(avail_h)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // Left Column: PoE 2 Account/League + Tracking & Currency Settings
                    ui.vertical(|ui| {
                        ui.set_min_width(left_w);
                        ui.set_max_width(left_w);

                        column_card(ui, left_w, 250.0, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("PATH OF EXILE 2 ACCOUNT & LEAGUE")
                                        .font(Self::font_semibold(10.5))
                                        .color(TEXT_MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        poe2_status_chip(ui, "LOCAL DRAFT");
                                    },
                                );
                            });
                            ui.add_space(10.0);

                            ui.label(
                                RichText::new("Active PoE 2 League")
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                for &lg in POE2_DRAFT_LEAGUES {
                                    if poe2_pill_button(ui, lg, self.poe2_ui.league == lg, 24.0) {
                                        self.poe2_ui.league = lg.to_string();
                                    }
                                }
                            });

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("PoE 2 Account Name (local draft only)")
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            let acc_resp = ui.add_sized(
                                Vec2::new(ui.available_width().min(360.0), 26.0),
                                egui::TextEdit::singleline(&mut self.poe2_ui.draft_account),
                            );
                            paint_faded_input_hint(
                                ui,
                                &acc_resp,
                                self.poe2_ui.draft_account.is_empty(),
                                "AccountName#1234",
                                11.5,
                                8.0,
                            );

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("PoE 2 Client.txt Log Path")
                                    .font(FontId::proportional(11.0))
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            let log_resp = ui.add_sized(
                                Vec2::new(ui.available_width(), 26.0),
                                egui::TextEdit::singleline(&mut self.poe2_ui.draft_client_log),
                            );
                            paint_faded_input_hint(
                                ui,
                                &log_resp,
                                self.poe2_ui.draft_client_log.is_empty(),
                                "Auto-detect Path of Exile 2/logs/Client.txt (wiring pending)",
                                11.5,
                                8.0,
                            );

                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                poe2_disabled_button(
                                    ui,
                                    "Sign In to Path of Exile 2",
                                    28.0,
                                    "PoE 2 OAuth / session adapter will be wired in the next phase",
                                );
                            });
                        });

                        ui.add_space(14.0);

                        column_card(ui, left_w, 230.0, |ui| {
                            ui.label(
                                RichText::new("POE 2 TRACKING & CURRENCY PREFERENCES")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(10.0);

                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Auto-snapshot interval:")
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(6.0);
                                for (mins, lbl) in
                                    [(0, "Off"), (15, "15m"), (30, "30m"), (60, "60m")]
                                {
                                    if poe2_pill_button(
                                        ui,
                                        lbl,
                                        self.poe2_ui.draft_auto_snapshot_mins == mins,
                                        22.0,
                                    ) {
                                        self.poe2_ui.draft_auto_snapshot_mins = mins;
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Auto price refresh:")
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(6.0);
                                for (mins, lbl) in [(0, "Off"), (5, "5m"), (10, "10m"), (15, "15m")]
                                {
                                    if poe2_pill_button(
                                        ui,
                                        lbl,
                                        self.poe2_ui.draft_auto_price_mins == mins,
                                        22.0,
                                    ) {
                                        self.poe2_ui.draft_auto_price_mins = mins;
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Minimum item value (Exalted):")
                                        .font(FontId::proportional(11.5))
                                        .color(TEXT_SECONDARY),
                                );
                                ui.add_space(6.0);
                                ui.add_sized(
                                    Vec2::new(72.0, 24.0),
                                    egui::TextEdit::singleline(&mut self.poe2_ui.draft_min_exalted),
                                );
                            });

                            ui.add_space(8.0);
                            ui.checkbox(
                                &mut self.poe2_ui.draft_include_gear,
                                RichText::new("Include equipped PoE 2 gear in Net Worth")
                                    .font(FontId::proportional(11.5))
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    });

                    // Right Column: PoE 2 Adapter Readiness & Isolation
                    column_card(ui, right_w, 494.0, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("POE 2 INTEGRATION STATUS")
                                    .font(Self::font_semibold(10.5))
                                    .color(TEXT_MUTED),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                poe2_status_chip(ui, "SCAFFOLD");
                            });
                        });
                        ui.add_space(10.0);

                        for (title, detail) in [
                            (
                                "1. GGG PoE 2 Auth & Stash Tabs",
                                "Separate session and stash fetcher targeting Path of Exile 2 realm & tab schemas.",
                            ),
                            (
                                "2. PoE 2 Economy Pricing Feed",
                                "Exalted-first & Divine conversion pricing for Currency, Waystones, Tablets, Runes, Soul Cores, Charms, and Uniques.",
                            ),
                            (
                                "3. PoE 2 Trade API Gear & Skill Valuation",
                                "Equipped gear, Weapon Sets I/II, Belt Charms, and Skills & Spirit Gems estimator.",
                            ),
                            (
                                "4. PoE 2 Client.txt & Isolated SQLite Storage",
                                "Dedicated PoE 2 database namespace and map/hideout watcher isolated from PoE 1 history.",
                            ),
                        ] {
                            egui::Frame::new()
                                .fill(BG_CARD_ALT)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(title)
                                                .font(Self::font_semibold(11.0))
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new("Pending")
                                                        .font(Self::font_mono(9.5))
                                                        .color(POE2_ACCENT),
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(detail)
                                                .font(FontId::proportional(10.5))
                                                .color(TEXT_MUTED),
                                        )
                                        .wrap(),
                                    );
                                });
                            ui.add_space(7.0);
                        }

                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(POE2_ACCENT_FILL)
                            .stroke(Stroke::new(1.0_f32, POE2_ACCENT_DIM))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new("Zero Impact on PoE 1 Live Data")
                                        .font(Self::font_semibold(11.0))
                                        .color(POE2_ACCENT),
                                );
                                ui.add_space(2.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(
                                            "No PoE 2 network requests are sent in this scaffold. Switching back to PoE 1 via the top-right pill restores your live PoE 1 session immediately.",
                                        )
                                        .font(FontId::proportional(10.5))
                                        .color(TEXT_SECONDARY),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                });
            });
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

    #[test]
    fn poe2_inventory_layout_is_symmetrical_non_overlapping_and_has_two_flasks_and_three_charms() {
        for u in [38.0_f32, 54.0, 72.0, 96.0] {
            let l = compute_poe2_inventory_layout(egui::pos2(20.0, 20.0), u);
            let cx = l.helm.center().x;

            // Mirror symmetry around center column
            assert!((l.weapon.center().x + l.offhand.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.gloves.center().x + l.boots.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.ring_l.center().x + l.ring_r.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.life_flask.center().x + l.mana_flask.center().x - 2.0 * cx).abs() <= 1.5);
            assert!((l.charms[1].center().x - cx).abs() <= 1.5);

            // All 18 equipment / flask / charm / jewel rects must be pairwise non-overlapping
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
                all.push((if idx == 0 { "j0" } else if idx == 1 { "j1" } else { "j2" }, *r));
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
                            NavTab::Overview => app.render_poe2_overview(ui),
                            NavTab::Inventory => app.render_poe2_inventory(ui),
                            NavTab::Goals => app.render_poe2_goals(ui),
                            NavTab::Snapshots => app.render_poe2_snapshots(ui),
                            NavTab::Character => app.render_poe2_character(ui),
                            NavTab::Settings => app.render_poe2_settings(ui),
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

        // 1. Locate and click the `PoE 2` pill on the right side of the folder-tab strip
        let initial = run_frame(&mut app, Vec::new());
        let poe2_pos = find_text_center(&initial.shapes, "PoE 2")
            .expect("Folder-tab strip must render PoE 2 switcher pill");
        let poe1_pos = find_text_center(&initial.shapes, "PoE 1")
            .expect("Folder-tab strip must render PoE 1 switcher pill");
        assert!(
            poe2_pos.x > sz.x * 0.75,
            "Game mode switch must sit on the right side of the folder-tab strip"
        );

        let _ = click_at(&mut app, poe2_pos);
        assert_eq!(app.game_mode, GameMode::Poe2);
        assert_eq!(app.window_geom.game_mode, GameMode::Poe2);
        let after_p2 = run_frame(&mut app, Vec::new());
        let p2_hdr_texts = collect_texts(&after_p2.shapes);
        assert!(
            p2_hdr_texts.iter().any(|s| s == "[PoE 2 Ready]")
                && p2_hdr_texts.iter().any(|s| s == "EXALTED BASE"),
            "PoE 2 Overview and header status must render cleanly; saw: {p2_hdr_texts:?}"
        );

        // 2. Clicking disabled header action buttons in PoE 2 mode must emit ZERO backend commands
        for btn_lbl in ["Sync Stash", "Sync Char", "Update Prices"] {
            let pos = find_text_center(&after_p2.shapes, btn_lbl)
                .unwrap_or_else(|| panic!("Header button {btn_lbl} missing in PoE 2 mode"));
            let _ = click_at(&mut app, pos);
        }
        assert!(
            cmd_rx.try_recv().is_err(),
            "PoE 2 scaffold mode must never dispatch backend TrackerCommands"
        );

        // 3. Render all remaining 5 PoE 2 tabs cleanly
        app.active_tab = NavTab::Inventory;
        let out_stash = run_frame(&mut app, Vec::new());
        let stash_texts = collect_texts(&out_stash.shapes);
        assert!(stash_texts.iter().any(|s| s == "Waystones & Tablets"));
        assert!(stash_texts.iter().any(|s| s == "Runes & Soul Cores"));

        app.active_tab = NavTab::Goals;
        let out_goals = run_frame(&mut app, Vec::new());
        let goals_texts = collect_texts(&out_goals.shapes);
        assert!(goals_texts.iter().any(|s| s == "GOAL DETAIL & FARMING ETA"));

        app.active_tab = NavTab::Snapshots;
        let out_snaps = run_frame(&mut app, Vec::new());
        let snap_texts = collect_texts(&out_snaps.shapes);
        assert!(snap_texts.iter().any(|s| s == "ISOLATED POE 2 LEDGER"));

        app.active_tab = NavTab::Character;
        let out_char = run_frame(&mut app, Vec::new());
        let char_texts = collect_texts(&out_char.shapes);
        assert!(
            char_texts.iter().any(|s| s == "INVENTORY · POE 2")
                && char_texts.iter().any(|s| s.contains("Skills & Spirit Gems"))
                && char_texts.iter().any(|s| s.contains("Charm")),
            "PoE 2 Character tab must render PoE 2 inventory paperdoll and Charm slots; saw: {char_texts:?}"
        );

        app.active_tab = NavTab::Settings;
        let out_set = run_frame(&mut app, Vec::new());
        let set_texts = collect_texts(&out_set.shapes);
        assert!(set_texts
            .iter()
            .any(|s| s == "PATH OF EXILE 2 ACCOUNT & LEAGUE"));

        assert!(
            cmd_rx.try_recv().is_err(),
            "Rendering and navigating all 6 PoE 2 tabs must dispatch zero backend commands"
        );

        // 4. Switching back to PoE 1 restores PoE 1 mode cleanly
        let _ = click_at(&mut app, poe1_pos);
        assert_eq!(app.game_mode, GameMode::Poe1);
        assert_eq!(app.window_geom.game_mode, GameMode::Poe1);
    }
}
