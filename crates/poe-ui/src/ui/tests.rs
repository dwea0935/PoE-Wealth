use super::*;

pub(super) fn make_test_app() -> PoeWealthApp {
    let handle = TrackerHandle::dummy_for_test();
    PoeWealthApp {
        handle,
        build_meta: crate::app_info::BuildMeta::default(),
        visibility: UiVisibilityConfig::from_build_config(),
        game_mode: GameMode::Poe1,
        poe2_ui: poe2_ui::Poe2UiState::default(),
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
        update_modal_open: false,
        update_copied_at: None,
        update_action_notice: None,
        update_banner_dismissed_ver: None,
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
                    "ACTIVE GOAL",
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
        .find(|(s, _)| s.starts_with("TAKEN "))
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
    assert!(tcs.iter().any(|s| s == "RELEASE VERIFICATION & CODE SIGNING"));
    assert!(tcs.iter().any(|s| s == "1. Signing & Release Scope"));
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
        build_character: "TurboblastingRainer".to_string(),
        build_chaos: 1_694.0,
        build_delta_chaos: 0.0,
        gear_chaos: 1_194.0,
        gems_chaos: 500.0,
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
    state.config.league = "Mirage".to_string();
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
    fn find_rect_with_fill(
        shapes: &[egui::epaint::ClippedShape],
        fill: Color32,
    ) -> Vec<egui::Rect> {
        fn walk(s: &egui::Shape, fill: Color32, out: &mut Vec<egui::Rect>) {
            match s {
                egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
                egui::Shape::Vec(v) => {
                    for ch in v {
                        walk(ch, fill, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, fill, &mut out);
        }
        out
    }
    fn find_text_rect(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Rect> {
        fn walk(s: &egui::Shape, needle: &str) -> Option<egui::Rect> {
            match s {
                egui::Shape::Text(t) if t.galley.text().trim() == needle => {
                    Some(s.visual_bounding_rect())
                }
                egui::Shape::Vec(v) => v.iter().find_map(|ch| walk(ch, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    // 1. Overview LAST SNAPSHOT shows compact divergence subtitle with comma-grouped Chaos delta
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
            .any(|s| s.contains("+5,772c") && s.contains("but -29.0 div total")),
        "Overview LAST SNAPSHOT must surface Watchdog divergence note; saw: {ov_texts:?}"
    );

    // 2. Snapshots view renders FX badge aligned with Delete, omits truncated Build from summary line,
    //    never expands FX on hover, and opens CURRENCY SHIFT on the first hover frame strictly inside the card!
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
    assert!(
        !sn_texts.iter().any(|s| s.contains("Build (")),
        "ECONOMY DIFF BREAKDOWN summary line must not crowd/truncate Build metadata; saw: {sn_texts:?}"
    );
    let fx_rects_idle = find_rect_with_fill(&out_sn.shapes, Color32::from_rgb(29, 24, 16));
    assert!(
        fx_rects_idle.len() >= 2,
        "Snapshots must paint FX indicator pills on timeline row and header"
    );
    let hdr_fx_idle = *fx_rects_idle
        .iter()
        .max_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap();
    let del_text_rect = find_text_rect(&out_sn.shapes, "Delete").expect("Delete button text");
    assert!(
        (hdr_fx_idle.center().y - del_text_rect.center().y).abs() <= 1.0,
        "Header FX pill must share exact vertical grid midline with Delete: fx={hdr_fx_idle:?} del={del_text_rect:?}"
    );
    let card_rects = find_rect_with_fill(&out_sn.shapes, BG_CARD);
    let right_card_rect = *card_rects
        .iter()
        .max_by(|a, b| a.right().total_cmp(&b.right()))
        .expect("Right breakdown card");

    // Hover at time=1.0 with 0.000s elapsed delay (first pass measures egui::Area sizing pass,
    // immediate repaint pass at the exact same timestamp paints the popup with zero tooltip delay!)
    let mut hover_out = None;
    for _ in 0..2 {
        hover_out = Some(ctx.run(
            egui::RawInput {
                time: Some(1.0),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                events: vec![egui::Event::PointerMoved(hdr_fx_idle.center())],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_snapshots(ui, &state);
                });
            },
        ));
    }
    let hover_out = hover_out.unwrap();
    let hover_texts = gather_texts(&hover_out.shapes);
    assert!(
        hover_texts.iter().any(|s| s == "CURRENCY SHIFT")
            && hover_texts.iter().any(|s| s == "Buying Power")
            && hover_texts.iter().any(|s| s == "96,685c -> 102,457c")
            && hover_texts
                .iter()
                .any(|s| s.contains("29.0 fewer Divines")),
        "Hovering FX pill must display CURRENCY SHIFT scorecard immediately on frame 0; saw: {hover_texts:?}"
    );
    let fx_rects_hovered =
        find_rect_with_fill(&hover_out.shapes, Color32::from_rgb(42, 34, 21));
    let hdr_fx_hovered = *fx_rects_hovered
        .iter()
        .max_by(|a, b| a.left().total_cmp(&b.left()))
        .expect("Hovered header FX pill");
    assert_eq!(
        hdr_fx_idle, hdr_fx_hovered,
        "FX pill must never expand or shift geometry on hover"
    );
    let popup_rects = find_rect_with_fill(&hover_out.shapes, BG_CANVAS);
    let popup_rect = *popup_rects
        .iter()
        .find(|r| r.width() > 200.0 && r.width() < 500.0 && r.height() > 100.0)
        .expect("CURRENCY SHIFT popup frame");
    assert!(
        popup_rect.left() >= right_card_rect.left() + 10.0
            && popup_rect.right() <= right_card_rect.right() - 10.0,
        "CURRENCY SHIFT popup must stay cleanly inside ECONOMY DIFF BREAKDOWN borders: popup={popup_rect:?} card={right_card_rect:?}"
    );

    // 3. Switching to Gear Upgrades displays full character name, league, and Gear/Gems totals
    app.snapshot_diff_tab = SnapshotDiffTab::GearUpgrades;
    let out_gear = ctx.run(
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
    let gear_texts = gather_texts(&out_gear.shapes);
    assert!(
        gear_texts.iter().any(|s| s == "TurboblastingRainer")
            && gear_texts.iter().any(|s| s.contains("Mirage"))
            && gear_texts.iter().any(|s| s.contains("Gear ~") && s.contains("Gems ~")),
        "Gear Upgrades sub-tab must display full character name, league, and Gear/Gems breakdown; saw: {gear_texts:?}"
    );
}

#[test]
fn overview_active_goal_kpi_card_renders_live_progress_and_navigates_to_goals() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);

    let mut app = make_test_app();
    app.active_tab = NavTab::Overview;
    let mut state = app.handle.state.lock().clone();
    state.total_chaos = 38_000.0; // 200 div at 190c/div
    state.session_elapsed_secs = 3600;
    state.hourly_rate_chaos = 3_800.0; // 20 div/hr
    state.goals = std::sync::Arc::new(vec![TrackedGoal {
        id: 42,
        league: "Covens".to_string(),
        name: "Mageblood".to_string(),
        variant: "4 Flasks".to_string(),
        raw_category: "UniqueAccessory".to_string(),
        target_qty: 1,
        is_active_goal: true,
        notify_on_reach: false,
        notified_reached: false,
        added_at: Utc::now(),
        icon: String::new(),
        base_type: "Heavy Belt".to_string(),
        level_required: Some(44),
        item_class: 3,
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
        listing_count: 10,
        last_unit_chaos: 76_000.0, // 400 div
        history: Vec::new(),
    }]);

    let sz = Vec2::new(1360.0, 860.0);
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
    let mut texts = Vec::new();
    let mut goal_pos = None;
    fn walk(
        s: &egui::Shape,
        out: &mut Vec<String>,
        goal_pos: &mut Option<egui::Pos2>,
    ) {
        match s {
            egui::Shape::Text(t) => {
                let txt = t.galley.text().trim().to_string();
                if txt == "Mageblood" {
                    *goal_pos = Some(s.visual_bounding_rect().center());
                }
                out.push(txt);
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    walk(ch, out, goal_pos);
                }
            }
            _ => {}
        }
    }
    for cs in &out.shapes {
        walk(&cs.shape, &mut texts, &mut goal_pos);
    }
    assert!(
        texts.iter().any(|s| s == "ACTIVE GOAL")
            && texts.iter().any(|s| s == "ETA ~4H 30M")
            && texts.iter().any(|s| s == "Mageblood")
            && texts.iter().any(|s| s == "69% done")
            && texts.iter().any(|s| s == "200 / 290 div")
            && texts.iter().any(|s| s == "TAKEN 10 MINUTES AGO")
            && texts.iter().any(|s| s == "EDIT")
            && texts.iter().any(|s| s.contains("20.00 div/hr")),
        "Overview must display unified KPI typography and live active goal metrics; saw: {texts:?}"
    );

    let pos = goal_pos.expect("Mageblood active goal card text rect");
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
                    app.render_overview(ui, &state);
                });
            },
        );
    }
    assert_eq!(app.active_tab, NavTab::Overview);
    assert_eq!(app.selected_goal_id, None);
}

