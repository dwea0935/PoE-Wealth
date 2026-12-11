//! Synthetic populated `TrackerHandle` and character gear fixtures for headless UI & backend tests.

use super::*;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8};
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};

use crate::config::AppConfig;
use crate::db::CharacterGearEvent;
use crate::goals::{GoalHistoryPoint, TrackedGoal, GOAL_TOOLTIP_REV};
use crate::poe2_api::Poe2LeagueCatalog;
use crate::poe2_pricing::{Poe2PriceEntry, Poe2PriceTable};
use crate::poe_api::{
    CharacterGearSnapshot, CharacterItem, CharacterSummary, ItemSocket, ItemTooltipData,
    StashTabMeta,
};
use crate::pricing::{LeagueCatalog, PriceEntry, PriceTable};
use crate::rate_limit::GggRateLimiter;
use crate::trade_pricing::{
    build_initial_character_estimates, build_initial_character_gem_estimates,
    build_initial_character_viscera_estimates, UniqueRollIndex,
};

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn summarize_est(list: &[crate::trade_pricing::CharacterItemEstimate]) -> (f64, usize, usize) {
    let sum: f64 = list.iter().filter_map(|e| e.effective_chaos()).sum();
    let priced = list.iter().filter(|e| e.effective_chaos().is_some()).count();
    (sum, priced, list.len())
}

impl TrackerHandle {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn dummy_for_test() -> Self {
        let (cmd_tx, _rx) = mpsc::unbounded_channel();
        let limiter = GggRateLimiter::new();
        let trade_search_limiter = GggRateLimiter::new_trade_search();
        let trade_fetch_limiter = GggRateLimiter::new_trade_fetch();
        let now = Utc::now();
        let test_cfg = AppConfig {
            tracked_tab_ids: svec(&["t1", "t2"]),
            ..AppConfig::default()
        };
        let test_tab_counts = HashMap::from([("t1".to_string(), 1), ("t2".to_string(), 1)]);
        let test_gear = dummy_character_gear_for_test(now);

        let mut by_name = HashMap::new();
        let mut add_price =
            |name: &str, category: &str, variant: &str, chaos: f64, chg: f64, spark: Vec<f32>| {
                by_name.insert(
                    name.to_ascii_lowercase(),
                    vec![PriceEntry {
                        name: name.to_string(),
                        category: category.to_string(),
                        variant: variant.to_string(),
                        chaos,
                        change_7d_pct: Some(chg),
                        sparkline: spark,
                    }],
                );
            };
        add_price("Mageblood", "UniqueAccessory", "4 Flasks", 55100.0, 8.5, vec![0.0, 1.5, 2.8, 4.1, 6.0, 7.2, 8.5]);
        add_price("Aegis Aurora", "UniqueArmour", "", 1900.0, 1.2, vec![0.0; 7]);
        add_price("Crown of the Inward Eye", "UniqueArmour", "", 380.0, -2.0, vec![0.0; 7]);
        add_price("Watcher's Eye", "UniqueJewel", "", 950.0, 0.0, vec![0.0; 7]);
        add_price("Mirror of Kalandra", "Currency", "", 236_000.0, 4.2, vec![0.0, 0.5, 1.2, 2.0, 2.8, 3.6, 4.2]);
        add_price("Hinekora's Lock", "Currency", "", 19_950.0, 3.1, vec![0.0, 0.4, 0.8, 1.5, 2.1, 2.7, 3.1]);
        add_price("Divine Orb", "Currency", "", 190.0, 1.2, vec![0.0; 7]);
        add_price("Chaos Orb", "Currency", "", 1.0, 0.0, vec![0.0; 7]);
        add_price("Penance Brand of Dissipation", "SkillGem", "21/20", 1710.0, 3.2, vec![0.0; 7]);
        add_price("Determination", "SkillGem", "20", 25.0, 0.0, vec![0.0; 7]);
        add_price("Awakened Lightning Penetration Support", "SkillGem", "5/20", 1140.0, 1.5, vec![0.0; 7]);
        add_price("Enlighten Support", "SkillGem", "4", 2850.0, 2.1, vec![0.0; 7]);
        add_price("Empower Support", "SkillGem", "4", 1520.0, 0.8, vec![0.0; 7]);
        let test_prices = PriceTable {
            league: "Covens".to_string(),
            divine_chaos: 190.0,
            total_entries: 4200,
            by_name,
            ..PriceTable::default()
        };

