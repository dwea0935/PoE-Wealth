//! Unified PoE 1 & PoE 2 goal tracking, hydration, and reach-alert notification service.

use std::sync::Arc;

use crate::db::WealthDb;
use crate::goals::{
    build_history_from_sparkline, poe2_goal_db_league_key, send_goal_reached_notification,
    GoalDetailsPayload, TrackedGoal,
};
use crate::poe2_pricing::{resolve_poe2_pricing_league, Poe2PriceTable};
use crate::pricing::{format_chaos_or_div, is_private_league, resolve_pricing_league};

use super::commands::GameEdition;
use super::{TrackerCommand, TrackerHandle, TrackerRuntime, TrackerState};

fn format_poe2_ex_or_div(ex: f64, div_ex: f64, decimals: usize) -> String {
    if div_ex > 0.0 && ex >= div_ex {
        format!("{:.*} div", decimals, ex / div_ex)
    } else {
        format!("{ex:.0} ex")
    }
}

fn poe1_goal_unit_chaos(g: &TrackerState, goal: &TrackedGoal) -> f64 {
    g.lookup_goal_price(goal)
        .map(|e| e.chaos)
        .filter(|&v| v > 0.0)
        .or_else(|| (goal.last_unit_chaos > 0.0).then_some(goal.last_unit_chaos))
        .or_else(|| goal.history.last().map(|p| p.chaos_value))
        .unwrap_or(0.0)
}

fn check_and_fire_goals(g: &mut TrackerState, db: &WealthDb, edition: GameEdition) {
    let (total_budget, div_rate, goals_snap): (f64, f64, Arc<Vec<TrackedGoal>>) = match edition {
        GameEdition::Poe1 => (g.total_chaos, g.divine_chaos(), Arc::clone(&g.goals)),
        GameEdition::Poe2 => (
            g.poe2_total_exalted,
            g.poe2_divine_exalted(),
            Arc::clone(&g.poe2_goals),
        ),
    };

    let mut fired: Vec<(i64, String, u32, f64)> = Vec::new();
    let mut reset_ids: Vec<i64> = Vec::new();

    for goal in goals_snap.iter() {
        if !goal.notify_on_reach {
            continue;
        }
        let unit = match edition {
            GameEdition::Poe1 => poe1_goal_unit_chaos(g, goal),
            GameEdition::Poe2 => g.poe2_goal_unit_exalted(goal),
        };
        let target = unit * goal.target_qty.max(1) as f64;
        if target <= 1.0 {
            continue;
        }
        if total_budget >= target && !goal.notified_reached {
            fired.push((goal.id, goal.name.clone(), goal.target_qty, target));
        } else if total_budget < target * 0.95 && goal.notified_reached {
            reset_ids.push(goal.id);
        }
    }

    let goals_arc = match edition {
        GameEdition::Poe1 => &mut g.goals,
        GameEdition::Poe2 => &mut g.poe2_goals,
    };

    for id in reset_ids {
        let _ = db.set_goal_notified_reached(id, false);
        if let Some(goal) = Arc::make_mut(goals_arc).iter_mut().find(|x| x.id == id) {
            goal.notified_reached = false;
        }
    }

    let mut last_banner: Option<String> = None;
    for (id, name, qty, target) in fired {
        let _ = db.set_goal_notified_reached(id, true);
        if let Some(goal) = Arc::make_mut(goals_arc).iter_mut().find(|x| x.id == id) {
            goal.notified_reached = true;
        }
        let qty_pfx = if qty > 1 { format!("{qty}x ") } else { String::new() };
        let (title, body, banner) = match edition {
            GameEdition::Poe1 => (
                format!("Goal Reached: {qty_pfx}{name}"),
                format!(
                    "Budget {} covers target price {} (Stash).",
                    format_chaos_or_div(total_budget, div_rate),
                    format_chaos_or_div(target, div_rate)
                ),
                format!("Goal reached: {qty_pfx}{name}. Desktop alert sent."),
            ),
            GameEdition::Poe2 => (
                format!("PoE 2 Goal Reached: {qty_pfx}{name}"),
                format!(
                    "Budget {} covers target price {} (PoE 2 Stash).",
                    format_poe2_ex_or_div(total_budget, div_rate, 2),
                    format_poe2_ex_or_div(target, div_rate, 2)
                ),
                format!("PoE 2 goal reached: {qty_pfx}{name}. Desktop alert sent."),
            ),
        };
        send_goal_reached_notification(&title, &body);
        last_banner = Some(banner);
    }

    if let Some(banner) = last_banner {
        match edition {
            GameEdition::Poe1 => g.status_banner = banner,
            GameEdition::Poe2 => g.poe2_status_banner = banner,
        }
    }
}