#[test]
fn overview_kpi_cards_adaptively_scale_extreme_numbers_long_names_and_unify_poe_font() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);

    let mut app = make_test_app();
    app.active_tab = NavTab::Overview;
    let mut state = app.handle.state.lock().clone();
    // Extreme values: 3,000 div net worth, ~1,200 div build, +3,000 div last snapshot with FX
    // divergence, 100.00 div/hr rate, huge 6-digit Mirror -> Chaos currency rate, and a very
    // long 39-char unique/gem goal name with large progress numbers.
    let mut prices = (*state.prices).clone();
    prices.divine_chaos = 200.0;
    prices.by_name.insert(
        "divine orb".to_string(),
        vec![crate::pricing::PriceEntry {
            name: "Divine Orb".to_string(),
            category: "Currency".to_string(),
            variant: String::new(),
            chaos: 200.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );
    prices.by_name.insert(
        "mirror of kalandra".to_string(),
        vec![crate::pricing::PriceEntry {
            name: "Mirror of Kalandra".to_string(),
            category: "Currency".to_string(),
            variant: String::new(),
            chaos: 145_000.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );
    state.prices = std::sync::Arc::new(prices);
    state.config.currency_rate_pairs = vec![
        CurrencyRatePair {
            base: "Chaos Orb".to_string(),
            quote: "Mirror of Kalandra".to_string(),
        },
        CurrencyRatePair {
            base: "Chaos Orb".to_string(),
            quote: "Divine Orb".to_string(),
        },
        CurrencyRatePair {
            base: "Divine Orb".to_string(),
            quote: "Mirror of Kalandra".to_string(),
        },
    ];
    state.total_chaos = 600_000.0; // 3,000.00 div
    state.build_approx_chaos = 240_000.0; // ~1,200 div
    state.build_approx_priced = 12;
    state.build_approx_total = 12;
    state.session_elapsed_secs = 3600;
    state.hourly_rate_chaos = 20_000.0; // 100.00 div/hr
    let now = Utc::now();
    state.snapshots = std::sync::Arc::new(vec![
        crate::tracker::EconomySnapshot {
            id: 1,
            timestamp: now - chrono::Duration::hours(2),
            duration_secs: 0,
            total_chaos: 1_500_000.0,
            delta_chaos: 0.0,
            divine_chaos: 100.0, // 15,000 div buying power before
            stash_chaos: 1_500_000.0,
            backpack_chaos: 0.0,
            item_count: 100,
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
        },
        crate::tracker::EconomySnapshot {
            id: 2,
            timestamp: now - chrono::Duration::minutes(23),
            duration_secs: 7200,
            total_chaos: 2_100_000.0,
            delta_chaos: 600_000.0, // +3,000 div chaos gain while buying power fell 15,000d -> 10,500d (triggers FX pill!)
            divine_chaos: 200.0,
            stash_chaos: 2_100_000.0,
            backpack_chaos: 0.0,
            item_count: 140,
            trigger_kind: "auto".to_string(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 142,
            price_count: 0,
            deltas: Vec::new(),
            price_deltas: Vec::new(),
            gear_events: Vec::new(),
        },
    ]);
    let long_name = "Awakened Cast While Channelling Support".to_string();
    state.goals = std::sync::Arc::new(vec![TrackedGoal {
        id: 99,
        league: "Standard".to_string(),
        name: long_name.clone(),
        variant: "5/20".to_string(),
        raw_category: "SkillGem".to_string(),
        target_qty: 1,
        is_active_goal: true,
        notify_on_reach: false,
        notified_reached: false,
        added_at: now,
        icon: "https://web.poecdn.com/gen/image/test_gem.png".to_string(),
        base_type: long_name.clone(),
        level_required: Some(72),
        item_class: 4,
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
        listing_count: 25,
        last_unit_chaos: 2_800_000.0, // 14,000 div target -> 21% done, "3,000 / 14,000 div"
        history: Vec::new(),
    }]);

    #[derive(Clone, Debug)]
    struct TextSpan {
        text: String,
        rect: egui::Rect,
        font_family: egui::FontFamily,
        font_size: f32,
        rows: usize,
    }
    fn collect_texts(s: &egui::Shape, out: &mut Vec<TextSpan>) {
        match s {
            egui::Shape::Text(t) => {
                let txt = t.galley.text().trim().to_string();
                let (fam, sz) = t
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|sec| (sec.format.font_id.family.clone(), sec.format.font_id.size))
                    .unwrap_or((egui::FontFamily::Proportional, 0.0));
                out.push(TextSpan {
                    text: txt,
                    rect: s.visual_bounding_rect(),
                    font_family: fam,
                    font_size: sz,
                    rows: t.galley.rows.len(),
                });
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    collect_texts(ch, out);
                }
            }
            _ => {}
        }
    }

    // Test BOTH minimum window width (1240x860) and tight 4-across width (920x720)
    for sz in [Vec2::new(1240.0, 860.0), Vec2::new(920.0, 720.0)] {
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
        let mut spans = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut spans);
        }

        // 1. NET WORTH extreme numbers must both fit without overlapping
        let nw = spans
            .iter()
            .find(|t| t.text == "3000.00 div")
            .expect("NET WORTH 3000.00 div");
        let build = spans
            .iter()
            .find(|t| t.text == "~1200 div")
            .expect("NET WORTH ~1200 div");
        assert!(
            nw.rect.right() < build.rect.left(),
            "At {sz:?}: NET WORTH and build approx overlapped: {nw:?} vs {build:?}"
        );
        assert!(
            (nw.font_size - build.font_size).abs() < 0.01,
            "NET WORTH and build approx must scale symmetrically"
        );

        // 2. LAST SNAPSHOT +3000 div, FX pill, and 100.00 div/hr must scale down & never overlap
        let snap_val = spans
            .iter()
            .find(|t| t.text == "+3000 div")
            .expect("LAST SNAPSHOT +3000 div");
        let fx_val = spans
            .iter()
            .find(|t| t.text == "FX")
            .expect("LAST SNAPSHOT FX pill");
        let rate_val = spans
            .iter()
            .find(|t| t.text == "100.00 div/hr")
            .expect("LAST SNAPSHOT 100.00 div/hr");
        assert!(
            snap_val.rect.right() < fx_val.rect.left()
                && fx_val.rect.right() < rate_val.rect.left(),
            "At {sz:?}: +3000 div, FX, and 100.00 div/hr overlapped: {snap_val:?} | {fx_val:?} | {rate_val:?}"
        );
        assert!(
            snap_val.font_size < 21.0 && (snap_val.font_size - rate_val.font_size).abs() < 0.01,
            "At {sz:?}: extreme snapshot numbers must scale down symmetrically below 21pt (got {} / {})",
            snap_val.font_size,
            rate_val.font_size
        );

        // 3. ACTIVE GOAL long item name must use PoE Fontin SmallCaps, never truncate or overflow
        let goal_span = spans
            .iter()
            .find(|t| t.text == long_name)
            .expect("ACTIVE GOAL full 39-char name without truncation");
        assert_eq!(
            goal_span.font_family,
            egui::FontFamily::Name("PoeSmallCaps".into()),
            "ACTIVE GOAL item name must use PoE Fontin SmallCaps"
        );
        assert!(
            goal_span.rows <= 2 && goal_span.rect.height() <= 31.0,
            "At {sz:?}: long ACTIVE GOAL name must fit within <=2 lines inside Row 2: {goal_span:?}"
        );
        let pct_span = spans
            .iter()
            .find(|t| t.text == "21% done")
            .expect("ACTIVE GOAL 21% done");
        let ratio_span = spans
            .iter()
            .find(|t| t.text == "3,000 / 14,000 div")
            .expect("ACTIVE GOAL 3,000 / 14,000 div");
        assert!(
            pct_span.rect.right() < ratio_span.rect.left(),
            "At {sz:?}: ACTIVE GOAL pct and ratio overlapped: {pct_span:?} vs {ratio_span:?}"
        );

        // 4. CURRENCY RATES 6-digit value must scale down cleanly with all digits intact
        let rate_6d = spans
            .iter()
            .find(|t| t.text == "145000")
            .expect("CURRENCY RATES full 6-digit rate 145000");
        assert!(
            rate_6d.font_size >= 9.5 && rate_6d.font_size <= 15.5,
            "At {sz:?}: 6-digit rate must fit cleanly inside currency slot: {rate_6d:?}"
        );
    }

    // 5. Goals tab TRACKED LIST & Goal Tracking must also use PoE Fontin SmallCaps
    app.active_tab = NavTab::Goals;
    let out_goals = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1240.0, 860.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.render_goals(ui, &state);
            });
        },
    );
    let mut goal_spans = Vec::new();
    for cs in &out_goals.shapes {
        collect_texts(&cs.shape, &mut goal_spans);
    }
    let poe_named: Vec<&TextSpan> = goal_spans
        .iter()
        .filter(|t| t.text.starts_with("Awakened Cast While"))
        .collect();
    assert!(
        poe_named.len() >= 2,
        "Expected Tracked List + Goal Tracking/Tooltip item names, saw: {poe_named:?}"
    );
    for span in &poe_named {
        assert_eq!(
            span.font_family,
            egui::FontFamily::Name("PoeSmallCaps".into()),
            "Every Goals item name (Tracked List, Goal Tracking, Tooltip) must use PoE Fontin SmallCaps: {span:?}"
        );
    }
    // Tracked list item name (left column) must never collide with its gold price (`14000 div`)
    let tracked_price = goal_spans
        .iter()
        .find(|t| t.text == "14000 div" && t.rect.left() < 340.0)
        .expect("Tracked list 14000 div price");
    let tracked_name = poe_named
        .iter()
        .find(|t| t.rect.left() < 340.0)
        .expect("Tracked list Fontin SmallCaps name");
    assert!(
        tracked_name.rect.right() < tracked_price.rect.left(),
        "Tracked list name and price overlapped: {tracked_name:?} vs {tracked_price:?}"
    );
}