        let test_rolls = UniqueRollIndex::default();
        let test_unique_est =
            build_initial_character_estimates(&test_gear, &test_prices, false, &test_rolls);
        let test_gem_est = build_initial_character_gem_estimates(&test_gear, &test_prices, false);
        let test_viscera_est = build_initial_character_viscera_estimates(&test_gear, &test_prices);
        let (test_gear_chaos, test_gear_priced, test_gear_total) = summarize_est(&test_unique_est);
        let (test_gems_chaos, test_gems_priced, test_gems_total) = summarize_est(&test_gem_est);
        let (test_viscera_chaos, test_viscera_priced, test_viscera_total) =
            summarize_est(&test_viscera_est);
        let test_build_chaos = test_gear_chaos + test_gems_chaos + test_viscera_chaos;
        let test_build_priced = test_gear_priced + test_gems_priced + test_viscera_priced;
        let test_build_total = test_gear_total + test_gems_total + test_viscera_total;

        let test_gear_events = vec![
            CharacterGearEvent {
                id: 1,
                league: "Covens".to_string(),
                character_name: "StormBrandExile".to_string(),
                timestamp: now - chrono::Duration::minutes(12),
                event_kind: "upgraded".to_string(),
                item_kind: "gear".to_string(),
                slot_id: "Belt".to_string(),
                slot_label: "Belt".to_string(),
                new_item_id: "belt1".to_string(),
                new_name: "Mageblood".to_string(),
                new_base_type: "Heavy Belt".to_string(),
                new_frame_type: 3,
                new_icon: String::new(),
                old_item_id: "belt0".to_string(),
                old_name: "Headhunter".to_string(),
                old_est_chaos: 19000.0,
                new_est_chaos: 55100.0,
                paid_chaos: Some(53200.0),
                paid_currency: Some("divine".to_string()),
                divine_chaos: 190.0,
                snapshot_id: Some(2),
            },
            CharacterGearEvent {
                id: 2,
                league: "Covens".to_string(),
                character_name: "StormBrandExile".to_string(),
                timestamp: now - chrono::Duration::minutes(11),
                event_kind: "upgraded".to_string(),
                item_kind: "gem".to_string(),
                slot_id: "BodyArmour".to_string(),
                slot_label: "Body Armour".to_string(),
                new_item_id: "bg1".to_string(),
                new_name: "Penance Brand of Dissipation".to_string(),
                new_base_type: "Penance Brand of Dissipation".to_string(),
                new_frame_type: 4,
                new_icon: String::new(),
                old_item_id: "bg1-old".to_string(),
                old_name: "Penance Brand of Dissipation".to_string(),
                old_est_chaos: 190.0,
                new_est_chaos: 1710.0,
                paid_chaos: Some(1520.0),
                paid_currency: Some("divine".to_string()),
                divine_chaos: 190.0,
                snapshot_id: Some(2),
            },
        ];

