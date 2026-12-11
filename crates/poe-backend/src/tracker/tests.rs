use super::*;
use crate::db::WealthDb;
use crate::goals::TrackedGoal;
use crate::poe2_pricing::Poe2PriceTable;
use crate::poe_api::{ItemTooltipData, NormalizedItem};
use crate::pricing::{PriceEntry, PriceTable};
use crate::trade_pricing::UniqueRollIndex;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn economy_snapshot_diff_computes_exact_gains_spends_and_ignores_backpack() {
    let make_row = |name: &str, cat: &str, tab: &str, qty: u32, unit: f64| PricedItemRow {
        name: name.into(),
        base_type: name.into(),
        category: cat.into(),
        source_tab: tab.into(),
        tab_id: tab.into(),
        quantity: qty,
        unit_chaos: unit,
        total_chaos: unit * qty as f64,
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
        tooltip: ItemTooltipData::default(),
    };

    let before_rows = vec![
        make_row("Divine Orb", "Currency", "Currency", 10, 190.0),
        make_row("Chaos Orb", "Currency", "Currency", 200, 1.0),
        make_row("Vaal Orb", "Currency", "Currency", 50, 2.0),
        // Backpack items must be excluded from snapshot baseline to avoid double-counting
        make_row("Divine Orb", "Currency", "Backpack", 5, 190.0),
    ];
    let after_rows = vec![
        make_row("Divine Orb", "Currency", "Currency", 12, 190.0),
        make_row("Chaos Orb", "Currency", "Currency", 240, 1.0),
        make_row("Vaal Orb", "Currency", "Currency", 45, 2.0),
        make_row("Faceted Fossil", "Delve", "Delve", 2, 215.0),
        make_row("Divine Orb", "Currency", "Backpack", 1, 190.0),
    ];

    let prev = build_economy_baseline(&before_rows);
    let curr = build_economy_baseline(&after_rows);
    assert_eq!(prev["divine orb|Currency"].quantity, 10);
    assert_eq!(curr["divine orb|Currency"].quantity, 12);

    let deltas = diff_economy_snapshots(&prev, &curr, 1.0);
    assert_eq!(deltas.len(), 4);
    assert_eq!(deltas[0].name, "Faceted Fossil");
    assert_eq!(deltas[0].quantity, 2);
    assert_eq!(deltas[1].name, "Divine Orb");
    assert_eq!(deltas[1].quantity, 2);
    assert_eq!(deltas[2].name, "Chaos Orb");
    assert_eq!(deltas[2].quantity, 40);
    assert_eq!(deltas[3].name, "Vaal Orb");
    assert_eq!(deltas[3].quantity, -5);
    assert!((deltas[3].total_chaos - (-10.0)).abs() < 0.01);
    let net: f64 = deltas.iter().map(|d| d.total_chaos).sum();
    assert!((net - (430.0 + 380.0 + 40.0 - 10.0)).abs() < 0.01);

    // Verify withdrawing currency from stash into backpack never double-counts global net worth
    let mut prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "divine orb".into(),
        vec![PriceEntry {
            name: "Divine Orb".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 190.0,
            change_7d_pct: Some(5.0),
            sparkline: vec![0.0; 7],
        }],
    );
    let make_item = |name: &str, qty: u32, inv: &str, tab: &str| NormalizedItem {
        id: format!("{name}-{qty}"),
        display_name: name.into(),
        base_type: name.into(),
        stack_size: qty,
        frame_type: 5,
        ilvl: 0,
        corrupted: false,
        identified: true,
        links: 0,
        gem_level: None,
        gem_quality: None,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: inv.into(),
        source_tab: tab.into(),
        tab_id: tab.into(),
        icon: String::new(),
        tooltip: ItemTooltipData::default(),
    };
    let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
    st.prices = Arc::new(prices);
    let stash = vec![make_item("Divine Orb", 10, "", "Currency")];
    recompute_valuation(&mut st, &stash);
    assert!((st.stash_chaos - 1900.0).abs() < 0.01);
    assert_eq!(st.backpack_chaos, 0.0);
    assert!((st.total_chaos - 1900.0).abs() < 0.01);
}

#[test]
fn session_recomputes_live_across_snapshot_add_delete_and_reset() {
    let now = Utc::now();
    let mk = |id: i64, mins_ago: i64, total: f64| EconomySnapshot {
        id,
        timestamp: now - chrono::Duration::minutes(mins_ago),
        duration_secs: 600,
        total_chaos: total,
        delta_chaos: 0.0,
        divine_chaos: 190.0,
        stash_chaos: total,
        backpack_chaos: 0.0,
        item_count: 10,
        trigger_kind: "manual".into(),
        archive_tier: 0,
        flow_count: 0,
        price_count: 0,
        deltas: Vec::new(),
        price_deltas: Vec::new(),
        build_character: String::new(),
        build_chaos: 0.0,
        build_delta_chaos: 0.0,
        gear_chaos: 0.0,
        gems_chaos: 0.0,
        gear_events: Vec::new(),
    };

    let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
    Arc::make_mut(&mut st.prices).divine_chaos = 190.0;
    st.snapshots = Arc::new(vec![
        mk(1, 90, 1000.0),
        mk(2, 60, 1380.0),
        mk(3, 30, 1570.0),
    ]);

    // Auto-detected play session anchors at snapshot 1 (90m ago -> 30m ago = 1h span, +570c = +3 div/hr)
    let (anchor_ts, anchor_base) = detect_active_session_anchor(&st.snapshots, now);
    st.session_started_at = anchor_ts;
    st.session_baseline_chaos = anchor_base;
    recompute_session_from_snapshots(&mut st);
    assert!((st.session_profit_chaos - 570.0).abs() < 0.01);
    assert_eq!(st.session_elapsed_secs, 3600);
    assert!((st.session_div_per_hour() - 3.0).abs() < 0.01);

    // Adding a new snapshot immediately updates Session profit & div/hr in lockstep
    Arc::make_mut(&mut st.snapshots).push(mk(4, 0, 1950.0));
    recompute_session_from_snapshots(&mut st);
    assert!((st.session_profit_chaos - 950.0).abs() < 0.01);
    assert_eq!(st.session_elapsed_secs, 5400);

    // Deleting the oldest snapshot re-anchors cleanly to snapshot 2 (1380 -> 1950 = +570c / 1h = 3 div/hr)
    Arc::make_mut(&mut st.snapshots).remove(0);
    recompute_session_from_snapshots(&mut st);
    assert!((st.session_profit_chaos - 570.0).abs() < 0.01);
    assert_eq!(st.session_elapsed_secs, 3600);

    // Reset Session zeroes profit & elapsed until a new snapshot arrives
    st.session_started_at = now + chrono::Duration::seconds(1);
    st.session_baseline_chaos = 1950.0;
    recompute_session_from_snapshots(&mut st);
    assert_eq!(st.session_profit_chaos, 0.0);
    assert_eq!(st.session_elapsed_secs, 0);
    assert_eq!(st.session_div_per_hour(), 0.0);
}