#[test]
fn goal_item_tooltip_renders_foulborn_mutated_mods_clean_variant_and_single_line_currency() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);

    let mut app = make_test_app();
    let now = Utc::now();
    let foulborn = TrackedGoal {
        id: 501,
        league: "Covens".to_string(),
        name: "Foulborn Mageblood".to_string(),
        variant: "5 Flasks, Heavy Belt".to_string(),
        raw_category: "UniqueAccessory".to_string(),
        target_qty: 1,
        is_active_goal: true,
        notify_on_reach: false,
        notified_reached: false,
        added_at: now,
        icon: String::new(),
        base_type: "Heavy Belt".to_string(),
        level_required: Some(44),
        item_class: 3,
        properties: vec!["Belt".to_string()],
        enchant_mods: Vec::new(),
        implicit_mods: vec!["+(25-42) to Strength".to_string()],
        explicit_mods: vec![
            "+(30-60) to Dexterity".to_string(),
            "Magic Utility Flasks cannot be Used".to_string(),
        ],
        mutated_mods: vec![
            "Rightmost 5 Magic Utility Flasks constantly apply their Flask Effects to you"
                .to_string(),
        ],
        sec_descr: String::new(),
        corrupted: true,
        flavour_text: "Rivers of power course through your veins.".to_string(),
        description: String::new(),
        tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
        listing_count: 1,
        last_unit_chaos: 705_376.0,
        history: Vec::new(),
    };
    assert_eq!(
        PoeWealthApp::clean_goal_variant_for_tooltip(&foulborn),
        "5 Flasks"
    );

    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(420.0, 620.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.render_poe_item_tooltip(
                    ui,
                    AppLanguage::English,
                    &foulborn,
                    705_376.0,
                    200.0,
                    Some(12.0),
                );
            });
        },
    );
    let mut texts = Vec::new();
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
    for cs in &out.shapes {
        walk(&cs.shape, &mut texts);
    }
    assert!(
        texts.iter().any(|s| s == "Foulborn Mageblood")
            && texts.iter().any(|s| s == "Heavy Belt")
            && texts.iter().any(|s| s == "Variant: 5 Flasks")
            && texts
                .iter()
                .any(|s| s.contains("Rightmost 5 Magic Utility Flasks"))
            && texts.iter().any(|s| s == "Corrupted")
            && !texts.iter().any(|s| s.contains("Unit Price:")),
        "Foulborn Mageblood tooltip must show mutated mod, clean 5 Flasks variant, Corrupted, and zero Unit Price fallback; saw: {texts:?}"
    );
}