        let poe2_prices = {
            let mut t = Poe2PriceTable {
                league: "Standard".to_string(),
                divine_exalted: 1208.0,
                divine_chaos: 6.15,
                scout_league: "Forbidden Rites".to_string(),
                scout_divine_exalted: 292.7,
                ..Poe2PriceTable::default()
            };
            for (k, img) in [
                ("divine orb", "Divine.png"),
                ("exalted orb", "Exalted.png"),
                ("chaos orb", "Chaos.png"),
                ("mirror of kalandra", "Mirror.png"),
            ] {
                t.icons_by_name.insert(
                    k.to_string(),
                    format!("https://web.poecdn.com/gen/image/poe2/{img}"),
                );
            }
            for (name, id, details_id, api_type, cat, div_v, vol, chg, spark, img, base, scout_id, listings) in [
                ("Mirror of Kalandra", "mirror", "mirror-of-kalandra", "Currency", "Currency", 650.0, 1950.0, 3.2, vec![0.0, 1.4, 3.2], "Mirror.png", "", None, 0),
                ("Mageblood", "14035", "", "poe2scout:accessory", "UniqueAccessory", 280.0, 0.0, 4.5, vec![0.0, 2.1, 4.5], "Mageblood.png", "Utility Belt", Some(14035), 4537),
                ("Headhunter", "22", "", "poe2scout:accessory", "UniqueAccessory", 48.8, 0.0, -1.5, vec![0.0, -0.8, -1.5], "Headhunter.png", "Heavy Belt", Some(22), 1124),
            ] {
                t.by_name.insert(
                    name.to_ascii_lowercase(),
                    Poe2PriceEntry {
                        name: name.to_string(),
                        id: id.to_string(),
                        details_id: details_id.to_string(),
                        api_type: api_type.to_string(),
                        category: cat.to_string(),
                        divine_value: div_v,
                        exalted_value: div_v * 1208.0,
                        volume_divine: vol,
                        change_7d_pct: Some(chg),
                        sparkline: spark,
                        icon: format!("https://web.poecdn.com/gen/image/poe2/{img}"),
                        base_type: base.to_string(),
                        scout_item_id: scout_id,
                        listing_count: listings,
                    },
                );
            }
            t.finalize();
            t
        };