pub(super) fn check_and_fire_goal_notifications(g: &mut TrackerState, db: &WealthDb) {
    check_and_fire_goals(g, db, GameEdition::Poe1);
}

pub(super) fn check_and_fire_poe2_goal_notifications(g: &mut TrackerState, db: &WealthDb) {
    check_and_fire_goals(g, db, GameEdition::Poe2);
}

pub(super) fn spawn_goal_details_fetch(
    handle: &TrackerHandle,
    goal_id: i64,
    http_pool: &reqwest::Client,
) {
    let (league, name, variant, raw_cat, fallback_entry, fallback_icon, div_rate) = {
        let g = handle.state.lock();
        let Some(goal) = g.goals.iter().find(|x| x.id == goal_id) else {
            return;
        };
        let fallback_entry = g.lookup_goal_price(goal).cloned();
        let fallback_icon = g
            .items
            .iter()
            .find(|it| it.name.eq_ignore_ascii_case(&goal.name) && !it.icon.is_empty())
            .map(|it| it.icon.clone())
            .unwrap_or_default();
        let price_league = if is_private_league(&goal.league)
            && g.prices.league.eq_ignore_ascii_case(&goal.league)
            && g.prices.total_entries > 0
        {
            goal.league.clone()
        } else {
            resolve_pricing_league(&goal.league, &g.league_catalog)
        };
        (
            price_league,
            goal.name.clone(),
            goal.variant.clone(),
            goal.raw_category.clone(),
            fallback_entry,
            fallback_icon,
            g.divine_chaos(),
        )
    };

    let tx = handle.cmd_tx.clone();
    let client = http_pool.clone();
    tokio::spawn(async move {
        if let Ok(mut payload) = crate::goals::fetch_goal_item_details_with_client(
            &client,
            &league,
            &name,
            &variant,
            &raw_cat,
            fallback_entry.as_ref(),
            div_rate,
        )
        .await
        {
            if payload.icon.is_empty() && !fallback_icon.is_empty() {
                payload.icon = fallback_icon;
            }
            let _ = tx.send(TrackerCommand::GoalDetailsLoaded {
                id: goal_id,
                payload,
            });
        }
    });
}

/// Identifies PoE 2 goals whose persisted tooltip/history are stale or scaled against an older
/// or cross-league Divine/Exalted ratio so chart points always agree with live Goal Tracking.
pub(super) fn stale_poe2_goal_ids_for_prices(
    goals: &[TrackedGoal],
    prices: &Poe2PriceTable,
) -> Vec<i64> {
    let mut out = Vec::new();
    for g in goals {
        if crate::goals::goal_needs_refresh(g) {
            out.push(g.id);
            continue;
        }
        if prices.total_entries > 0
            && prices.divine_exalted > 0.0
            && g.variant.trim().is_empty()
        {
            if let Some(entry) = prices.by_name.get(&g.name.trim().to_ascii_lowercase()) {
                if entry.exalted_value > 0.0 {
                    let hist_last = g.history.last().map(|p| p.chaos_value).unwrap_or(0.0);
                    let hist_drift = hist_last > 0.0
                        && ((hist_last - entry.exalted_value).abs() / entry.exalted_value) > 0.08;
                    let unit_drift = g.last_unit_chaos > 0.0
                        && ((g.last_unit_chaos - entry.exalted_value).abs() / entry.exalted_value)
                            > 0.08;
                    if hist_drift || unit_drift {
                        out.push(g.id);
                    }
                }
            }
        }
    }
    out
}