#[test]
fn stash_tall_hybrid_gem_tooltip_stretches_scales_and_stays_inside_stash_valuation_card() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);

    let mut app = make_test_app();
    app.active_tab = NavTab::Inventory;
    let mut state = app.handle.state.lock().clone();
    state.config.tracked_tab_ids = vec!["gems_tab".to_string()];
    state.stash_tabs = std::sync::Arc::new(vec![crate::poe_api::StashTabMeta {
        id: "gems_tab".to_string(),
        name: "Gems".to_string(),
        index: 0,
        tab_type: "GemStash".to_string(),
        colour: None,
        hidden: false,
    }]);
    let autoexertion = crate::tracker::PricedItemRow {
        name: "Autoexertion Support".to_string(),
        base_type: "Autoexertion".to_string(),
        category: "Skill Gem".to_string(),
        source_tab: "Gems".to_string(),
        tab_id: "gems_tab".to_string(),
        quantity: 1,
        unit_chaos: 69.0,
        total_chaos: 69.0,
        change_7d_pct: Some(73.0),
        sparkline: vec![0.0, 20.0, 73.0],
        frame_type: 4,
        links: 0,
        ilvl: 0,
        corrupted: true,
        identified: true,
        gem_level: Some(21),
        gem_quality: Some(20),
        map_tier: None,
        map_hint: None,
        variant_label: "21/20c".to_string(),
        icon: String::new(),
        tooltip: crate::poe_api::ItemTooltipData {
            properties: vec![
                "Warcry, Trigger, Spell".to_string(),
                "Level: 21 (Max)".to_string(),
                "Cooldown Time: 0.60 sec".to_string(),
                "Cast Time: Instant".to_string(),
                "Quality: +20%".to_string(),
            ],
            requirements: vec!["Requires Level 72, 159 Str".to_string()],
            sec_descr_text:
                "Reserves mana based on the supported warcries to cause those warcries to be repeatedly triggered."
                    .to_string(),
            explicit_mods: vec![
                "Supported Warcries will Trigger when their Cooldown is over".to_string(),
                "This Skill's Mana Reservation is the total of the Mana Reservations of Supported Skills, and cannot be further modified".to_string(),
            ],
            hybrid_title: "Autoexertion".to_string(),
            hybrid_properties: vec![
                "Reservation Override: 20% Mana".to_string(),
                "Cooldown Time: 0.20 sec".to_string(),
            ],
            hybrid_sec_descr:
                "Supports warcry skills. Cannot support retaliation skills or modify the skills of minions."
                    .to_string(),
            hybrid_explicit_mods: vec![
                "Supported Skills have 30% increased Cooldown Recovery Rate".to_string(),
                "Supported Warcries are Triggered when their Cooldowns are over".to_string(),
                "Supported Skills' Base Mana Cost is 10".to_string(),
                "Supported Warcries do not grant Buffs or Charges to You or Allies".to_string(),
            ],
            descr_text:
                "Place into an item socket to gain this skill. Right click to remove from a socket."
                    .to_string(),
            ..Default::default()
        },
    };
    state.items = std::sync::Arc::new(vec![autoexertion]);

    // Use a compact 1240x760 window where STASH VALUATION card height (~610px) is strictly
    // shorter than a narrow 340px Autoexertion Support tooltip (~700px tall)!
    let sz = Vec2::new(1240.0, 760.0);
    let first_out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.render_inventory(ui, &state);
            });
        },
    );

    // Locate the STASH VALUATION header rect & the Autoexertion Support row text center
    let mut stash_hdr_rect = None;
    let mut item_pos = None;
    fn find_anchors(
        s: &egui::Shape,
        hdr: &mut Option<egui::Rect>,
        item: &mut Option<egui::Pos2>,
    ) {
        match s {
            egui::Shape::Text(t) => {
                let txt = t.galley.text().trim();
                if txt == "STASH VALUATION" {
                    *hdr = Some(s.visual_bounding_rect());
                } else if txt == "Autoexertion Support" {
                    *item = Some(s.visual_bounding_rect().center());
                }
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    find_anchors(ch, hdr, item);
                }
            }
            _ => {}
        }
    }
    for cs in &first_out.shapes {
        find_anchors(&cs.shape, &mut stash_hdr_rect, &mut item_pos);
    }
    let hdr_r = stash_hdr_rect.expect("STASH VALUATION header");
    let hover_pt = item_pos.expect("Autoexertion Support row");
    // Card top is 14px above STASH VALUATION text; card bottom is within screen bottom margin
    let card_top_approx = hdr_r.top() - 18.0;
    let card_bottom_approx = sz.y - 6.0;

    // Prime hover, fast-forward past 3s hold, and let convergence settle over 4 frames
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
            events: vec![egui::Event::PointerMoved(hover_pt)],
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.render_inventory(ui, &state);
            });
        },
    );
    assert!(app.stash_hover_key.is_some());
    app.stash_hover_since = Instant::now() - Duration::from_millis(3500);

    let mut last_out = None;
    for _ in 0..4 {
        last_out = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                events: vec![egui::Event::PointerMoved(hover_pt)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.render_inventory(ui, &state);
                });
            },
        ));
    }
    let final_out = last_out.unwrap();

    let mut tip_union = egui::Rect::NOTHING;
    let mut saw_footer = false;
    let mut saw_corrupted = false;
    for cs in &final_out.shapes {
        if let egui::Shape::Text(t) = &cs.shape {
            let txt = t.galley.text().trim();
            if txt == "Tab: Gems  |  Skill Gem" {
                saw_footer = true;
                tip_union = tip_union.union(cs.shape.visual_bounding_rect());
            } else if txt == "Corrupted" {
                saw_corrupted = true;
                tip_union = tip_union.union(cs.shape.visual_bounding_rect());
            } else if txt == "Autoexertion Support"
                && cs.shape.visual_bounding_rect().left() > hover_pt.x
            {
                tip_union = tip_union.union(cs.shape.visual_bounding_rect());
            }
        }
    }
    assert!(
        saw_footer && saw_corrupted,
        "Entire tall hybrid gem tooltip (including Corrupted + valuation footer) must render"
    );
    assert!(
        app.stash_hover_width > 420.0,
        "Tall hybrid gem tooltip must expand horizontally like Character tab; width={}",
        app.stash_hover_width
    );
    assert!(
        tip_union.top() >= card_top_approx && tip_union.bottom() <= card_bottom_approx,
        "Stash tooltip must stay strictly inside STASH VALUATION card ({card_top_approx}..={card_bottom_approx}); got {tip_union:?} (size={:?}, scale={})",
        app.stash_hover_size,
        app.stash_hover_scale
    );
}