#[test]
fn hourly_rate_normalizes_short_snapshots_slides_60m_and_ignores_price_swings() {
    let now = Utc::now();
    let mk_snap = |id: i64,
                   mins_ago: i64,
                   total_chaos: f64,
                   delta_chaos: f64,
                   flow: Vec<SnapshotItemDelta>,
                   prices: Vec<SnapshotPriceDelta>| EconomySnapshot {
        id,
        timestamp: now - chrono::Duration::minutes(mins_ago),
        duration_secs: 0,
        total_chaos,
        delta_chaos,
        divine_chaos: 190.0,
        stash_chaos: total_chaos,
        backpack_chaos: 0.0,
        item_count: 10,
        trigger_kind: "manual".into(),
        archive_tier: 0,
        flow_count: flow.len(),
        price_count: prices.len(),
        deltas: flow,
        price_deltas: prices,
        build_character: String::new(),
        build_chaos: 0.0,
        build_delta_chaos: 0.0,
        gear_chaos: 0.0,
        gems_chaos: 0.0,
        gear_events: Vec::new(),
    };

    let mut st = TrackerHandle::dummy_for_test().state.lock().clone();
    Arc::make_mut(&mut st.prices).divine_chaos = 190.0;

    // 1. Short 3-minute snapshot (+190c = +1 div): normalized over 1h -> 1.00 div/hr (NEVER +20.00 div/hr!)
    st.snapshots = Arc::new(vec![
        mk_snap(1, 3, 1000.0, 0.0, Vec::new(), Vec::new()),
        mk_snap(
            2,
            0,
            1190.0,
            190.0,
            vec![SnapshotItemDelta {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                quantity: 1,
                unit_chaos: 190.0,
                total_chaos: 190.0,
                icon: String::new(),
            }],
            Vec::new(),
        ),
    ]);
    st.session_started_at = st.snapshots[0].timestamp;
    st.session_baseline_chaos = 1000.0;
    recompute_session_from_snapshots(&mut st);
    assert!(
        (st.session_div_per_hour() - 1.0).abs() < 0.01,
        "3-minute +1 div drop must normalize to 1.00 div/hr, got {}",
        st.session_div_per_hour()
    );

    // 2. Market repricing (+1900c price_deltas with zero physical item flow) -> 0.00 div/hr!
    st.snapshots = Arc::new(vec![
        mk_snap(1, 20, 1000.0, 0.0, Vec::new(), Vec::new()),
        mk_snap(
            2,
            0,
            2900.0,
            1900.0,
            Vec::new(),
            vec![SnapshotPriceDelta {
                name: "Mageblood".into(),
                category: "Unique".into(),
                quantity: 1,
                prev_unit_chaos: 1000.0,
                curr_unit_chaos: 2900.0,
                total_chaos: 1900.0,
                icon: String::new(),
            }],
        ),
    ]);
    st.session_started_at = st.snapshots[0].timestamp;
    st.session_baseline_chaos = 1000.0;
    recompute_session_from_snapshots(&mut st);
    assert_eq!(
        st.session_div_per_hour(),
        0.0,
        "Held-item poe.ninja price swings must not inflate div/hr"
    );

    // 3. Sliding 60-minute window: [90m -> 45m] +380c (+2 div), [45m -> 0m] +570c (+3 div)
    // Trailing 60m [60m -> 0m] captures (15/45)*2 div + 3 div = 3.6667 div/hr!
    st.snapshots = Arc::new(vec![
        mk_snap(1, 90, 1000.0, 0.0, Vec::new(), Vec::new()),
        mk_snap(2, 45, 1380.0, 380.0, Vec::new(), Vec::new()),
        mk_snap(3, 0, 1950.0, 570.0, Vec::new(), Vec::new()),
    ]);
    st.session_started_at = st.snapshots[0].timestamp;
    st.session_baseline_chaos = 1000.0;
    recompute_session_from_snapshots(&mut st);
    assert!(
        (st.session_div_per_hour() - (11.0 / 3.0)).abs() < 0.02,
        "Expected ~3.67 div/hr over trailing 60m window, got {}",
        st.session_div_per_hour()
    );
}