struct Poe2GoalFetchRequest {
    db_league_key: String,
    price_league: String,
    name: String,
    variant: String,
    raw_cat: String,
    api_type: String,
    details_id: String,
    scout_league: String,
    scout_item_id: Option<u64>,
    scout_exalted_scale: f64,
    fallback_base_type: String,
    fallback_listing_count: u32,
    fallback_exalted: f64,
    divine_exalted: f64,
    divine_chaos: f64,
    mirror_divine: f64,
    fallback_icon: String,
    fallback_sparkline: Vec<f32>,
}

pub(super) fn spawn_poe2_goal_details_fetch(
    handle: &TrackerHandle,
    goal_id: i64,
    http_pool: &reqwest::Client,
) {
    let req = {
        let g = handle.state.lock();
        let Some(goal) = g.poe2_goals.iter().find(|x| x.id == goal_id) else {
            return;
        };
        let resolved_league =
            resolve_poe2_pricing_league(&g.config.poe2_league, &g.poe2_league_catalog);
        if g.poe2_prices_loading
            && (g.poe2_prices.total_entries == 0
                || !g.poe2_prices.league.eq_ignore_ascii_case(&resolved_league))
        {
            return;
        }
        let entry = g.lookup_poe2_goal_price(goal);
        let price_league =
            if !g.poe2_prices.league.trim().is_empty() && g.poe2_prices.total_entries > 0 {
                g.poe2_prices.league.clone()
            } else {
                resolved_league
            };
        let divine_exalted = g.poe2_divine_exalted();
        let scout_league = g.poe2_prices.scout_league.clone();
        let scout_div = g.poe2_prices.scout_divine_exalted;
        let scout_exalted_scale = if scout_league.eq_ignore_ascii_case(&price_league)
            || scout_div <= 0.0
            || divine_exalted <= 0.0
        {
            1.0
        } else {
            divine_exalted / scout_div
        };
        Poe2GoalFetchRequest {
            db_league_key: poe2_goal_db_league_key(&g.config.poe2_league),
            price_league,
            name: goal.name.clone(),
            variant: goal.variant.clone(),
            raw_cat: goal.raw_category.clone(),
            api_type: entry
                .map(|e| e.api_type.clone())
                .unwrap_or_else(|| "Currency".to_string()),
            details_id: entry.map(|e| e.details_id.clone()).unwrap_or_default(),
            scout_league,
            scout_item_id: entry.and_then(|e| e.scout_item_id),
            scout_exalted_scale,
            fallback_base_type: entry
                .map(|e| e.base_type.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| goal.base_type.clone()),
            fallback_listing_count: entry
                .map(|e| e.listing_count)
                .filter(|&c| c > 0)
                .unwrap_or(goal.listing_count),
            fallback_exalted: entry
                .map(|e| e.exalted_value)
                .filter(|&v| v > 0.0)
                .unwrap_or(goal.last_unit_chaos),
            divine_exalted,
            divine_chaos: g.poe2_prices.divine_chaos,
            mirror_divine: g
                .poe2_prices
                .divine_value_of("Mirror of Kalandra")
                .unwrap_or(0.0),
            fallback_icon: g
                .poe2_prices
                .icon_for(&goal.name)
                .unwrap_or(&goal.icon)
                .to_string(),
            fallback_sparkline: entry.map(|e| e.sparkline.clone()).unwrap_or_default(),
        }
    };

    let tx = handle.cmd_tx.clone();
    let client = http_pool.clone();
    let trade_search_limiter = handle.trade_search_limiter.clone();
    let trade_fetch_limiter = handle.trade_fetch_limiter.clone();
    tokio::spawn(async move {
        let payload = crate::goals::fetch_poe2_goal_item_details_with_client(
            &client,
            &trade_search_limiter,
            &trade_fetch_limiter,
            &req.price_league,
            &req.name,
            &req.variant,
            &req.raw_cat,
            &req.api_type,
            &req.details_id,
            &req.scout_league,
            req.scout_item_id,
            req.scout_exalted_scale,
            &req.fallback_base_type,
            req.fallback_listing_count,
            req.fallback_exalted,
            req.divine_exalted,
            req.divine_chaos,
            req.mirror_divine,
            &req.fallback_icon,
            &req.fallback_sparkline,
        )
        .await;
        let _ = tx.send(TrackerCommand::Poe2GoalDetailsLoaded {
            id: goal_id,
            db_league_key: req.db_league_key,
            payload,
        });
    });
}