#[test]
fn in_app_update_pill_and_modal_render_for_available_and_restart_states() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);
    let mut app = make_test_app();
    app.active_tab = NavTab::Settings;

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
    let collect_texts = |out: &egui::FullOutput| -> Vec<String> {
        let mut texts = Vec::new();
        for s in &out.shapes {
            walk_shape_texts(&s.shape, &mut texts);
        }
        texts
    };

    let sample_info = crate::updater::AvailableUpdateInfo {
        version: "9.9.9".to_string(),
        tag: "v9.9.9".to_string(),
        title: "AV-Safe Release Updates".to_string(),
        published_at: "2026-12-11T12:00:00Z".to_string(),
        release_url: "https://github.com/dwea0935/PoE-Wealth/releases/tag/v9.9.9".to_string(),
        checksums_url: "https://github.com/dwea0935/PoE-Wealth/releases/download/v9.9.9/SHA256SUMS.txt".to_string(),
        highlights: vec!["Added AV-safe WinGet and Linux atomic updates.".to_string()],
        windows_url: "https://github.com/dwea0935/PoE-Wealth/releases/download/v9.9.9/poe-wealth-windows-x86_64.zip".to_string(),
        windows_sha256: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string()),
        windows_exe_sha256: Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string()),
        linux_url: "https://github.com/dwea0935/PoE-Wealth/releases/download/v9.9.9/poe-wealth-linux-x86_64.tar.gz".to_string(),
        linux_sha256: Some("cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".to_string()),
        linux_bin_sha256: Some("dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd".to_string()),
    };

    app.handle.state.lock().update_status =
        crate::updater::UpdateInstallStatus::Available(Box::new(sample_info));
    app.update_modal_open = true;

    let sz = Vec2::new(1280.0, 760.0);
    let run_once = |app: &mut PoeWealthApp, t: f64| -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                time: Some(t),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, sz)),
                ..Default::default()
            },
            |ctx| {
                let state = app.handle.state.lock().clone();
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| app.render_settings(ui, &state));
                if app.update_modal_open {
                    app.render_update_modal(ctx, &state);
                }
            },
        )
    };
    let _ = run_once(&mut app, 1.0);
    let out_avail = run_once(&mut app, 1.1);
    let texts_avail = collect_texts(&out_avail);
    assert!(texts_avail.iter().any(|s| s == "Update v9.9.9"));
    assert!(texts_avail.iter().any(|s| s == "APP UPDATES"));
    assert!(texts_avail.iter().any(|s| s.contains("UPDATE AVAILABLE")));
    #[cfg(target_os = "linux")]
    assert!(texts_avail.iter().any(|s| s == "Install Update (Atomic)"));
    #[cfg(not(target_os = "linux"))]
    {
        assert!(texts_avail.iter().any(|s| s == "winget upgrade Dwea.PoEWealth"));
        assert!(texts_avail.iter().any(|s| s == "Download v9.9.9 (Browser)"));
    }

    app.handle.state.lock().update_status =
        crate::updater::UpdateInstallStatus::ReadyToRestart {
            version: "9.9.9".to_string(),
            exe_path: std::path::PathBuf::from("/tmp/poe-wealth"),
        };
    let _ = run_once(&mut app, 1.2);
    let out_ready = run_once(&mut app, 1.3);
    let texts_ready = collect_texts(&out_ready);
    assert!(texts_ready.iter().any(|s| s == "Restart v9.9.9"));
    assert!(texts_ready.iter().any(|s| s.contains("Updated to v9.9.9")));
    #[cfg(target_os = "linux")]
    assert!(texts_ready.iter().any(|s| s == "Restart Now"));

    // Top-right status bar also displays clickable update notifications when Auto-check is ON
    app.handle.state.lock().config.auto_check_updates = true;
    app.handle.state.lock().busy_message = None;
    app.handle.state.lock().sync_progress = None;
    app.handle.state.lock().last_error = None;
    app.update_modal_open = false;
    let state_auto = app.handle.state.lock().clone();
    let out_status = ctx.run(
        egui::RawInput {
            time: Some(3.0),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1360.0, 860.0))),
            ..Default::default()
        },
        |ctx| {
            app.render_top_panels(ctx, &state_auto);
        },
    );
    let status_texts = collect_texts(&out_status);
    assert!(
        status_texts
            .iter()
            .any(|s| s.contains("Update v9.9.9 ready!")),
        "Top-right status bar must display update-ready notification; saw: {status_texts:?}"
    );
}

#[test]
fn cyrillic_and_ukrainian_glyphs_have_full_coverage_across_all_font_families() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);

    let mut chars: std::collections::BTreeSet<char> =
        crate::i18n::all_locale_unique_chars().into_iter().collect();
    for ch in "АБВГҐДЕЄЖЗИІЇЙКЛМНОПРСТУФХЦЧШЩЬЮЯабвгґдеєжзиіїйклмнопрстуфхцчшщьюяЁёЪъЫыЭэ".chars() {
        chars.insert(ch);
    }

    let families = [
        ("Proportional", egui::FontFamily::Proportional),
        ("Monospace", egui::FontFamily::Monospace),
        ("SemiBold", egui::FontFamily::Name("SemiBold".into())),
        ("Italic", egui::FontFamily::Name("Italic".into())),
        ("MonoBold", egui::FontFamily::Name("MonoBold".into())),
        ("PoeRegular", egui::FontFamily::Name("PoeRegular".into())),
        ("PoeBold", egui::FontFamily::Name("PoeBold".into())),
        ("PoeItalic", egui::FontFamily::Name("PoeItalic".into())),
        ("PoeSmallCaps", egui::FontFamily::Name("PoeSmallCaps".into())),
    ];

    let mut missing: Vec<String> = Vec::new();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(640.0, 480.0))),
            ..Default::default()
        },
        |ctx| {
            ctx.fonts(|fonts| {
                for (fam_name, fam) in &families {
                    let fid = FontId::new(14.0, fam.clone());
                    for &ch in &chars {
                        if ch.is_whitespace() || ch == '\u{feff}' {
                            continue;
                        }
                        if !fonts.has_glyph(&fid, ch) {
                            missing.push(format!("{fam_name}: '{}' (U+{:04X})", ch, ch as u32));
                        }
                    }
                }
            });
        },
    );

    assert!(
        missing.is_empty(),
        "Missing glyphs across installed font fallback chains ({} missing): {:?}",
        missing.len(),
        missing.iter().take(25).collect::<Vec<_>>()
    );
}