#[test]
fn raw_economy_baseline_ignores_poe_ninja_delisting_and_threshold_dips() {
    let mk_raw = |name: &str, qty: u32, frame_type: u8, tab: &str| NormalizedItem {
        id: format!("{name}-{tab}"),
        display_name: name.into(),
        base_type: name.into(),
        stack_size: qty,
        frame_type,
        ilvl: 0,
        corrupted: false,
        identified: true,
        links: 0,
        gem_level: None,
        gem_quality: None,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: String::new(),
        source_tab: tab.into(),
        tab_id: tab.into(),
        icon: String::new(),
        tooltip: ItemTooltipData::default(),
    };

    let mut prev_prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    for (name, cat, chaos) in [
        ("Loyalty", "DivinationCard", 1.94),
        ("The Master Artisan", "DivinationCard", 2.90),
        ("Chaos Orb", "Currency", 1.0),
        ("Divine Orb", "Currency", 190.0),
    ] {
        prev_prices.by_name.insert(
            name.to_ascii_lowercase(),
            vec![PriceEntry {
                name: name.into(),
                category: cat.into(),
                variant: String::new(),
                chaos,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
    }

    // Next price tick: poe.ninja drops low-volume `Loyalty` completely, and `The Master Artisan`
    // dips to 0.33c (below min_item_chaos = 1.0c). Neither card stack was touched in stash!
    let mut curr_prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    for (name, cat, chaos) in [
        ("The Master Artisan", "DivinationCard", 0.33),
        ("Chaos Orb", "Currency", 1.0),
        ("Divine Orb", "Currency", 190.0),
    ] {
        curr_prices.by_name.insert(
            name.to_ascii_lowercase(),
            vec![PriceEntry {
                name: name.into(),
                category: cat.into(),
                variant: String::new(),
                chaos,
                change_7d_pct: None,
                sparkline: Vec::new(),
            }],
        );
    }

    let prev_raw = vec![
        mk_raw("Loyalty", 8, 6, "Cards"),
        mk_raw("The Master Artisan", 1, 6, "Cards"),
        mk_raw("Chaos Orb", 100, 5, "Currency"),
        mk_raw("Divine Orb", 5, 5, "Currency"),
    ];
    // User farmed +41 Chaos and spent -1 Divine; untouched Divination Cards remain 8 & 1!
    let curr_raw = vec![
        mk_raw("Loyalty", 8, 6, "Cards"),
        mk_raw("The Master Artisan", 1, 6, "Cards"),
        mk_raw("Chaos Orb", 141, 5, "Currency"),
        mk_raw("Divine Orb", 4, 5, "Currency"),
    ];

    let prev_base = build_raw_economy_baseline(&prev_raw, &prev_prices);
    let curr_base = build_raw_economy_baseline(&curr_raw, &curr_prices);
    let deltas = diff_economy_snapshots(&prev_base, &curr_base, 1.0);

    assert!(
        !deltas.iter().any(|d| d.name == "Loyalty" || d.name == "The Master Artisan"),
        "Untouched Divination Cards must NEVER show up as lost when delisted or below threshold; got: {:?}",
        deltas
    );
    assert_eq!(deltas.len(), 2);
    assert_eq!(deltas[0].name, "Chaos Orb");
    assert_eq!(deltas[0].quantity, 41);
    assert_eq!(deltas[1].name, "Divine Orb");
    assert_eq!(deltas[1].quantity, -1);

    // Verify pure price shift on held items produces exact Price Changes with zero Item Flow
    let mut price_before = prev_base.clone();
    let mut price_after = prev_base.clone();
    price_before
        .get_mut("v2|divine orb|ft5")
        .unwrap()
        .unit_chaos = 190.9;
    price_after.get_mut("v2|divine orb|ft5").unwrap().unit_chaos = 190.5;
    price_before.get_mut("v2|divine orb|ft5").unwrap().quantity = 100;
    price_after.get_mut("v2|divine orb|ft5").unwrap().quantity = 100;
    assert!(diff_economy_snapshots(&price_before, &price_after, 1.0).is_empty());
    let p_changes = diff_economy_price_changes(&price_before, &price_after, 1.0);
    assert_eq!(p_changes.len(), 1);
    assert_eq!(p_changes[0].name, "Divine Orb");
    assert_eq!(p_changes[0].quantity, 100);
    assert!((p_changes[0].total_chaos - (-40.0)).abs() < 0.01);

    // Selling a Lv 1 Enlighten while still holding a Lv 4 Enlighten must report -30c Item Flow (never -2850c!)
    let mut gem_prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    gem_prices.by_name.insert(
        "enlighten support".into(),
        vec![
            PriceEntry {
                name: "Enlighten Support".into(),
                category: "SkillGem".into(),
                variant: "4".into(),
                chaos: 2850.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
            PriceEntry {
                name: "Enlighten Support".into(),
                category: "SkillGem".into(),
                variant: "1".into(),
                chaos: 30.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
        ],
    );
    let mut lv4 = mk_raw("Enlighten Support", 1, 4, "Gems");
    lv4.gem_level = Some(4);
    lv4.corrupted = true;
    let mut lv1 = mk_raw("Enlighten Support", 1, 4, "Gems");
    lv1.gem_level = Some(1);
    let before_gems = build_raw_economy_baseline(&[lv4.clone(), lv1], &gem_prices);
    let after_gems = build_raw_economy_baseline(&[lv4], &gem_prices);
    let gem_flow = diff_economy_snapshots(&before_gems, &after_gems, 1.0);
    assert_eq!(gem_flow.len(), 1);
    assert_eq!(gem_flow[0].quantity, -1);
    assert!((gem_flow[0].total_chaos - (-30.0)).abs() < 0.01);
    assert!(diff_economy_price_changes(&before_gems, &after_gems, 1.0).is_empty());
}

#[test]
fn recompute_valuation_separates_gem_qualities_and_viscera_implicit_mods() {
    let handle = TrackerHandle::dummy_for_test();
    let mut g = handle.state.lock().clone();
    g.config.min_item_chaos = 1.0;
    Arc::make_mut(&mut g.prices).by_name.insert(
        "penance brand of dissipation".into(),
        vec![
            PriceEntry {
                name: "Penance Brand of Dissipation".into(),
                category: "SkillGem".into(),
                variant: "20/20".into(),
                chaos: 190.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
            PriceEntry {
                name: "Penance Brand of Dissipation".into(),
                category: "SkillGem".into(),
                variant: "1/20".into(),
                chaos: 30.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
            PriceEntry {
                name: "Penance Brand of Dissipation".into(),
                category: "SkillGem".into(),
                variant: "1".into(),
                chaos: 8.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
        ],
    );
    Arc::make_mut(&mut g.prices).by_name.insert(
        "greater gemling torso".into(),
        vec![
            PriceEntry {
                name: "Greater Gemling Torso".into(),
                category: "Viscera".into(),
                variant: "#% increased Energy Shield from Equipped Body Armour".into(),
                chaos: 1905.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
            PriceEntry {
                name: "Greater Gemling Torso".into(),
                category: "Viscera".into(),
                variant: "#% increased Evasion Rating from Equipped Body Armour".into(),
                chaos: 4.0,
                change_7d_pct: None,
                sparkline: Vec::new(),
            },
        ],
    );

    let mk_item = |name: &str,
                   frame_type: u8,
                   lvl: Option<u8>,
                   qual: Option<u8>,
                   corr: bool,
                   imps: Vec<&str>,
                   tab: &str| NormalizedItem {
        id: "x".into(),
        display_name: name.into(),
        base_type: name.into(),
        stack_size: 1,
        frame_type,
        ilvl: 82,
        corrupted: corr,
        identified: true,
        links: 0,
        gem_level: lvl,
        gem_quality: qual,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: String::new(),
        source_tab: tab.into(),
        tab_id: tab.into(),
        icon: String::new(),
        tooltip: ItemTooltipData {
            implicit_mods: imps.into_iter().map(str::to_string).collect(),
            ..Default::default()
        },
    };

    let items = vec![
        mk_item(
            "Penance Brand of Dissipation",
            4,
            Some(20),
            Some(20),
            false,
            vec![],
            "Gems",
        ),
        mk_item(
            "Penance Brand of Dissipation",
            4,
            Some(19),
            Some(20),
            true,
            vec![],
            "Gems",
        ),
        mk_item(
            "Penance Brand of Dissipation",
            4,
            Some(1),
            None,
            false,
            vec![],
            "Gems",
        ),
        mk_item(
            "Greater Gemling Torso",
            15,
            None,
            None,
            false,
            vec!["18% increased Energy Shield from Equipped Body Armour"],
            "Viscera",
        ),
        mk_item(
            "Greater Gemling Torso",
            15,
            None,
            None,
            false,
            vec!["16% increased Evasion Rating from Equipped Body Armour"],
            "Viscera",
        ),
    ];

    recompute_valuation(&mut g, &items);
    assert_eq!(
        g.items.len(),
        5,
        "distinct gem qualities and Viscera mods must stay separate"
    );
    assert_eq!(g.items[0].name, "Greater Gemling Torso");
    assert_eq!(g.items[0].unit_chaos, 1905.0);
    assert_eq!(
        g.items[0].variant_label,
        "18% increased Energy Shield from Equipped Body Armour"
    );
    assert_eq!(g.items[0].effective_item_class(), 15);

    let gem_variants: Vec<(&str, f64)> = g
        .items
        .iter()
        .filter(|r| r.category == "Skill Gem")
        .map(|r| (r.variant_label.as_str(), r.unit_chaos))
        .collect();
    assert_eq!(
        gem_variants,
        vec![("20/20", 190.0), ("19/20c", 30.0), ("1/0", 8.0)]
    );
}

#[test]
fn price_spike_quarantine_gates_net_worth_div_hr_and_snapshots_until_confirmed() {
    let mut prices = PriceTable {
        divine_chaos: 200.0,
        total_entries: 100,
        ..PriceTable::default()
    };
    // Mature 7-day league currency horizon
    prices.by_name.insert(
        "divine orb".into(),
        vec![PriceEntry {
            name: "Divine Orb".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 200.0,
            change_7d_pct: Some(15.0),
            sparkline: vec![0.0, 2.0, 5.0, 7.0, 10.0, 12.0, 15.0],
        }],
    );
    // 1. Genuine high-value chase item (7/7 active trade days, +25% 7d change) -> NEVER quarantined!
    prices.by_name.insert(
        "the apothecary".into(),
        vec![PriceEntry {
            name: "The Apothecary".into(),
            category: "DivinationCard".into(),
            variant: String::new(),
            chaos: 12_000.0,
            change_7d_pct: Some(25.0),
            sparkline: vec![0.0, 4.0, 8.0, 11.0, 15.0, 20.0, 25.0],
        }],
    );
    // 2. Illiquid 1-point Faustus wash-trade spike (1/7 active days, 74,000c = 370 div)
    prices.by_name.insert(
        "deafening essence of scorn".into(),
        vec![PriceEntry {
            name: "Deafening Essence of Scorn".into(),
            category: "Essence".into(),
            variant: String::new(),
            chaos: 74_000.0,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
        }],
    );
    prices.graph_slots.insert(
        "Essence\x1fdeafening essence of scorn\x1f".into(),
        vec![None, None, None, None, None, None, Some(0.0)],
    );
    // 3. 15x overnight jump on a held stack (historic 3.0c -> 45.0c across 20x Scarabs = +840c = +4.2 div)
    prices.by_name.insert(
        "containment scarab".into(),
        vec![PriceEntry {
            name: "Containment Scarab".into(),
            category: "Scarab".into(),
            variant: String::new(),
            chaos: 45.0,
            change_7d_pct: Some(1400.0),
            sparkline: vec![0.0, 10.0, 45.0, 120.0, 380.0, 810.0, 1400.0],
        }],
    );

    let mk_stack = |id: &str, name: &str, qty: u32, ft: u8| NormalizedItem {
        id: id.into(),
        display_name: name.into(),
        base_type: name.into(),
        stack_size: qty,
        frame_type: ft,
        ilvl: 0,
        corrupted: false,
        identified: true,
        links: 0,
        gem_level: None,
        gem_quality: None,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: String::new(),
        source_tab: "Currency".into(),
        tab_id: "t1".into(),
        icon: String::new(),
        tooltip: ItemTooltipData::default(),
    };

    let apoth = mk_stack("a1", "The Apothecary", 1, 6);
    let scorn_prev = mk_stack("e1", "Deafening Essence of Scorn", 1, 5);
    let scorn_looted = mk_stack("e1", "Deafening Essence of Scorn", 2, 5); // +1 looted!
    let scarab = mk_stack("s1", "Containment Scarab", 20, 5);

    let mut prev_base = HashMap::new();
    let (scorn_key, scorn_lbl) = raw_baseline_identity_and_label(&scorn_prev);
    let (scarab_key, scarab_lbl) = raw_baseline_identity_and_label(&scarab);
    prev_base.insert(
        scorn_key.clone(),
        BaselineStack {
            name: scorn_lbl,
            category: "Essence".into(),
            quantity: 1,
            unit_chaos: 4.0,
            icon: String::new(),
        },
    );
    prev_base.insert(
        scarab_key.clone(),
        BaselineStack {
            name: scarab_lbl,
            category: "Scarab".into(),
            quantity: 20,
            unit_chaos: 3.0,
            icon: String::new(),
        },
    );

    let handle = TrackerHandle::dummy_for_test();
    let mut g = handle.state.lock().clone();
    g.prices = Arc::new(prices);
    g.config.min_item_chaos = 1.0;

    let stash = vec![apoth.clone(), scorn_looted, scarab];
    let _ = sync_price_spike_guards_for_stash(&mut g, &stash, Some(&prev_base));
    recompute_valuation(&mut g, &stash);

    // The Apothecary (12,000c) is liquid & organic -> counted immediately; BOTH spikes are quarantined!
    assert_eq!(g.pending_price_spikes.len(), 2);
    assert_eq!(g.pending_price_spikes[0].name, "Deafening Essence of Scorn");
    assert_eq!(g.pending_price_spikes[1].name, "Containment Scarab");

    // Total Net Worth = 12,000 (Apothecary) + 2 * 4.0 (historic Scorn) + 20 * 3.0 (historic Scarab) = 12,068c (ZERO 74,000c leak!)
    assert!(
        (g.total_chaos - 12_068.0).abs() < 0.01,
        "Unconfirmed spikes must NOT inflate Total Net Worth; got {}",
        g.total_chaos
    );

    // Snapshot baseline & Item Flow (`Divine/hr`) ALSO use guarded historic prices:
    // Looting +1 Scorn records +4.0c (NOT +74,000c!), and Price Changes records 0 fake shift!
    let curr_base =
        build_raw_economy_baseline_guarded(&stash, &g.prices, &g.price_spike_guards);
    let flow = diff_economy_snapshots(&prev_base, &curr_base, 1.0);
    let price_shifts = diff_economy_price_changes(&prev_base, &curr_base, 1.0);
    assert!(
        price_shifts.is_empty(),
        "Quarantined items must record ZERO price_deltas before confirmation; got {:?}",
        price_shifts
    );
    let scorn_flow = flow
        .iter()
        .find(|d| d.name == "Deafening Essence of Scorn")
        .expect("+1 looted essence still tracked at historic price");
    assert!(
        (scorn_flow.total_chaos - 4.0).abs() < 0.01,
        "Looted quarantined item must value at historic 4.0c (never +74,000c in Divine/hr!); got {}",
        scorn_flow.total_chaos
    );

    // Simulate user clicking `Confirm Organic` on Containment Scarab (45.0c) and `Keep Historic` on Scorn (74,000c)
    {
        let map = Arc::make_mut(&mut g.price_spike_guards);
        map.get_mut(&scarab_key).unwrap().decision = "confirmed".into();
        map.get_mut(&scarab_key).unwrap().safe_unit_chaos = 45.0;
        map.get_mut(&scarab_key).unwrap().decided_chaos = 45.0;
        map.get_mut(&scorn_key).unwrap().decision = "rejected".into();
    }
    let _ = sync_price_spike_guards_for_stash(&mut g, &stash, Some(&prev_base));
    recompute_valuation(&mut g, &stash);

    // Pending review banner is now completely empty (zero repeat nagging!)
    assert!(g.pending_price_spikes.is_empty());
    // Net Worth now includes confirmed Scarabs (20 * 45 = 900c) while keeping rejected Scorn at historic (2 * 4 = 8c)!
    assert!((g.total_chaos - 12_908.0).abs() < 0.01);
    let scorn_row = g
        .items
        .iter()
        .find(|r| r.name == "Deafening Essence of Scorn")
        .unwrap();
    let badge = g
        .spike_badge_for_row(scorn_row)
        .expect("Rejected spike shows CLAMPED badge on Stash row");
    assert!(!badge.is_pending);
}

#[test]
fn collect_snapshot_filtered_spikes_records_vendor_card_quarantined_and_rejected_anomalies() {
    let mut prices = PriceTable {
        divine_chaos: 200.0,
        total_entries: 10,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "divine orb".into(),
        vec![PriceEntry {
            name: "Divine Orb".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 200.0,
            change_7d_pct: Some(5.0),
            sparkline: vec![0.0; 7],
        }],
    );
    prices.by_name.insert(
        "orb of fusing".into(),
        vec![PriceEntry {
            name: "Orb of Fusing".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 0.25,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0; 7],
        }],
    );
    prices.by_name.insert(
        "lucky connections".into(),
        vec![PriceEntry {
            name: "Lucky Connections".into(),
            category: "DivinationCard".into(),
            variant: String::new(),
            chaos: 20_000.0,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
        }],
    );
    prices.by_name.insert(
        "wailing essence of loathing".into(),
        vec![PriceEntry {
            name: "Wailing Essence of Loathing".into(),
            category: "Essence".into(),
            variant: String::new(),
            chaos: 0.33,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
        }],
    );
    prices.vendor_clamps.insert(
        "wailing essence of loathing".into(),
        (
            74_000.0,
            "Capped via 3:1 Essence vendor upgrade rule against Deafening Essence of Loathing"
                .into(),
        ),
    );
    prices.by_name.insert(
        "deafening essence of scorn".into(),
        vec![PriceEntry {
            name: "Deafening Essence of Scorn".into(),
            category: "Essence".into(),
            variant: String::new(),
            chaos: 50_000.0,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
        }],
    );

    let mk_item = |id: &str, name: &str, qty: u32, frame_type: u8, tab: &str| NormalizedItem {
        id: id.into(),
        display_name: name.into(),
        base_type: name.into(),
        stack_size: qty,
        frame_type,
        ilvl: 0,
        corrupted: false,
        identified: true,
        links: 0,
        gem_level: None,
        gem_quality: None,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: String::new(),
        source_tab: tab.into(),
        tab_id: tab.into(),
        icon: String::new(),
        tooltip: ItemTooltipData::default(),
    };

    let mut lucky = mk_item("lc1", "Lucky Connections", 5, 6, "Div");
    lucky.tooltip.properties = vec!["Stack Size: 5/7".into()];
    lucky.tooltip.card_reward_raw = vec!["<currencyitem>{20x Orb of Fusing}".into()];

    let wailing = mk_item("we1", "Wailing Essence of Loathing", 1, 5, "Essence");
    let scorn = mk_item("de1", "Deafening Essence of Scorn", 2, 5, "Essence");

    let (scorn_key, _) = raw_baseline_identity_and_label(&scorn);
    let mut guards = HashMap::new();
    guards.insert(
        scorn_key.clone(),
        crate::db::PriceSpikeGuardRow {
            item_key: scorn_key,
            item_name: "Deafening Essence of Scorn".into(),
            category: "Essence".into(),
            safe_unit_chaos: 4.0,
            decision: "pending".into(),
            decided_chaos: 0.0,
            updated_at: Utc::now(),
        },
    );

    let spikes =
        collect_snapshot_filtered_spikes(&[lucky, wailing, scorn], &prices, &guards, 200.0);
    assert_eq!(
        spikes.len(),
        3,
        "Expected 3 filtered spikes, got {spikes:?}"
    );
    assert!(spikes
        .iter()
        .any(|s| s.name == "Lucky Connections" && s.action_kind == "card_cap"));
    assert!(spikes
        .iter()
        .any(|s| s.name == "Wailing Essence of Loathing" && s.action_kind == "vendor_cap"));
    assert!(spikes
        .iter()
        .any(|s| s.name == "Deafening Essence of Scorn" && s.action_kind == "quarantined"));
}

#[test]
fn per_character_equipment_cache_restores_gear_gems_and_trade_prices_across_switches() {
    let db = WealthDb::open_in_memory().unwrap();
    let rolls = UniqueRollIndex::default();

    let char_a_json = r#"{
        "character": {"name": "DweatideBrand", "league": "Covens", "class": "Elementalist", "level": 97},
        "items": [
            {
                "id": "mb_a",
                "name": "Mageblood",
                "typeLine": "Heavy Belt",
                "baseType": "Heavy Belt",
                "frameType": 3,
                "ilvl": 85,
                "w": 2,
                "h": 1,
                "inventoryId": "Belt",
                "explicitMods": ["Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"]
            },
            {
                "id": "helm_a",
                "name": "Grim Brow",
                "typeLine": "Lich's Circlet",
                "baseType": "Lich's Circlet",
                "frameType": 2,
                "ilvl": 86,
                "w": 2,
                "h": 2,
                "inventoryId": "Helm",
                "sockets": [{"group": 0, "sColour": "R"}],
                "socketedItems": [
                    {
                        "id": "gem_a",
                        "name": "",
                        "typeLine": "Awakened Empower Support",
                        "baseType": "Awakened Empower Support",
                        "frameType": 4,
                        "support": true,
                        "socket": 0,
                        "properties": [{"name": "Level", "values": [["4", 0]]}]
                    }
                ]
            }
        ]
    }"#;
    let char_b_json = r#"{
        "character": {"name": "BossPathfinder", "league": "Covens", "class": "Pathfinder", "level": 100},
        "items": [
            {
                "id": "prog_b",
                "name": "Progenesis",
                "typeLine": "Amethyst Flask",
                "baseType": "Amethyst Flask",
                "frameType": 3,
                "ilvl": 85,
                "w": 1,
                "h": 2,
                "x": 0,
                "inventoryId": "Flask"
            }
        ]
    }"#;

    let snap_a =
        crate::poe_api::parse_character_items_response(char_a_json, "DweatideBrand").unwrap();
    let snap_b =
        crate::poe_api::parse_character_items_response(char_b_json, "BossPathfinder").unwrap();

    db.save_character_equipment_cache("Covens", "DweatideBrand", &snap_a)
        .unwrap();
    db.save_character_equipment_cache("Covens", "BossPathfinder", &snap_b)
        .unwrap();

    db.sync_character_gear_ledger("Covens", "DweatideBrand", &snap_a, 200.0)
        .unwrap();
    db.save_character_gear_trade_estimate(
        "Covens",
        "DweatideBrand",
        "mb_a",
        Some(80_800.0),
        7,
        Some("https://www.pathofexile.com/trade/search/Covens/abc"),
        "Trade (7)",
    )
    .unwrap();
    db.set_character_gear_cost(
        "Covens",
        "DweatideBrand",
        "mb_a",
        Some(375.0),
        "div",
        Some(75_000.0),
    )
    .unwrap();
    db.save_character_gear_trade_estimate(
        "Covens",
        "DweatideBrand",
        "gem_a",
        Some(18_000.0),
        12,
        Some("https://www.pathofexile.com/trade/search/Covens/gem"),
        "Trade (12)",
    )
    .unwrap();

    db.sync_character_gear_ledger("Covens", "BossPathfinder", &snap_b, 200.0)
        .unwrap();
    db.save_character_gear_trade_estimate(
        "Covens",
        "BossPathfinder",
        "prog_b",
        Some(12_400.0),
        19,
        Some("https://www.pathofexile.com/trade/search/Covens/prog"),
        "Trade (19)",
    )
    .unwrap();

    let handle = TrackerHandle::dummy_for_test();
    let mut g = handle.state.lock().clone();
    g.config.league = "Covens".into();

    // 1. Switch to Character B: restores Progenesis + 12,400c Trade price instantaneously
    g.config.character_name = "BossPathfinder".into();
    assert!(restore_cached_character_view(&mut g, &db, &rolls));
    assert_eq!(
        g.character_gear.as_ref().unwrap().character_name,
        "BossPathfinder"
    );
    assert_eq!(g.character_unique_estimates.len(), 1);
    assert_eq!(g.character_unique_estimates[0].trade_chaos, Some(12_400.0));
    assert!(g.character_gem_estimates.is_empty());

    // 2. Switch back to Character A: restores Mageblood (80,800c + 75,000c paid) AND Awakened Empower (18,000c)
    g.config.character_name = "DweatideBrand".into();
    assert!(restore_cached_character_view(&mut g, &db, &rolls));
    assert_eq!(
        g.character_gear.as_ref().unwrap().character_name,
        "DweatideBrand"
    );
    let mb_row = g
        .character_unique_estimates
        .iter()
        .find(|r| r.item_id == "mb_a")
        .expect("Mageblood restored");
    assert_eq!(mb_row.trade_chaos, Some(80_800.0));
    assert_eq!(mb_row.paid_chaos, Some(75_000.0));
    assert_eq!(g.character_gem_estimates.len(), 1);
    assert_eq!(g.character_gem_estimates[0].trade_chaos, Some(18_000.0));
}

#[test]
fn deterministic_card_and_vendor_spikes_surface_in_confirmation_gate_and_filtered_spikes() {
    let mut prices = PriceTable {
        divine_chaos: 200.0,
        total_entries: 10,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "divine orb".into(),
        vec![PriceEntry {
            name: "Divine Orb".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 200.0,
            change_7d_pct: Some(5.0),
            sparkline: vec![0.0; 7],
        }],
    );
    prices.by_name.insert(
        "orb of fusing".into(),
        vec![PriceEntry {
            name: "Orb of Fusing".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 0.25,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0; 7],
        }],
    );
    prices.by_name.insert(
        "lucky connections".into(),
        vec![PriceEntry {
            name: "Lucky Connections".into(),
            category: "DivinationCard".into(),
            variant: String::new(),
            chaos: 20_000.0,
            change_7d_pct: Some(0.0),
            sparkline: vec![0.0],
        }],
    );

    let mut lucky = NormalizedItem {
        id: "lc1".into(),
        display_name: "Lucky Connections".into(),
        base_type: "Lucky Connections".into(),
        stack_size: 5,
        frame_type: 6,
        ilvl: 0,
        corrupted: false,
        identified: true,
        links: 0,
        gem_level: None,
        gem_quality: None,
        map_tier: None,
        map_hint: None,
        flask_count_hint: None,
        inventory_id: String::new(),
        source_tab: "Div".into(),
        tab_id: "Div".into(),
        icon: String::new(),
        tooltip: ItemTooltipData::default(),
    };
    lucky.tooltip.properties = vec!["Stack Size: 5/7".into()];
    lucky.tooltip.card_reward_raw = vec!["<currencyitem>{20x Orb of Fusing}".into()];

    let handle = TrackerHandle::dummy_for_test();
    let mut g = handle.state.lock().clone();
    g.prices = Arc::new(prices);
    g.config.min_item_chaos = 1.0;

    let stash = vec![lucky.clone()];
    let _ = sync_price_spike_guards_for_stash(&mut g, &stash, None);
    recompute_valuation(&mut g, &stash);

    // 1. Surfaces in the interactive confirmation gate (`PendingPriceSpike`)
    assert_eq!(g.pending_price_spikes.len(), 1);
    assert_eq!(g.pending_price_spikes[0].name, "Lucky Connections");
    assert!((g.pending_price_spikes[0].spiked_unit_chaos - 20_000.0).abs() < 0.01);

    // 2. Does NOT inflate Net Worth (~3.57c safe turn-in value instead of 100,000c)
    assert!(
        g.total_chaos < 10.0,
        "Unconfirmed card spike must not bloat Net Worth; got {}",
        g.total_chaos
    );

    // 3. Recorded in Filtered Spikes for the snapshot
    let filtered =
        collect_snapshot_filtered_spikes(&stash, &g.prices, &g.price_spike_guards, 200.0);
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].name, "Lucky Connections");

    // 4. Dismissing (`Keep Historic`) clears the prompt while keeping Filtered Spikes populated
    let (lc_key, _) = raw_baseline_identity_and_label(&lucky);
    Arc::make_mut(&mut g.price_spike_guards)
        .get_mut(&lc_key)
        .unwrap()
        .decision = "rejected".into();
    let _ = sync_price_spike_guards_for_stash(&mut g, &stash, None);
    recompute_valuation(&mut g, &stash);
    assert!(g.pending_price_spikes.is_empty());
    assert!(g.total_chaos < 10.0);
    let filtered_after =
        collect_snapshot_filtered_spikes(&stash, &g.prices, &g.price_spike_guards, 200.0);
    assert_eq!(filtered_after.len(), 1);
}

#[test]
fn exchange_rate_watchdog_decomposes_chaos_gain_with_divine_purchasing_power_drop() {
    let mk_snap =
        |id: i64, dur: u64, total_c: f64, delta_c: f64, div_c: f64, held_divs: u32| {
            EconomySnapshot {
                id,
                timestamp: Utc::now(),
                duration_secs: dur,
                total_chaos: total_c,
                delta_chaos: delta_c,
                divine_chaos: div_c,
                stash_chaos: total_c,
                backpack_chaos: 0.0,
                item_count: 832,
                trigger_kind: "auto".into(),
                archive_tier: 0,
                flow_count: 2,
                price_count: usize::from(held_divs > 0),
                deltas: Vec::new(),
                price_deltas: if held_divs > 0 {
                    vec![SnapshotPriceDelta {
                        name: "Divine Orb".into(),
                        category: "Currency".into(),
                        quantity: held_divs,
                        prev_unit_chaos: 206.0,
                        curr_unit_chaos: div_c,
                        total_chaos: (held_divs as f64) * (div_c - 206.0),
                        icon: String::new(),
                    }]
                } else {
                    Vec::new()
                },
                gear_chaos: 0.0,
                gems_chaos: 0.0,
                build_character: String::new(),
                build_chaos: 0.0,
                build_delta_chaos: 0.0,
                gear_events: Vec::new(),
            }
        };

    // 1. Exact #72 -> #73 scenario: 96,685.3c @ 206.0c/d (469.35d) -> 102,457.1c @ 232.7c/d (440.30d), delta +5,771.8c (+24.80d)
    let s72 = mk_snap(72, 1800, 96_685.3, 779.6, 206.0, 0);
    let s73 = mk_snap(73, 66_469, 102_457.1, 5_771.8, 232.7, 153);
    let wd = analyze_snapshot_divergence(&s72, &s73, None).expect("Watchdog must trigger");
    assert!(wd.is_sign_inversion);
    assert!((wd.nominal_div_delta - 24.80).abs() < 0.05);
    assert!((wd.real_div_delta - (-29.05)).abs() < 0.05);
    assert!(
        (wd.nominal_div_delta + wd.fx_dilution_div - wd.real_div_delta).abs() < 1e-6,
        "Exact currency-decomposition identity must hold"
    );
    assert!(wd.summary_lines[0].contains("+5,772c"));
    assert!(wd.summary_lines[0].contains("153 held Divines"));
    assert!(wd.summary_lines[1].contains("29.0 fewer Divines"));

    // 2. Stable Divine rate (206.0 -> 206.2): quiet, zero Watchdog noise
    let s_quiet = mk_snap(74, 1800, 97_200.0, 514.7, 206.2, 0);
    assert!(analyze_snapshot_divergence(&s72, &s_quiet, None).is_none());

    // 3. Reverse sign inversion: Chaos total down (-2,000c) while cheaper Divine (220c -> 185c) lifts Divine total!
    let s_high_d = mk_snap(80, 1800, 88_000.0, 0.0, 220.0, 0); // 400.0 div
    let s_cheaper_d = mk_snap(81, 1800, 86_000.0, -2_000.0, 185.0, 0); // 464.86 div (+64.86 div!)
    let wd_rev =
        analyze_snapshot_divergence(&s_high_d, &s_cheaper_d, None).expect("Reverse inversion");
    assert!(wd_rev.is_sign_inversion);
    assert!(wd_rev.real_div_delta > 64.0 && wd_rev.nominal_div_delta < -10.0);
}

#[test]
fn poe2_goal_drift_detection_and_custom_mageblood_price_priority_work() {
    let now = Utc::now();
    let mut prices = Poe2PriceTable {
        league: "Standard".to_string(),
        divine_exalted: 1492.0,
        scout_league: "Forbidden Rites".to_string(),
        scout_divine_exalted: 292.7,
        ..Poe2PriceTable::default()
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
            change_7d_pct: Some(5.0),
            sparkline: Vec::new(),
            icon: String::new(),
            base_type: "Utility Belt".to_string(),
            scout_item_id: Some(14035),
            listing_count: 4537,
        },
    );
    prices.finalize();

    // Goal 1: Base Mageblood whose persisted history drifted by > 20% (old Standard 1208 ex/div rate)
    let drifted_goal = TrackedGoal {
        id: 21,
        league: poe2_goal_db_league_key("Standard"),
        name: "Mageblood".to_string(),
        variant: String::new(),
        raw_category: "UniqueAccessory".to_string(),
        target_qty: 1,
        is_active_goal: true,
        notify_on_reach: false,
        notified_reached: false,
        added_at: now,
        icon: "https://web.poecdn.com/mb.png".to_string(),
        base_type: "Utility Belt".to_string(),
        level_required: Some(68),
        item_class: 3,
        properties: vec!["Belts".to_string()],
        enchant_mods: Vec::new(),
        implicit_mods: vec!["Has (1-3) Charm Slots".to_string()],
        explicit_mods: vec!["Rolls 4 Random Mage's Legacies (duplicates stack)".to_string()],
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
        listing_count: 4537,
        last_unit_chaos: 338_321.0,
        history: vec![crate::goals::GoalHistoryPoint {
            timestamp: now,
            chaos_value: 338_321.0,
            listing_count: 4537,
        }],
    };

    // Goal 2: Custom 2x Quicksilver Mageblood priced via live Trade 2 at 988 div
    let mut custom_mb = drifted_goal.clone();
    custom_mb.id = 22;
    custom_mb.variant = "2x Quicksilver".to_string();
    custom_mb.last_unit_chaos = 988.0 * 1492.0;
    custom_mb.listing_count = 152;

    // Drift detector flags the base goal for auto-healing, but NOT the custom Trade 2 variant
    let stale = stale_poe2_goal_ids_for_prices(&[drifted_goal.clone(), custom_mb.clone()], &prices);
    assert_eq!(stale, vec![21]);

    // TrackerState::poe2_goal_unit_exalted uses live poe2scout for base goal & live Trade 2 for custom roll
    let handle = TrackerHandle::dummy_for_test();
    let mut st = handle.state.lock().clone();
    st.poe2_prices = Arc::new(prices);
    assert!((st.poe2_goal_unit_exalted(&drifted_goal) - 280.0 * 1492.0).abs() < 1.0);
    assert!((st.poe2_goal_unit_exalted(&custom_mb) - 988.0 * 1492.0).abs() < 1.0);
}

#[test]
fn active_game_mode_toggles_atomically_without_pushing_commands() {
    let mut handle = TrackerHandle::dummy_for_test();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    handle.cmd_tx = tx;
    assert_eq!(handle.active_game_mode(), crate::config::GameMode::Poe1);
    handle.set_active_game_mode(crate::config::GameMode::Poe2);
    assert_eq!(handle.active_game_mode(), crate::config::GameMode::Poe2);
    handle.set_active_game_mode(crate::config::GameMode::Poe1);
    assert_eq!(handle.active_game_mode(), crate::config::GameMode::Poe1);
    assert!(rx.try_recv().is_err());
}