impl TrackerRuntime {
    fn db_league_key_for_edition(&self, edition: GameEdition) -> String {
        let g = self.handle.state.lock();
        match edition {
            GameEdition::Poe1 => g.config.league.clone(),
            GameEdition::Poe2 => poe2_goal_db_league_key(&g.config.poe2_league),
        }
    }

    fn reload_goals_for_edition(&self, g: &mut TrackerState, edition: GameEdition, db_key: &str) {
        let loaded = Arc::new(self.db.load_goals(db_key).unwrap_or_default());
        match edition {
            GameEdition::Poe1 => g.goals = loaded,
            GameEdition::Poe2 => g.poe2_goals = loaded,
        }
    }

    fn remove_goal(&self, id: i64, edition: GameEdition) {
        let db_key = self.db_league_key_for_edition(edition);
        let _ = self.db.delete_goal(id);
        let mut g = self.handle.state.lock();
        self.reload_goals_for_edition(&mut g, edition, &db_key);
        drop(g);
        self.handle.request_repaint();
    }

    fn set_active_goal(&self, id: i64, edition: GameEdition) {
        let db_key = self.db_league_key_for_edition(edition);
        let _ = self.db.set_active_goal(&db_key, id);
        let mut g = self.handle.state.lock();
        self.reload_goals_for_edition(&mut g, edition, &db_key);
        drop(g);
        self.handle.request_repaint();
    }

    fn set_goal_quantity(&self, id: i64, qty: u32, edition: GameEdition) {
        let db_key = self.db_league_key_for_edition(edition);
        let clamped = qty.clamp(1, 9999);
        let _ = self.db.set_goal_qty(id, clamped);
        let mut g = self.handle.state.lock();
        self.reload_goals_for_edition(&mut g, edition, &db_key);
        check_and_fire_goals(&mut g, &self.db, edition);
        drop(g);
        self.handle.request_repaint();
    }

    fn toggle_goal_notify(&self, id: i64, edition: GameEdition) {
        let (db_key, next_enabled) = {
            let g = self.handle.state.lock();
            let (key, list) = match edition {
                GameEdition::Poe1 => (g.config.league.clone(), &g.goals),
                GameEdition::Poe2 => (poe2_goal_db_league_key(&g.config.poe2_league), &g.poe2_goals),
            };
            let cur = list
                .iter()
                .find(|x| x.id == id)
                .map(|x| x.notify_on_reach)
                .unwrap_or(false);
            (key, !cur)
        };
        let _ = self.db.set_goal_notify(id, next_enabled);
        let mut g = self.handle.state.lock();
        self.reload_goals_for_edition(&mut g, edition, &db_key);
        let goal_name = match edition {
            GameEdition::Poe1 => g.goals.iter().find(|x| x.id == id).map(|x| x.name.clone()),
            GameEdition::Poe2 => g.poe2_goals.iter().find(|x| x.id == id).map(|x| x.name.clone()),
        };
        if let Some(name) = goal_name {
            match edition {
                GameEdition::Poe1 => {
                    g.status_banner = if next_enabled {
                        format!(
                            "Goal alert armed for {name} (right-click bell to test desktop notification)."
                        )
                    } else {
                        format!("Goal alert muted for {name}.")
                    };
                }
                GameEdition::Poe2 => {
                    g.poe2_status_banner = if next_enabled {
                        format!("PoE 2 goal alert armed for {name} (right-click bell to test).")
                    } else {
                        format!("PoE 2 goal alert muted for {name}.")
                    };
                }
            }
        }
        if next_enabled {
            check_and_fire_goals(&mut g, &self.db, edition);
        }
        drop(g);
        self.handle.request_repaint();
    }