#[test]
fn localization_renders_all_tabs_and_modals_in_en_uk_ru_and_switches_live() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);
    let mut app = make_test_app();
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    app.handle.cmd_tx = cmd_tx;

    fn walk_texts_with_rects(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().trim().to_string(), shape.visual_bounding_rect()));
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    walk_texts_with_rects(ch, out);
                }
            }
            _ => {}
        }
    }
    let collect = |out: &egui::FullOutput| -> Vec<(String, egui::Rect)> {
        let mut items = Vec::new();
        for cs in &out.shapes {
            walk_texts_with_rects(&cs.shape, &mut items);
        }
        items
    };

    let min_sz = Vec2::new(1024.0, 680.0);
    let mut frame_t = 1.0_f64;
    let mut render_frame = |app: &mut PoeWealthApp, events: Vec<egui::Event>| -> egui::FullOutput {
        frame_t += 0.05;
        ctx.run(
            egui::RawInput {
                time: Some(frame_t),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, min_sz)),
                events,
                ..Default::default()
            },
            |ctx| {
                let state = app.handle.state.lock().clone();
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| match app.game_mode {
                    GameMode::Poe1 => match app.active_tab {
                        NavTab::Overview => app.render_overview(ui, &state),
                        NavTab::Goals => app.render_goals(ui, &state),
                        NavTab::Inventory => app.render_inventory(ui, &state),
                        NavTab::Snapshots => app.render_snapshots(ui, &state),
                        NavTab::Character => app.render_character(ui, &state),
                        NavTab::Settings => app.render_settings(ui, &state),
                    },
                    GameMode::Poe2 => match app.active_tab {
                        NavTab::Overview => app.render_poe2_overview(ui, &state),
                        NavTab::Goals => app.render_goals(ui, &state),
                        NavTab::Inventory => app.render_poe2_inventory(ui, &state),
                        NavTab::Snapshots => app.render_poe2_snapshots(ui, &state),
                        NavTab::Character => app.render_poe2_character(ui, state.config.language),
                        NavTab::Settings => app.render_poe2_settings(ui, &state),
                    },
                });
                if app.privacy_open {
                    app.render_privacy_modal(ctx);
                }
                if app.credits_open {
                    app.render_credits_modal(ctx);
                }
                if app.update_modal_open {
                    app.render_update_modal(ctx, &state);
                }
            },
        )
    };

    let all_tabs = [
        NavTab::Overview,
        NavTab::Goals,
        NavTab::Inventory,
        NavTab::Snapshots,
        NavTab::Character,
        NavTab::Settings,
    ];

    for (lang, expect_stash, expect_snapshots, expect_settings) in [
        (AppLanguage::English, "Stash", "Snapshots", "Settings"),
        (AppLanguage::Ukrainian, "Сховище", "Інтервали", "Налаштування"),
        (AppLanguage::Russian, "Тайник", "Интервалы", "Настройки"),
    ] {
        app.handle.state.lock().config.language = lang;
        app.draft_cfg.language = lang;

        // PoE 1: render every tab at MIN_WINDOW without panic and verify localized nav labels
        app.game_mode = GameMode::Poe1;
        for tab in all_tabs {
            app.active_tab = tab;
            let out = render_frame(&mut app, vec![]);
            let texts = collect(&out);
            assert!(
                texts.iter().any(|(s, _)| s == expect_stash),
                "PoE 1 {tab:?} in {lang:?} missing localized Stash nav label {expect_stash:?}"
            );
            assert!(
                texts.iter().any(|(s, _)| s == expect_snapshots),
                "PoE 1 {tab:?} in {lang:?} missing localized Snapshots nav label {expect_snapshots:?}"
            );
            assert!(
                texts.iter().any(|(s, _)| s == expect_settings),
                "PoE 1 {tab:?} in {lang:?} missing localized Settings nav label {expect_settings:?}"
            );
        }

        // PoE 2: render all tabs including Stash consent gate with localized consent phrase
        app.game_mode = GameMode::Poe2;
        app.handle.state.lock().screenshot_consent = None;
        for tab in [
            NavTab::Overview,
            NavTab::Goals,
            NavTab::Inventory,
            NavTab::Snapshots,
            NavTab::Settings,
        ] {
            app.active_tab = tab;
            let out = render_frame(&mut app, vec![]);
            let texts = collect(&out);
            if tab == NavTab::Inventory {
                let phrase = crate::i18n::screenshot_consent_phrase(lang);
                assert!(
                    crate::config::screenshot_consent_matches(phrase),
                    "Localized consent phrase for {lang:?} must be accepted by screenshot_consent_matches"
                );
                assert!(
                    texts.iter().any(|(s, _)| s == phrase),
                    "PoE 2 Stash consent gate in {lang:?} must display localized phrase {phrase:?}"
                );
            }
        }

        // Modals: Privacy Policy, Code Signing, Credits, Update modal
        app.game_mode = GameMode::Poe1;
        app.active_tab = NavTab::Settings;
        app.privacy_open = true;
        app.policy_tab = PolicyTab::Privacy;
        let _ = render_frame(&mut app, vec![]);
        let out_priv = render_frame(&mut app, vec![]);
        let priv_texts = collect(&out_priv);
        assert!(
            priv_texts
                .iter()
                .any(|(s, _)| s == t(lang, "policy.privacy.title")),
            "Privacy Policy modal missing localized title in {lang:?}"
        );
        app.policy_tab = PolicyTab::CodeSigning;
        let _ = render_frame(&mut app, vec![]);
        let out_sign = render_frame(&mut app, vec![]);
        let sign_texts = collect(&out_sign);
        assert!(
            sign_texts
                .iter()
                .any(|(s, _)| s == t(lang, "policy.signing.title")),
            "Code Signing modal missing localized title in {lang:?}"
        );
        app.privacy_open = false;

        app.credits_open = true;
        let _ = render_frame(&mut app, vec![]);
        let _ = render_frame(&mut app, vec![]);
        let out_cred = render_frame(&mut app, vec![]);
        let cred_texts = collect(&out_cred);
        let cred_title_r = cred_texts
            .iter()
            .find(|(s, _)| s == t(lang, "modals.credits_title"))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Credits modal missing localized title in {lang:?}"));
        assert!(
            cred_title_r.min.y >= 10.0 && cred_title_r.max.y <= min_sz.y,
            "Credits modal title {cred_title_r:?} must stay strictly inside 1024x680 viewport in {lang:?}"
        );
        app.credits_open = false;

        app.update_modal_open = true;
        let _ = render_frame(&mut app, vec![]);
        let out_upd = render_frame(&mut app, vec![]);
        let upd_texts = collect(&out_upd);
        assert!(
            upd_texts
                .iter()
                .any(|(s, _)| s == t(lang, "updater.title")),
            "Update modal missing localized title in {lang:?}"
        );
        app.update_modal_open = false;
    }

    // Live click test 1: Click "Українська" in PoE 1 Settings -> emits SetLanguage(Ukrainian)
    app.handle.state.lock().config.language = AppLanguage::English;
    app.draft_cfg.language = AppLanguage::English;
    app.game_mode = GameMode::Poe1;
    app.active_tab = NavTab::Settings;
    let _ = render_frame(&mut app, vec![]);
    let out_set1 = render_frame(&mut app, vec![]);
    let uk_pos = collect(&out_set1)
        .into_iter()
        .find(|(s, _)| s == "Українська")
        .map(|(_, r)| r.center())
        .expect("PoE 1 Settings must render Українська language button");
    let _ = render_frame(&mut app, vec![egui::Event::PointerMoved(uk_pos)]);
    let _ = render_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(uk_pos),
            egui::Event::PointerButton {
                pos: uk_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = render_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(uk_pos),
            egui::Event::PointerButton {
                pos: uk_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let mut saw_uk_cmd = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if matches!(cmd, TrackerCommand::SetLanguage(AppLanguage::Ukrainian)) {
            saw_uk_cmd = true;
        }
    }
    assert!(
        saw_uk_cmd,
        "Clicking Українська in PoE 1 Settings must emit TrackerCommand::SetLanguage(Ukrainian)"
    );

    // Live click test 2: Click "Русский" in PoE 2 Settings -> emits SetLanguage(Russian)
    app.handle.state.lock().config.language = AppLanguage::Ukrainian;
    app.draft_cfg.language = AppLanguage::Ukrainian;
    app.game_mode = GameMode::Poe2;
    app.active_tab = NavTab::Settings;
    let _ = render_frame(&mut app, vec![]);
    let out_set2 = render_frame(&mut app, vec![]);
    let ru_pos = collect(&out_set2)
        .into_iter()
        .find(|(s, _)| s == "Русский")
        .map(|(_, r)| r.center())
        .expect("PoE 2 Settings must render Русский language button");
    let _ = render_frame(&mut app, vec![egui::Event::PointerMoved(ru_pos)]);
    let _ = render_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(ru_pos),
            egui::Event::PointerButton {
                pos: ru_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = render_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(ru_pos),
            egui::Event::PointerButton {
                pos: ru_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let mut saw_ru_cmd = false;
    while let Ok(cmd) = cmd_rx.try_recv() {
        if matches!(cmd, TrackerCommand::SetLanguage(AppLanguage::Russian)) {
            saw_ru_cmd = true;
        }
    }
    assert!(
        saw_ru_cmd,
        "Clicking Русский in PoE 2 Settings must emit TrackerCommand::SetLanguage(Russian)"
    );
}

#[test]
fn poe2_virtual_tabs_header_never_overlaps_in_en_uk_ru() {
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);
    let mut app = make_test_app();
    app.game_mode = GameMode::Poe2;
    app.active_tab = NavTab::Inventory;

    {
        let mut st = app.handle.state.lock();
        st.screenshot_consent = Some(crate::config::ScreenshotConsent {
            schema_version: 1,
            accepted: true,
            statement: crate::config::SCREENSHOT_CONSENT_PHRASE.to_string(),
            accepted_at: "2026-12-10T22:00:00Z".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            scope: "local_user_provided_screenshots_only".to_string(),
            screen_capture_allowed: true,
        });
        st.poe2_tabs = std::sync::Arc::new(vec![
            crate::db::Poe2VirtualTab {
                id: "t1".to_string(),
                league: "Standard".to_string(),
                name: "Currency".to_string(),
                tab_kind: "Currency".to_string(),
                included: true,
                sort_order: 0,
                last_scanned_at: None,
            },
            crate::db::Poe2VirtualTab {
                id: "t2".to_string(),
                league: "Standard".to_string(),
                name: "Socketables".to_string(),
                tab_kind: "Socketables".to_string(),
                included: true,
                sort_order: 1,
                last_scanned_at: None,
            },
            crate::db::Poe2VirtualTab {
                id: "t3".to_string(),
                league: "Standard".to_string(),
                name: "Delirium".to_string(),
                tab_kind: "Delirium".to_string(),
                included: true,
                sort_order: 2,
                last_scanned_at: None,
            },
        ]);
    }

    fn walk_texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().trim().to_string(), shape.visual_bounding_rect()));
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    walk_texts(ch, out);
                }
            }
            _ => {}
        }
    }

    let min_sz = Vec2::new(1024.0, 680.0);
    for (idx, lang) in AppLanguage::ALL.iter().copied().enumerate() {
        app.handle.state.lock().config.language = lang;
        app.draft_cfg.language = lang;
        let out = ctx.run(
            egui::RawInput {
                time: Some(2.0 + idx as f64 * 0.1),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, min_sz)),
                ..Default::default()
            },
            |ctx| {
                let state = app.handle.state.lock().clone();
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default()
                    .show(ctx, |ui| app.render_poe2_inventory(ui, &state));
            },
        );
        let mut texts = Vec::new();
        for cs in &out.shapes {
            walk_texts(&cs.shape, &mut texts);
        }
        let expected_title = tf(lang, "poe2.virtual_tabs", &[("inc", "3"), ("tot", "3")]);
        let expected_all = t(lang, "common.all");
        let expected_new = t(lang, "poe2.new_tab_btn");

        let title_r = texts
            .iter()
            .find(|(s, _)| s == &expected_title)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing virtual tabs title {expected_title:?} in {lang:?}"));
        let all_r = texts
            .iter()
            .find(|(s, r)| s == expected_all && r.left() < 260.0)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing All button {expected_all:?} in {lang:?}"));
        let new_r = texts
            .iter()
            .find(|(s, r)| s == expected_new && r.left() < 260.0)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing + New button {expected_new:?} in {lang:?}"));

        assert!(
            !title_r.intersects(all_r),
            "Virtual tabs header {title_r:?} must not overlap All button {all_r:?} in {lang:?}"
        );
        assert!(
            !title_r.intersects(new_r),
            "Virtual tabs header {title_r:?} must not overlap + New button {new_r:?} in {lang:?}"
        );
        assert!(
            !all_r.intersects(new_r),
            "All button {all_r:?} must not overlap + New button {new_r:?} in {lang:?}"
        );
    }
}