        let state = TrackerState {
            config: test_cfg,
            poesessid_configured: false,
            league_catalog: LeagueCatalog::default(),
            available_leagues: svec(&["Covens", "Standard"]),
            characters: Arc::new(vec![
                CharacterSummary {
                    name: "StormBrandExile".to_string(),
                    league: "Covens".to_string(),
                    class: "Elementalist".to_string(),
                    level: 97,
                },
                CharacterSummary {
                    name: "MappingExile".to_string(),
                    league: "Covens".to_string(),
                    class: "Juggernaut".to_string(),
                    level: 100,
                },
            ]),
            character_gear: Some(Arc::new(test_gear)),
            character_gear_loading: false,
            character_gear_error: None,
            character_unique_estimates: Arc::new(test_unique_est),
            character_gem_estimates: Arc::new(test_gem_est),
            character_viscera_estimates: Arc::new(test_viscera_est),
            pending_gear_upgrades: Arc::new(Vec::new()),
            gear_upgrade_history: Arc::new(test_gear_events.clone()),
            queued_gear_snapshot_events: 0,
            char_snapshot_queued: false,
            build_approx_chaos: test_build_chaos,
            build_approx_priced: test_build_priced,
            build_approx_total: test_build_total,
            build_gear_chaos: test_gear_chaos,
            build_gear_priced: test_gear_priced,
            build_gear_total: test_gear_total,
            build_gems_chaos: test_gems_chaos,
            build_gems_priced: test_gems_priced,
            build_gems_total: test_gems_total,
            build_viscera_chaos: test_viscera_chaos,
            build_viscera_priced: test_viscera_priced,
            build_viscera_total: test_viscera_total,
            character_unique_estimating: false,
            character_unique_progress: None,
            character_unique_error: None,
            viscera_import_busy: false,
            viscera_import_notice: None,
            stash_tabs: Arc::new(vec![
                StashTabMeta {
                    id: "t1".to_string(),
                    name: "Currency".to_string(),
                    index: 0,
                    tab_type: "CurrencyStash".to_string(),
                    colour: None,
                    hidden: false,
                },
                StashTabMeta {
                    id: "t2".to_string(),
                    name: "Delve".to_string(),
                    index: 1,
                    tab_type: "DelveStash".to_string(),
                    colour: None,
                    hidden: false,
                },
            ]),
            tab_item_counts: Arc::new(test_tab_counts),
            prices: Arc::new(test_prices),
            price_spike_guards: Arc::new(HashMap::new()),
            pending_price_spikes: Arc::new(Vec::new()),
            active_spike_badges: Arc::new(HashMap::new()),
            items: Arc::new(vec![
                PricedItemRow {
                    name: "Uzaza's Valley".to_string(),
                    base_type: "Sapphire Ring".to_string(),
                    category: "Unique".to_string(),
                    source_tab: "Delve".to_string(),
                    tab_id: "t2".to_string(),
                    quantity: 1,
                    unit_chaos: 15770.0,
                    total_chaos: 15770.0,
                    change_7d_pct: Some(12.4),
                    sparkline: vec![0.0, 2.5, 5.0, 4.1, 8.2, 10.6, 12.4],
                    frame_type: 3,
                    ilvl: 84,
                    identified: true,
                    ..PricedItemRow::default()
                },
                PricedItemRow {
                    name: "Divine Orb".to_string(),
                    base_type: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    source_tab: "Currency".to_string(),
                    tab_id: "t1".to_string(),
                    quantity: 45,
                    unit_chaos: 190.0,
                    total_chaos: 8550.0,
                    change_7d_pct: Some(-1.8),
                    sparkline: vec![0.0, 1.2, 0.4, -0.5, -1.1, -1.5, -1.8],
                    frame_type: 5,
                    identified: true,
                    ..PricedItemRow::default()
                },
            ]),
            category_totals: Arc::new(vec![
                ("Currency".to_string(), 17900.0),
                ("Delve".to_string(), 8230.0),
                ("Skill Gem".to_string(), 2038.0),
                ("Fragment".to_string(), 1700.0),
                ("Blight Oil".to_string(), 1605.0),
                ("Thread".to_string(), 830.0),
                ("Div Card".to_string(), 695.0),
            ]),
            stash_chaos: 24320.0,
            backpack_chaos: 380.0,
            total_chaos: 24320.0,
            character_item_count: 14,
            net_worth_history: Arc::new(vec![
                NetWorthPoint {
                    timestamp: now - chrono::Duration::minutes(30),
                    total_chaos: 20000.0,
                    stash_chaos: 20000.0,
                    backpack_chaos: 0.0,
                    divine_chaos: 190.0,
                    item_count: 2,
                },
                NetWorthPoint {
                    timestamp: now,
                    total_chaos: 24320.0,
                    stash_chaos: 24320.0,
                    backpack_chaos: 380.0,
                    divine_chaos: 190.0,
                    item_count: 2,
                },
            ]),
            snapshots: Arc::new(vec![
                EconomySnapshot {
                    id: 1,
                    timestamp: now - chrono::Duration::minutes(20),
                    duration_secs: 0,
                    total_chaos: 20000.0,
                    delta_chaos: 0.0,
                    divine_chaos: 190.0,
                    stash_chaos: 20000.0,
                    backpack_chaos: 0.0,
                    item_count: 2,
                    trigger_kind: "manual".to_string(),
                    archive_tier: 0,
                    flow_count: 0,
                    price_count: 0,
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
                    build_character: "StormBrandExile".to_string(),
                    build_chaos: 28000.0,
                    build_delta_chaos: 0.0,
                    gear_chaos: 22280.0,
                    gems_chaos: 5720.0,
                    gear_events: Vec::new(),
                },
                EconomySnapshot {
                    id: 2,
                    timestamp: now - chrono::Duration::minutes(10),
                    duration_secs: 600,
                    total_chaos: 24320.0,
                    delta_chaos: 4320.0,
                    divine_chaos: 190.0,
                    stash_chaos: 24320.0,
                    backpack_chaos: 380.0,
                    item_count: 3,
                    trigger_kind: "auto".to_string(),
                    archive_tier: 0,
                    flow_count: 2,
                    price_count: 1,
                    deltas: vec![
                        SnapshotItemDelta {
                            name: "Uzaza's Valley".to_string(),
                            category: "Unique".to_string(),
                            quantity: 1,
                            unit_chaos: 4324.0,
                            total_chaos: 4324.0,
                            icon: String::new(),
                        },
                        SnapshotItemDelta {
                            name: "Vaal Orb".to_string(),
                            category: "Currency".to_string(),
                            quantity: -2,
                            unit_chaos: 2.0,
                            total_chaos: -4.0,
                            icon: String::new(),
                        },
                    ],
                    price_deltas: vec![SnapshotPriceDelta {
                        name: "Divine Orb".to_string(),
                        category: "Currency".to_string(),
                        quantity: 45,
                        prev_unit_chaos: 190.9,
                        curr_unit_chaos: 190.5,
                        total_chaos: -18.0,
                        icon: String::new(),
                    }],
                    build_character: "StormBrandExile".to_string(),
                    build_chaos: test_build_chaos,
                    build_delta_chaos: test_build_chaos - 28000.0,
                    gear_chaos: test_gear_chaos,
                    gems_chaos: test_gems_chaos,
                    gear_events: test_gear_events,
                },
            ]),
            archived_detail_cache: Arc::new(SnapshotArchiveLru::default()),
            filtered_spikes_by_snapshot: Arc::new(HashMap::new()),
            goals: Arc::new(vec![TrackedGoal {
                id: 1,
                league: "Covens".to_string(),
                name: "Mageblood".to_string(),
                variant: "4 Flasks".to_string(),
                raw_category: "UniqueAccessory".to_string(),
                target_qty: 1,
                is_active_goal: true,
                notify_on_reach: true,
                notified_reached: false,
                added_at: now,
                icon: String::new(),
                base_type: "Heavy Belt".to_string(),
                level_required: Some(44),
                item_class: 3,
                properties: svec(&["Belts"]),
                enchant_mods: Vec::new(),
                implicit_mods: svec(&["+(25-35) to Strength"]),
                explicit_mods: svec(&[
                    "+(30-50) to Dexterity",
                    "+(15-25)% to Fire Resistance",
                    "+(15-25)% to Cold Resistance",
                    "Magic Utility Flasks cannot be Used",
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you",
                ]),
                mutated_mods: Vec::new(),
                sec_descr: String::new(),
                corrupted: false,
                flavour_text: "Rivers of power course through your veins.".to_string(),
                description: String::new(),
                tooltip_rev: GOAL_TOOLTIP_REV,
                listing_count: 148,
                last_unit_chaos: 55100.0,
                history: vec![
                    GoalHistoryPoint { timestamp: now - chrono::Duration::days(6), chaos_value: 50500.0, listing_count: 112 },
                    GoalHistoryPoint { timestamp: now - chrono::Duration::days(3), chaos_value: 52800.0, listing_count: 130 },
                    GoalHistoryPoint { timestamp: now, chaos_value: 55100.0, listing_count: 148 },
                ],
            }]),
            session_started_at: now - chrono::Duration::minutes(30),
            session_baseline_chaos: 20000.0,
            session_profit_chaos: 4320.0,
            session_elapsed_secs: 1200,
            hourly_rate_chaos: 4320.0,
            current_zone: "Azurite Mine Encampment".to_string(),
            in_safe_zone: true,
            next_auto_snapshot_at: Some(now + chrono::Duration::minutes(10)),
            next_price_refresh_at: Some(now + chrono::Duration::minutes(5)),
            last_stash_sync: Some(now),
            busy_message: Some("Scanning tab 14/36: \"Maps\" (pacing 18s for GGG 60s window)".to_string()),
            sync_progress: Some(SyncProgress { completed: 14, total: 36 }),
            status_banner: "Configure Account Name & POESESSID in Settings to begin syncing stash and economy snapshots.".to_string(),
            last_error: None,
            quota: limiter.snapshot(),
            trade_quota: trade_search_limiter.snapshot(),
            trade_busy_message: None,
            db_path: "~/.config/poe-wealth/poe-wealth.db".to_string(),
            db_stats: DbMaintenanceStats {
                db_size_bytes: 420_000,
                hot_size_bytes: 420_000,
                archive_size_bytes: 0,
                total_snapshots: 2,
                archived_snapshots: 0,
                total_delta_rows: 2,
                promoted_snapshots: 0,
            },
            onboarding_jump_to_stash_seq: 0,
            account_reset_seq: 0,
            oauth_connected: false,
            oauth_in_flight: false,
            oauth_account_name: String::new(),
            oauth_error: None,
            poe2_league_catalog: Poe2LeagueCatalog {
                current_challenge: None,
                all_leagues: svec(&["Standard", "Hardcore"]),
            },
            poe2_account_leagues: Vec::new(),
            poe2_available_leagues: svec(&["Standard", "Hardcore"]),
            poe2_characters: Arc::new(Vec::new()),
            poe2_characters_loading: false,
            poe2_prices: Arc::new(poe2_prices),
            poe2_prices_loading: false,
            poe2_goals: Arc::new(Vec::new()),
            poe2_current_zone: "Clearfell Encampment".to_string(),
            poe2_in_safe_zone: true,
            poe2_status_banner: "PoE 2 ready. Open Settings to link your Path of Exile account.".to_string(),
            screenshot_consent: None,
            poe2_tabs: Arc::new(Vec::new()),
            poe2_raw_items: Arc::new(Vec::new()),
            poe2_priced_items: Arc::new(Vec::new()),
            poe2_total_exalted: 0.0,
            poe2_category_totals: Arc::new(Vec::new()),
            poe2_snapshots: Arc::new(Vec::new()),
            poe2_net_worth_history: Arc::new(Vec::new()),
            poe2_parsing_screenshot: false,
            poe2_pending_parse: None,
            poe2_parse_seq: 0,
            poe2_last_created_tab: None,
            poe2_parse_error: None,
            poe2_tab_item_counts: Arc::new(HashMap::new()),
            items_gen: 1,
            prices_gen: 1,
            poe2_prices_gen: 1,
            poe2_items_gen: 1,
            snapshots_gen: 1,
            update_status: crate::updater::UpdateInstallStatus::Idle,
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            cmd_tx,
            limiter,
            trade_search_limiter,
            trade_fetch_limiter,
            repaint_fn: Arc::new(Mutex::new(None)),
            sync_cancel: Arc::new(AtomicBool::new(false)),
            sync_running: Arc::new(AtomicBool::new(false)),
            unique_est_cancel: Arc::new(AtomicBool::new(false)),
            oauth_cancel: Arc::new(AtomicBool::new(false)),
            account_epoch: Arc::new(AtomicU64::new(0)),
            archive_req_seq: Arc::new(AtomicU64::new(0)),
            active_game_mode: Arc::new(AtomicU8::new(0)),
            game_mode_notify: Arc::new(Notify::new()),
        }
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
fn dummy_character_gear_for_test(now: DateTime<Utc>) -> CharacterGearSnapshot {
    let make_socks = |colours: &[&str]| -> Vec<ItemSocket> {
        colours
            .iter()
            .map(|&colour| ItemSocket {
                group: 0,
                colour: colour.to_string(),
                attr: match colour {
                    "R" => "S",
                    "G" => "D",
                    "B" => "I",
                    "A" => "A",
                    _ => "G",
                }
                .to_string(),
            })
            .collect()
    };
    let make_gem = |id: &str, name: &str, socket_idx: u8, lv: u8, qual: u8, support: bool| {
        CharacterItem {
            id: id.to_string(),
            name: name.to_string(),
            type_line: name.to_string(),
            base_type: name.to_string(),
            frame_type: 4,
            w: 1,
            h: 1,
            corrupted: lv >= 21,
            identified: true,
            socket_index: Some(socket_idx),
            gem_colour: "I".to_string(),
            is_support: support,
            gem_level: Some(lv),
            gem_quality: Some(qual),
            tooltip: ItemTooltipData {
                properties: vec![
                    if support { "Critical, Support" } else { "Spell, Brand, Lightning" }.to_string(),
                    if !support && lv >= 21 { format!("Level: {lv} (Max)") } else { format!("Level: {lv}") },
                    format!("Quality: +{qual}%"),
                ],
                requirements: svec(&["Requires Level 70, 155 Int"]),
                sec_descr_text: "Creates a magical brand which attaches to nearby enemies.".to_string(),
                explicit_mods: svec(&[
                    "Deals 612 to 918 Lightning Damage",
                    "Activates every 0.50 seconds while Attached",
                ]),
                descr_text: "Place into an item socket of the right colour to gain this skill.".to_string(),
                ..ItemTooltipData::default()
            },
            ..CharacterItem::default()
        }
    };
    let mk_item = |id: &str, name: &str, base: &str, frame: u8, ilvl: u16, w: u8, h: u8, inv: &str| {
        CharacterItem {
            id: id.to_string(),
            name: name.to_string(),
            type_line: base.to_string(),
            base_type: base.to_string(),
            frame_type: frame,
            ilvl,
            w,
            h,
            inventory_id: inv.to_string(),
            identified: true,
            ..CharacterItem::default()
        }
    };

    let equipped = vec![
        CharacterItem {
            fractured: true,
            sockets: make_socks(&["B", "B", "R"]),
            links: 3,
            tooltip: ItemTooltipData {
                properties: svec(&["Wand", "Item Level: 85"]),
                requirements: svec(&["Requires Level 70, 237 Int"]),
                implicit_mods: svec(&["14% increased Cast Speed"]),
                fractured_mods: svec(&["+1 to Level of all Spell Skill Gems"]),
                explicit_mods: svec(&["+1 to Level of all Lightning Spell Skill Gems", "98% increased Spell Damage"]),
                crafted_mods: svec(&["Trigger a Socketed Spell when you Use a Skill"]),
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("wg1", "Arcane Surge Support", 0, 20, 20, true),
                make_gem("wg2", "Flame Dash", 1, 20, 20, false),
            ],
            ..mk_item("w1", "Gale Song", "Profane Wand", 2, 85, 1, 3, "Weapon")
        },
        CharacterItem {
            sockets: make_socks(&["B", "R", "G"]),
            links: 3,
            tooltip: ItemTooltipData {
                properties: svec(&["Chance to Block: 30%", "Armour: 1420", "Energy Shield: 312"]),
                explicit_mods: svec(&[
                    "+5% to maximum Cold Resistance",
                    "Replenishes Energy Shield by 2% of Armour when you Block",
                ]),
                flavour_text: svec(&["In the heart of the glacier, the shield holds."]),
                ..ItemTooltipData::default()
            },
            socketed_items: vec![make_gem("og1", "Tempest Shield", 0, 20, 20, false)],
            ..mk_item("o1", "Aegis Aurora", "Champion Kite Shield", 3, 84, 2, 3, "Offhand")
        },
        CharacterItem {
            sockets: make_socks(&["B", "B", "B"]),
            links: 3,
            tooltip: ItemTooltipData {
                explicit_mods: svec(&["Enemies you Kill have a 20% chance to Explode"]),
                ..ItemTooltipData::default()
            },
            ..mk_item("w2", "Obliteration", "Imbued Wand", 3, 82, 1, 3, "Weapon2")
        },
        CharacterItem {
            corrupted: true,
            sockets: make_socks(&["R", "B", "B", "G"]),
            links: 4,
            tooltip: ItemTooltipData {
                implicit_mods: svec(&["90% Cost & Reservation Multiplier of Socketed Gems"]),
                explicit_mods: svec(&[
                    "21% increased maximum Life, Mana and Global Energy Shield",
                    "Transfiguration of Soul",
                ]),
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("hg1", "Determination", 0, 20, 0, false),
                make_gem("hg2", "Enlighten Support", 1, 4, 0, true),
            ],
            ..mk_item("h1", "Crown of the Inward Eye", "Prophet Crown", 3, 85, 2, 2, "Helm")
        },
        CharacterItem {
            fractured: true,
            searing: true,
            tangled: true,
            sockets: make_socks(&["B", "B", "B", "G", "R", "W"]),
            links: 6,
            tooltip: ItemTooltipData {
                properties: svec(&["Quality: +20%", "Energy Shield: 712", "Item Level: 86"]),
                requirements: svec(&["Requires Level 68, 194 Int"]),
                implicit_mods: svec(&[
                    "14% increased effect of Non-Curse Auras from your Skills",
                    "+2% to all maximum Elemental Resistances",
                ]),
                fractured_mods: svec(&["+122 to maximum Energy Shield"]),
                explicit_mods: svec(&[
                    "108% increased Energy Shield",
                    "+46% to Lightning Resistance",
                    "14% chance to Suppress Spell Damage",
                ]),
                crafted_mods: svec(&["10% of Physical Damage from Hits taken as Fire Damage"]),
                ..ItemTooltipData::default()
            },
            socketed_items: vec![
                make_gem("bg1", "Penance Brand of Dissipation", 0, 21, 20, false),
                make_gem("bg2", "Awakened Lightning Penetration Support", 1, 5, 20, true),
                make_gem("bg3", "Swiftbrand Support", 2, 20, 20, true),
                make_gem("bg4", "Empower Support", 3, 4, 0, true),
                make_gem("bg5", "Inspiration Support", 4, 20, 20, true),
                make_gem("bg6", "Increased Critical Damage Support", 5, 20, 20, true),
            ],
            ..mk_item("b1", "Bramble Shroud", "Vaal Regalia", 2, 86, 2, 3, "BodyArmour")
        },
        CharacterItem {
            tooltip: ItemTooltipData {
                implicit_mods: svec(&["+35 to Strength"]),
                explicit_mods: svec(&[
                    "+42 to Dexterity",
                    "+24% to Fire Resistance",
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you",
                ]),
                flavour_text: svec(&["Rivers of power course through every vein."]),
                ..ItemTooltipData::default()
            },
            ..mk_item("belt1", "Mageblood", "Heavy Belt", 3, 84, 2, 1, "Belt")
        },
        CharacterItem {
            type_line: "Alchemist's Quicksilver Flask of the Cheetah".to_string(),
            tooltip: ItemTooltipData {
                enchant_mods: svec(&["70% increased effect"]),
                implicit_mods: svec(&["40% increased Movement Speed"]),
                explicit_mods: svec(&[
                    "25% increased effect",
                    "14% increased Movement Speed during Effect",
                ]),
                ..ItemTooltipData::default()
            },
            ..mk_item(
                "f0",
                "Alchemist's Quicksilver Flask of the Cheetah",
                "Quicksilver Flask",
                1,
                85,
                1,
                2,
                "Flask",
            )
        },
    ];

    let passive_jewels = vec![
        CharacterItem {
            tooltip: ItemTooltipData {
                explicit_mods: svec(&[
                    "5% increased maximum Energy Shield",
                    "Gain 12% of Maximum Mana as Extra Maximum Energy Shield while affected by Clarity",
                    "+8% Chance to Block Attack Damage while affected by Determination",
                ]),
                ..ItemTooltipData::default()
            },
            ..mk_item("pj1", "Watcher's Eye", "Prismatic Jewel", 3, 86, 1, 1, "PassiveJewels")
        },
        CharacterItem {
            x: 1,
            tooltip: ItemTooltipData {
                enchant_mods: svec(&[
                    "Adds 8 Passive Skills",
                    "2 Added Passive Skills are Jewel Sockets",
                    "Added Small Passive Skills grant: 12% increased Lightning Damage",
                ]),
                explicit_mods: svec(&[
                    "1 Added Passive Skill is Storm Drinker",
                    "1 Added Passive Skill is Sadist",
                    "1 Added Passive Skill is Prismatic Heart",
                ]),
                ..ItemTooltipData::default()
            },
            ..mk_item("pj2", "Vortex Heart", "Large Cluster Jewel", 2, 84, 1, 1, "PassiveJewels")
        },
    ];

    CharacterGearSnapshot {
        character_name: "StormBrandExile".to_string(),
        league: "Covens".to_string(),
        class: "Elementalist".to_string(),
        level: 97,
        fetched_at: now,
        equipped,
        passive_jewels,
        viscera: Vec::new(),
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    }
}