    fn test_goal_notification(&self, id: i64, edition: GameEdition) {
        let g = self.handle.state.lock();
        match edition {
            GameEdition::Poe1 => {
                if let Some(goal) = g.goals.iter().find(|x| x.id == id) {
                    let div_rate = g.divine_chaos();
                    let target_c = poe1_goal_unit_chaos(&g, goal) * goal.target_qty.max(1) as f64;
                    send_goal_reached_notification(
                        &format!("PoE Wealth Alert Test: {}", goal.name),
                        &format!(
                            "Desktop alert active. Budget {} / Target {}.",
                            format_chaos_or_div(g.total_chaos, div_rate),
                            format_chaos_or_div(target_c, div_rate)
                        ),
                    );
                }
            }
            GameEdition::Poe2 => {
                if let Some(goal) = g.poe2_goals.iter().find(|x| x.id == id) {
                    let div_ex = g.poe2_divine_exalted();
                    let target_ex = g.poe2_goal_unit_exalted(goal) * goal.target_qty.max(1) as f64;
                    send_goal_reached_notification(
                        &format!("PoE 2 Goal Alert Test: {}", goal.name),
                        &format!(
                            "Desktop alert active. Target cost: {}.",
                            format_poe2_ex_or_div(target_ex, div_ex, 2)
                        ),
                    );
                }
            }
        }
    }