#[test]
fn poe1_stash_clear_button_english_categories_status_banner_and_zero_gain_eta_work() {
    use std::sync::Arc;

    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);
    let mut app = make_test_app();
    app.game_mode = GameMode::Poe1;
    app.active_tab = NavTab::Inventory;

    {
        let mut st = app.handle.state.lock();
        st.config.tracked_tab_ids = vec!["tab1".to_string()];
        st.busy_message = None;
        st.sync_progress = None;
        st.last_error = None;
        st.status_banner =
            "Synced 46436 Covens prices from poe.ninja (1 div = 245.2c)".to_string();
        st.stash_tabs = Arc::new(vec![crate::poe_api::StashTabMeta {
            id: "tab1".to_string(),
            name: "Currency".to_string(),
            index: 0,
            tab_type: "CurrencyStash".to_string(),
            colour: Some(crate::poe_api::TabColour {
                r: 200,
                g: 160,
                b: 80,
            }),
            hidden: false,
        }]);
        st.tab_item_counts = Arc::new(HashMap::from([("tab1".to_string(), 12usize)]));
        let mk_item = |name: &str, category: &str, total_chaos: f64| crate::tracker::PricedItemRow {
            name: name.to_string(),
            base_type: name.to_string(),
            category: category.to_string(),
            source_tab: "Currency".to_string(),
            tab_id: "tab1".to_string(),
            quantity: 1,
            unit_chaos: total_chaos,
            total_chaos,
            change_7d_pct: None,
            sparkline: Vec::new(),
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
        };
        st.items = Arc::new(vec![
            mk_item("Divine Orb", "Currency", 245.0),
            mk_item("Coven Heart", "Viscera", 500.0),
        ]);
        let now = Utc::now();
        st.net_worth_history = Arc::new(vec![
            crate::tracker::NetWorthPoint {
                timestamp: now - chrono::Duration::minutes(40),
                total_chaos: 10_000.0,
                divine_chaos: 245.0,
                stash_chaos: 10_000.0,
                backpack_chaos: 0.0,
                item_count: 10,
            },
            crate::tracker::NetWorthPoint {
                timestamp: now,
                total_chaos: 10_000.0,
                divine_chaos: 245.0,
                stash_chaos: 10_000.0,
                backpack_chaos: 0.0,
                item_count: 10,
            },
        ]);
        st.total_chaos = 10_000.0;
        st.hourly_rate_chaos = 0.0;
        st.goals = Arc::new(vec![TrackedGoal {
            id: 1,
            league: "Covens".to_string(),
            name: "Original Sin".to_string(),
            variant: String::new(),
            raw_category: "UniqueAccessory".to_string(),
            target_qty: 1,
            is_active_goal: true,
            notify_on_reach: false,
            notified_reached: false,
            added_at: now,
            icon: String::new(),
            base_type: "Amethyst Ring".to_string(),
            level_required: Some(52),
            item_class: 3,
            properties: Vec::new(),
            enchant_mods: Vec::new(),
            implicit_mods: Vec::new(),
            explicit_mods: Vec::new(),
            mutated_mods: Vec::new(),
            sec_descr: String::new(),
            corrupted: false,
            flavour_text: String::new(),
            description: String::new(),
            tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
            listing_count: 12,
            last_unit_chaos: 450_000.0,
            history: Vec::new(),
        }]);
    }

    fn walk_texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().trim().to_string(), shape.visual_bounding_rect()));
            }
            egui::Shape::Vec(v) => {
                for ch in v {
                    walk_texts(ch, out);
                }
            }
            _ => {}
        }
    }

    let min_sz = Vec2::new(1024.0, 680.0);
    for (idx, &lang) in AppLanguage::ALL.iter().enumerate() {
        app.handle.state.lock().config.language = lang;
        app.draft_cfg.language = lang;
        let state = app.handle.state.lock().clone();

        // 1. Stash tab: 3 rail buttons fit inside left rail without clipping/overlap, categories stay English, header status is localized
        let out = ctx.run(
            egui::RawInput {
                time: Some(3.0 + idx as f64 * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, min_sz)),
                ..Default::default()
            },
            |ctx| {
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| app.render_inventory(ui, &state));
            },
        );
        let mut texts = Vec::new();
        for cs in &out.shapes {
            walk_texts(&cs.shape, &mut texts);
        }
        let all_lbl = t(lang, "common.all");
        let ne_lbl = t(lang, "stash.non_empty");
        let clr_lbl = t(lang, "stash.clear_all");
        let all_r = texts
            .iter()
            .find(|(s, r)| s == all_lbl && r.left() < 260.0)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing All button {all_lbl:?} in {lang:?}"));
        let ne_r = texts
            .iter()
            .find(|(s, r)| s == ne_lbl && r.left() < 260.0)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing Non-empty button {ne_lbl:?} in {lang:?}"));
        let clr_r = texts
            .iter()
            .find(|(s, r)| s == clr_lbl && r.left() < 260.0)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("Missing Clear button {clr_lbl:?} in {lang:?}"));
        assert!(
            all_r.right() < ne_r.left() && ne_r.right() < clr_r.left(),
            "Stash rail buttons must not overlap in {lang:?}: all={all_r:?} ne={ne_r:?} clr={clr_r:?}"
        );
        assert!(
            clr_r.right() <= 258.0,
            "Stash Clear button {clr_r:?} must fit inside the left rail in {lang:?}"
        );
        assert!(
            texts.iter().any(|(s, _)| s == "Viscera"),
            "PoE item category 'Viscera' must stay in English in {lang:?}"
        );
        let expected_banner = crate::i18n::localize_status_banner(lang, &state.status_banner);
        let banner_prefix: String = expected_banner.chars().take(20).collect();
        assert!(
            texts.iter().any(|(s, _)| s.starts_with(&banner_prefix)),
            "Top-right status banner must be localized in {lang:?}; expected prefix {banner_prefix:?}"
        );

        // 2. Goals tab: 2+ flat snapshots show localized NoRecentGain instead of English basis text
        app.selected_goal_id = Some(1);
        let gout = ctx.run(
            egui::RawInput {
                time: Some(3.1 + idx as f64 * 0.2),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, min_sz)),
                ..Default::default()
            },
            |ctx| {
                app.render_top_panels(ctx, &state);
                egui::CentralPanel::default().show(ctx, |ui| app.render_goals(ui, &state));
            },
        );
        let mut gtexts = Vec::new();
        for cs in &gout.shapes {
            walk_texts(&cs.shape, &mut gtexts);
        }
        assert!(
            gtexts.iter().any(|(s, _)| s == t(lang, "goals.eta_no_gain")),
            "Goals card must show localized NoRecentGain in {lang:?}"
        );
        assert!(
            gtexts
                .iter()
                .any(|(s, _)| s == t(lang, "goals.basis_no_recent_gain")),
            "Goals basis label must be localized in {lang:?}"
        );
        if lang != AppLanguage::English {
            assert!(
                !gtexts
                    .iter()
                    .any(|(s, _)| s.contains("Need 2+ positive snapshots")),
                "Must never leak untranslated English ETA basis string in {lang:?}"
            );
        }
    }
}