    pub(super) async fn handle_goals_command(&mut self, cmd: TrackerCommand) {
        match cmd {
            TrackerCommand::AddTrackedGoal {
                name,
                variant,
                raw_category,
            } => {
                let league = self.handle.state.lock().config.league.clone();
                match self
                    .db
                    .upsert_tracked_goal(&league, &name, &variant, &raw_category)
                {
                    Ok(id) => {
                        let seed_payload = {
                            let g = self.handle.state.lock();
                            let fallback_icon = g
                                .items
                                .iter()
                                .find(|it| {
                                    it.name.eq_ignore_ascii_case(&name) && !it.icon.is_empty()
                                })
                                .map(|it| it.icon.clone())
                                .unwrap_or_default();
                            let matched_price = g
                                .prices
                                .by_name
                                .get(&name.to_ascii_lowercase())
                                .and_then(|rows| {
                                    rows.iter()
                                        .find(|e| {
                                            e.variant.eq_ignore_ascii_case(&variant)
                                                && (raw_category.is_empty()
                                                    || e.category
                                                        .eq_ignore_ascii_case(&raw_category))
                                        })
                                        .or_else(|| {
                                            rows.iter().find(|e| {
                                                e.category.eq_ignore_ascii_case(&raw_category)
                                            })
                                        })
                                        .or_else(|| rows.first())
                                });
                            let last_unit_chaos = matched_price.map(|e| e.chaos).unwrap_or(0.0);
                            let spark_hist = matched_price
                                .map(|e| build_history_from_sparkline(e.chaos, &e.sparkline))
                                .unwrap_or_default();
                            (!fallback_icon.is_empty()
                                || !spark_hist.is_empty()
                                || last_unit_chaos > 0.0)
                                .then(|| GoalDetailsPayload {
                                    icon: fallback_icon,
                                    item_class: crate::goals::canonical_item_class(
                                        &raw_category,
                                        None,
                                    ),
                                    last_unit_chaos,
                                    history: spark_hist,
                                    ..GoalDetailsPayload::default()
                                })
                        };
                        if let Some(seed) = seed_payload {
                            let _ = self.db.update_goal_details(id, &seed);
                        }
                        let mut g = self.handle.state.lock();
                        g.goals = Arc::new(self.db.load_goals(&league).unwrap_or_default());
                        g.status_banner = format!(
                            "Added \"{name}\" to tracked goals. Loading poe.ninja stats..."
                        );
                        drop(g);
                        self.handle.request_repaint();
                        spawn_goal_details_fetch(&self.handle, id, &self.http_pool);
                    }
                    Err(err) => {
                        self.handle.state.lock().last_error =
                            Some(format!("Failed tracking goal: {err}"));
                        self.handle.request_repaint();
                    }
                }
            }
            TrackerCommand::RemoveTrackedGoal(id) => self.remove_goal(id, GameEdition::Poe1),
            TrackerCommand::RemovePoe2TrackedGoal(id) => self.remove_goal(id, GameEdition::Poe2),
            TrackerCommand::SetActiveGoal(id) => self.set_active_goal(id, GameEdition::Poe1),
            TrackerCommand::SetPoe2ActiveGoal(id) => self.set_active_goal(id, GameEdition::Poe2),
            TrackerCommand::SetGoalQuantity { id, qty } => {
                self.set_goal_quantity(id, qty, GameEdition::Poe1)
            }
            TrackerCommand::SetPoe2GoalQuantity { id, qty } => {
                self.set_goal_quantity(id, qty, GameEdition::Poe2)
            }
            TrackerCommand::ToggleGoalNotify(id) => {
                self.toggle_goal_notify(id, GameEdition::Poe1)
            }
            TrackerCommand::TogglePoe2GoalNotify(id) => {
                self.toggle_goal_notify(id, GameEdition::Poe2)
            }
            TrackerCommand::TestGoalNotification(id) => {
                self.test_goal_notification(id, GameEdition::Poe1)
            }
            TrackerCommand::TestPoe2GoalNotification(id) => {
                self.test_goal_notification(id, GameEdition::Poe2)
            }
            TrackerCommand::RefreshGoalDetails(id) => {
                spawn_goal_details_fetch(&self.handle, id, &self.http_pool);
            }
            TrackerCommand::RefreshPoe2GoalDetails(id) => {
                spawn_poe2_goal_details_fetch(&self.handle, id, &self.http_pool);
            }
            TrackerCommand::GoalDetailsLoaded { id, payload } => {
                let league = self.handle.state.lock().config.league.clone();
                let _ = self.db.update_goal_details(id, &payload);
                let mut g = self.handle.state.lock();
                g.goals = Arc::new(self.db.load_goals(&league).unwrap_or_default());
                if let Some(goal) = g.goals.iter().find(|x| x.id == id) {
                    g.status_banner = format!(
                        "Updated goal details for {} ({} historic points)",
                        goal.name,
                        goal.history.len()
                    );
                }
                check_and_fire_goal_notifications(&mut g, &self.db);
                drop(g);
                self.handle.request_repaint();
            }
            TrackerCommand::AddPoe2TrackedGoal { name, raw_category } => {
                let db_key = self.db_league_key_for_edition(GameEdition::Poe2);
                match self
                    .db
                    .upsert_tracked_goal(&db_key, &name, "", &raw_category)
                {
                    Ok(id) => {
                        let seed_payload = {
                            let g = self.handle.state.lock();
                            let matched =
                                g.poe2_prices.by_name.get(&name.trim().to_ascii_lowercase());
                            let fallback_icon =
                                g.poe2_prices.icon_for(&name).unwrap_or("").to_string();
                            let last_unit_ex = matched
                                .map(|e| e.exalted_value)
                                .filter(|&v| v > 0.0)
                                .unwrap_or(0.0);
                            let spark_hist = matched
                                .map(|e| {
                                    build_history_from_sparkline(e.exalted_value, &e.sparkline)
                                })
                                .unwrap_or_default();
                            let base_type =
                                matched.map(|e| e.base_type.clone()).unwrap_or_default();
                            let listing_count = matched
                                .map(|e| {
                                    if e.listing_count > 0 {
                                        e.listing_count
                                    } else {
                                        e.volume_divine
                                            .round()
                                            .clamp(0.0, u32::MAX as f64)
                                            as u32
                                    }
                                })
                                .unwrap_or(0);
                            (!fallback_icon.is_empty()
                                || !spark_hist.is_empty()
                                || last_unit_ex > 0.0
                                || !base_type.is_empty())
                                .then(|| GoalDetailsPayload {
                                    icon: fallback_icon,
                                    base_type,
                                    item_class: crate::goals::canonical_item_class(
                                        &raw_category,
                                        None,
                                    ),
                                    listing_count,
                                    last_unit_chaos: last_unit_ex,
                                    history: spark_hist,
                                    ..GoalDetailsPayload::default()
                                })
                        };
                        if let Some(seed) = seed_payload {
                            let _ = self.db.update_goal_details(id, &seed);
                        }
                        let mut g = self.handle.state.lock();
                        g.poe2_goals = Arc::new(self.db.load_goals(&db_key).unwrap_or_default());
                        g.poe2_status_banner = format!(
                            "Added \"{name}\" to PoE 2 goals. Loading poe2db.tw stats..."
                        );
                        drop(g);
                        self.handle.request_repaint();
                        spawn_poe2_goal_details_fetch(&self.handle, id, &self.http_pool);
                    }
                    Err(err) => {
                        self.handle.state.lock().poe2_status_banner =
                            format!("Failed tracking PoE 2 goal: {err}");
                        self.handle.request_repaint();
                    }
                }
            }
            TrackerCommand::SetPoe2GoalVariant { id, variant } => {
                let (db_key, goal_name) = {
                    let g = self.handle.state.lock();
                    let name = g
                        .poe2_goals
                        .iter()
                        .find(|x| x.id == id)
                        .map(|x| x.name.clone())
                        .unwrap_or_default();
                    (poe2_goal_db_league_key(&g.config.poe2_league), name)
                };
                let canonical_var = if crate::goals::is_poe2_mageblood_goal(&goal_name) {
                    let slots = crate::goals::parse_poe2_mageblood_slots(&variant);
                    crate::goals::format_poe2_mageblood_variant(&slots)
                } else {
                    variant.trim().to_string()
                };
                let target_id = self.db.set_goal_variant(id, &canonical_var).unwrap_or(id);
                {
                    let mut g = self.handle.state.lock();
                    g.poe2_goals = Arc::new(self.db.load_goals(&db_key).unwrap_or_default());
                    g.poe2_status_banner = if canonical_var.is_empty() {
                        format!("Cleared {goal_name} affix filters. Refreshing base price...")
                    } else {
                        format!("Fetching live Trade 2 listings for {goal_name} ({canonical_var})...")
                    };
                }
                self.handle.request_repaint();
                spawn_poe2_goal_details_fetch(&self.handle, target_id, &self.http_pool);
            }
            TrackerCommand::Poe2GoalDetailsLoaded {
                id,
                db_league_key,
                payload,
            } => {
                let _ = self.db.update_goal_details(id, &payload);
                let mut g = self.handle.state.lock();
                let cur_key = poe2_goal_db_league_key(&g.config.poe2_league);
                if cur_key == db_league_key {
                    g.poe2_goals = Arc::new(self.db.load_goals(&cur_key).unwrap_or_default());
                    if let Some(goal) = g.poe2_goals.iter().find(|x| x.id == id) {
                        g.poe2_status_banner = if !goal.variant.trim().is_empty()
                            && crate::goals::is_poe2_mageblood_goal(&goal.name)
                        {
                            if goal.listing_count > 0 {
                                let price_s = format_poe2_ex_or_div(
                                    goal.last_unit_chaos,
                                    g.poe2_divine_exalted(),
                                    1,
                                );
                                format!(
                                    "Updated {} ({}): {} ({} live Trade 2 listings)",
                                    goal.name, goal.variant, price_s, goal.listing_count
                                )
                            } else {
                                format!(
                                    "No live Trade 2 listings found for {} ({}); showing base price.",
                                    goal.name, goal.variant
                                )
                            }
                        } else {
                            format!(
                                "Updated PoE 2 goal details for {} ({} historic points)",
                                goal.name,
                                goal.history.len()
                            )
                        };
                    }
                    check_and_fire_poe2_goal_notifications(&mut g, &self.db);
                }
                drop(g);
                self.handle.request_repaint();
            }
            _ => unreachable!(),
        }
    }
}
