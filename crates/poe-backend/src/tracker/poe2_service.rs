//! Path of Exile 2 leagues, pricing, OAuth characters, screenshot stash tabs, and snapshots.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::config::{
    revoke_screenshot_consent, save_config, save_oauth_tokens, save_screenshot_consent,
    set_screen_capture_consent,
};
use crate::db::{Poe2SnapshotItemEntry, WealthDb};
use crate::goals::poe2_goal_db_league_key;
use crate::poe2_api::{
    build_poe2_sorted_league_list, fetch_oauth_poe2_account_leagues, fetch_oauth_poe2_characters,
    fetch_oauth_profile, fetch_poe2_public_leagues,
};
use crate::poe2_pricing::{format_poe2_rate, resolve_poe2_pricing_league, Poe2PriceTable};
use crate::poe2_screenshot::{
    parse_poe2_stash_screenshot_bytes, warm_poe2_icons_for_tab_kind,
};
use crate::poe_api::CharacterSummary;

use super::goals_service::{
    check_and_fire_poe2_goal_notifications, spawn_poe2_goal_details_fetch,
    stale_poe2_goal_ids_for_prices,
};
use super::{format_grouped_int, TrackerCommand, TrackerRuntime, TrackerState};

pub(super) fn rebuild_poe2_available_leagues(g: &mut TrackerState) {
    g.poe2_available_leagues = build_poe2_sorted_league_list(
        &g.poe2_league_catalog,
        &g.poe2_characters,
        &g.poe2_account_leagues,
        &g.config.poe2_league,
    );
}

pub(super) fn reload_poe2_stash_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_tabs = Arc::new(db.load_poe2_tabs(&lg).unwrap_or_default());
    g.poe2_raw_items = Arc::new(db.load_poe2_items(&lg).unwrap_or_default());
    g.poe2_snapshots = Arc::new(db.load_poe2_snapshots(&lg).unwrap_or_default());
    g.recompute_poe2_valuation();
    check_and_fire_poe2_goal_notifications(g, db);
}

pub(super) fn reload_poe2_items_only_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_tabs = Arc::new(db.load_poe2_tabs(&lg).unwrap_or_default());
    g.poe2_raw_items = Arc::new(db.load_poe2_items(&lg).unwrap_or_default());
    g.recompute_poe2_valuation();
    check_and_fire_poe2_goal_notifications(g, db);
}

pub(super) fn reload_poe2_snapshots_only_from_db(g: &mut TrackerState, db: &WealthDb) {
    let lg = g.config.poe2_league.clone();
    g.poe2_snapshots = Arc::new(db.load_poe2_snapshots(&lg).unwrap_or_default());
    g.rebuild_poe2_net_worth_history();
}

pub(super) fn build_poe2_snapshot_entries(g: &TrackerState) -> Vec<Poe2SnapshotItemEntry> {
    let mut agg: HashMap<String, Poe2SnapshotItemEntry> = HashMap::new();
    for row in g.poe2_priced_items.iter() {
        let key = row.name.trim().to_ascii_lowercase();
        let entry = agg.entry(key).or_insert_with(|| Poe2SnapshotItemEntry {
            name: row.name.clone(),
            category: row.category.clone(),
            quantity: 0,
            unit_exalted: row.unit_exalted,
            icon: row.icon.clone(),
        });
        entry.quantity = entry.quantity.saturating_add(row.quantity);
        if row.unit_exalted > 0.0 {
            entry.unit_exalted = row.unit_exalted;
        }
        if entry.icon.is_empty() && !row.icon.is_empty() {
            entry.icon = row.icon.clone();
        }
    }
    let mut out: Vec<Poe2SnapshotItemEntry> = agg.into_values().collect();
    out.sort_by(|a, b| {
        (b.unit_exalted * b.quantity as f64)
            .total_cmp(&(a.unit_exalted * a.quantity as f64))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub(super) fn pick_default_poe2_character(
    chars: &[CharacterSummary],
    league: &str,
    current: &str,
) -> String {
    let cur = current.trim();
    if !cur.is_empty()
        && chars
            .iter()
            .any(|c| c.league.eq_ignore_ascii_case(league) && c.name.eq_ignore_ascii_case(cur))
    {
        return cur.to_string();
    }
    chars
        .iter()
        .filter(|c| c.league.eq_ignore_ascii_case(league))
        .max_by(|a, b| a.level.cmp(&b.level).then_with(|| b.name.cmp(&a.name)))
        .map(|c| c.name.clone())
        .unwrap_or_default()
}

impl TrackerRuntime {
    pub(super) async fn handle_poe2_command(&mut self, cmd: TrackerCommand) {
        match cmd {
        TrackerCommand::FetchPoe2Leagues => {
            let tx = self.handle.cmd_tx.clone();
            let http_c = self.http_pool.clone();
            tokio::spawn(async move {
                let res = fetch_poe2_public_leagues(&http_c)
                    .await
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(TrackerCommand::Poe2PublicLeaguesLoaded(res));
            });
        }
        TrackerCommand::Poe2PublicLeaguesLoaded(res) => {
            if let Ok(catalog) = res {
                let mut switched_poe2_league = false;
                let mut g = self.handle.state.lock();
                let count = catalog.all_leagues.len();
                let chal = catalog.current_challenge.clone();
                g.poe2_league_catalog = catalog;
                let has_chars_in_current = g
                    .poe2_characters
                    .iter()
                    .any(|c| c.league.eq_ignore_ascii_case(&g.config.poe2_league));
                if !has_chars_in_current
                    && g.config.poe2_league.eq_ignore_ascii_case("Standard")
                {
                    if let Some(ref c) = chal {
                        g.config.poe2_league = c.clone();
                        let _ = save_config(&g.config);
                        g.poe2_goals = Arc::new(
                            self.db.load_goals(&poe2_goal_db_league_key(&g.config.poe2_league))
                                .unwrap_or_default(),
                        );
                        reload_poe2_stash_from_db(&mut g, &self.db);
                        switched_poe2_league = true;
                    }
                }
                rebuild_poe2_available_leagues(&mut g);
                if !g.oauth_in_flight
                    && !g.poe2_characters_loading
                    && !g.poe2_prices_loading
                {
                    if g.poe2_prices.total_entries > 0
                        && g.poe2_prices.divine_exalted > 0.0
                    {
                        g.poe2_status_banner = format!(
                            "Loaded {} {} PoE 2 prices (1 div = {} ex) · {count} leagues",
                            g.poe2_prices.total_entries,
                            g.poe2_prices.league,
                            format_poe2_rate(g.poe2_prices.divine_exalted)
                        );
                    } else if g.oauth_connected {
                        g.poe2_status_banner = format!(
                            "Loaded {count} PoE 2 leagues ({} account characters).",
                            g.poe2_characters.len()
                        );
                    } else if g.is_account_bound() {
                        g.poe2_status_banner = format!(
                            "Shared GGG account ({}) | {count} live PoE 2 leagues ready.",
                            g.config.account_name
                        );
                    } else {
                        g.poe2_status_banner = format!(
                            "Loaded {count} live PoE 2 leagues. Open Settings to sign in."
                        );
                    }
                }
                drop(g);
                if switched_poe2_league
                    && self.handle.active_game_mode() == crate::config::GameMode::Poe2
                {
                    let _ = self.handle
                        .cmd_tx
                        .send(TrackerCommand::RefreshPoe2Prices { force: false });
                }
            }
            self.handle.request_repaint();
        }
        TrackerCommand::FetchPoe2Characters => {
            let active_token = match self.oauth_tokens.clone() {
                None => {
                    let mut g = self.handle.state.lock();
                    g.poe2_characters_loading = false;
                    g.poe2_status_banner =
                        "Connect GGG OAuth 2.1 in Settings to load PoE 2 characters."
                            .to_string();
                    drop(g);
                    self.handle.request_repaint();
                    return;
                }
                Some(bundle) if bundle.is_access_valid() => bundle.access_token,
                Some(bundle) if bundle.can_refresh() => {
                    match crate::oauth::refresh_oauth_token(&self.http_pool, &bundle).await {
                        Ok(refreshed) => {
                            let tok = refreshed.access_token.clone();
                            let _ = save_oauth_tokens(Some(&refreshed));
                            self.oauth_tokens = Some(refreshed);
                            tok
                        }
                        Err(err) => {
                            let mut g = self.handle.state.lock();
                            g.oauth_connected = false;
                            g.poe2_characters_loading = false;
                            g.oauth_error = Some(format!(
                                "OAuth token refresh failed: {err:#}"
                            ));
                            drop(g);
                            self.handle.request_repaint();
                            return;
                        }
                    }
                }
                Some(_) => {
                    let mut g = self.handle.state.lock();
                    g.oauth_connected = false;
                    g.poe2_characters_loading = false;
                    g.oauth_error = Some(
                        "OAuth access token expired. Sign in again in Settings."
                            .to_string(),
                    );
                    drop(g);
                    self.handle.request_repaint();
                    return;
                }
            };

            {
                let mut g = self.handle.state.lock();
                g.poe2_characters_loading = true;
                g.oauth_error = None;
                g.poe2_status_banner =
                    "Fetching PoE 2 profile, leagues, and characters from GGG..."
                        .to_string();
            }
            self.handle.request_repaint();
            let tx = self.handle.cmd_tx.clone();
            let http_c = self.http_pool.clone();
            tokio::spawn(async move {
                let (prof_res, leagues_res, chars_res) = tokio::join!(
                    fetch_oauth_profile(&http_c, &active_token),
                    fetch_oauth_poe2_account_leagues(&http_c, &active_token),
                    fetch_oauth_poe2_characters(&http_c, &active_token),
                );
                let _ = tx.send(TrackerCommand::Poe2AccountDataLoaded {
                    profile: prof_res.map_err(|e| format!("{e:#}")),
                    leagues: leagues_res.map_err(|e| format!("{e:#}")),
                    characters: chars_res.map_err(|e| format!("{e:#}")),
                });
            });
        }
        TrackerCommand::Poe2AccountDataLoaded {
            profile,
            leagues,
            characters,
        } => {
            let mut g = self.handle.state.lock();
            g.poe2_characters_loading = false;
            if let Ok(prof) = profile {
                let pname = prof.name.trim().to_string();
                if !pname.is_empty() {
                    g.oauth_account_name = pname.clone();
                    if let Some(ref mut tok) = self.oauth_tokens {
                        if tok.account_name != pname || tok.account_uuid != prof.uuid {
                            tok.account_name = pname.clone();
                            tok.account_uuid = prof.uuid.clone();
                            let _ = save_oauth_tokens(Some(tok));
                        }
                    }
                    if g.config.account_name.trim().is_empty() {
                        g.config.account_name = pname;
                    }
                }
            }
            if let Ok(acct_leagues) = leagues {
                g.poe2_account_leagues = acct_leagues;
            }
            match characters {
                Ok(chars) => {
                    let _ = self.db.replace_poe2_characters(&chars);
                    let total_chars = chars.len();
                    let distinct_leagues: HashSet<String> = chars
                        .iter()
                        .map(|c| c.league.to_ascii_lowercase())
                        .filter(|l| !l.is_empty())
                        .collect();
                    g.poe2_characters = Arc::new(chars);
                    rebuild_poe2_available_leagues(&mut g);

                    // Auto-select the highest-priority league that actually has PoE 2 characters
                    let mut switched_league = false;
                    let has_in_cur = g.poe2_characters.iter().any(|c| {
                        c.league.eq_ignore_ascii_case(&g.config.poe2_league)
                    });
                    if !has_in_cur {
                        if let Some(best_lg) = g.poe2_available_leagues.iter().find(|l| {
                            g.poe2_characters
                                .iter()
                                .any(|c| c.league.eq_ignore_ascii_case(l))
                        }) {
                            g.config.poe2_league = best_lg.clone();
                            g.poe2_goals = Arc::new(
                                self.db.load_goals(&poe2_goal_db_league_key(
                                    &g.config.poe2_league,
                                ))
                                .unwrap_or_default(),
                            );
                            reload_poe2_stash_from_db(&mut g, &self.db);
                            switched_league = true;
                        }
                    }
                    g.config.poe2_character_name = pick_default_poe2_character(
                        &g.poe2_characters,
                        &g.config.poe2_league,
                        &g.config.poe2_character_name,
                    );
                    let _ = save_config(&g.config);
                    g.oauth_error = None;
                    g.poe2_status_banner = if total_chars == 0 {
                        "OAuth 2.1 connected. No PoE 2 characters found on this account."
                            .to_string()
                    } else {
                        format!(
                            "Loaded {total_chars} PoE 2 characters across {} leagues.",
                            distinct_leagues.len().max(1)
                        )
                    };
                    drop(g);
                    if switched_league {
                        let _ = self.handle
                            .cmd_tx
                            .send(TrackerCommand::RefreshPoe2Prices { force: false });
                    }
                    self.handle.request_repaint();
                    return;
                }
                Err(err) => {
                    rebuild_poe2_available_leagues(&mut g);
                    g.oauth_error = Some(err);
                    g.poe2_status_banner =
                        "Could not load PoE 2 characters from GGG.".to_string();
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::SelectPoe2League(league) => {
            let lg = league.trim().to_string();
            if !lg.is_empty() {
                let cfg_to_save = {
                    let mut g = self.handle.state.lock();
                    g.config.poe2_league = lg.clone();
                    g.config.poe2_character_name = pick_default_poe2_character(
                        &g.poe2_characters,
                        &lg,
                        &g.config.poe2_character_name,
                    );
                    g.poe2_goals = Arc::new(
                        self.db.load_goals(&poe2_goal_db_league_key(&lg))
                            .unwrap_or_default(),
                    );
                    reload_poe2_stash_from_db(&mut g, &self.db);
                    rebuild_poe2_available_leagues(&mut g);
                    g.poe2_status_banner = if g.config.poe2_character_name.is_empty() {
                        format!("Active PoE 2 league: {lg}.")
                    } else {
                        format!(
                            "Active PoE 2 league: {lg} ({}).",
                            g.config.poe2_character_name
                        )
                    };
                    g.config.clone()
                };
                let _ = save_config(&cfg_to_save);
                let _ = self.handle
                    .cmd_tx
                    .send(TrackerCommand::RefreshPoe2Prices { force: false });
            }
            self.handle.request_repaint();
        }
        TrackerCommand::SelectPoe2Character(name) => {
            let ch = name.trim().to_string();
            let mut switched_league = false;
            if !ch.is_empty() {
                let cfg_to_save = {
                    let mut g = self.handle.state.lock();
                    if let Some(found) = g
                        .poe2_characters
                        .iter()
                        .find(|c| c.name.eq_ignore_ascii_case(&ch))
                        .cloned()
                    {
                        g.config.poe2_character_name = found.name.clone();
                        if !found.league.trim().is_empty()
                            && !found.league.eq_ignore_ascii_case(&g.config.poe2_league)
                        {
                            g.config.poe2_league = found.league.clone();
                            g.poe2_goals = Arc::new(
                                self.db.load_goals(&poe2_goal_db_league_key(&found.league))
                                    .unwrap_or_default(),
                            );
                            reload_poe2_stash_from_db(&mut g, &self.db);
                            switched_league = true;
                        }
                        rebuild_poe2_available_leagues(&mut g);
                        g.poe2_status_banner = format!(
                            "Active PoE 2 character: {} (Lv. {} {}, {}).",
                            found.name, found.level, found.class, found.league
                        );
                    } else {
                        g.config.poe2_character_name = ch.clone();
                        g.poe2_status_banner =
                            format!("Active PoE 2 character: {ch}.");
                    }
                    g.config.clone()
                };
                let _ = save_config(&cfg_to_save);
            }
            if switched_league {
                let _ = self.handle
                    .cmd_tx
                    .send(TrackerCommand::RefreshPoe2Prices { force: false });
            }
            self.handle.request_repaint();
        }
        TrackerCommand::SavePoe2Settings {
            account_name,
            poe2_league,
            poe2_character_name,
            poe2_client_log_path,
        } => {
            let (cfg_to_save, restart_p2_log) = {
                let mut g = self.handle.state.lock();
                let acct = account_name.trim().to_string();
                if !acct.is_empty() {
                    g.config.account_name = acct;
                }
                let lg = poe2_league.trim().to_string();
                if !lg.is_empty() {
                    g.config.poe2_league = lg;
                }
                g.config.poe2_character_name = if poe2_character_name.trim().is_empty()
                {
                    pick_default_poe2_character(
                        &g.poe2_characters,
                        &g.config.poe2_league,
                        "",
                    )
                } else {
                    poe2_character_name.trim().to_string()
                };
                let prev_p2_log = g.config.poe2_client_log_path.clone();
                g.config.poe2_client_log_path = poe2_client_log_path.trim().to_string();
                g.poe2_goals = Arc::new(
                    self.db.load_goals(&poe2_goal_db_league_key(&g.config.poe2_league))
                        .unwrap_or_default(),
                );
                reload_poe2_stash_from_db(&mut g, &self.db);
                let restart = (g.config.poe2_client_log_path != prev_p2_log)
                    .then(|| g.config.poe2_client_log_path.clone());
                rebuild_poe2_available_leagues(&mut g);
                g.oauth_error = None;
                g.poe2_status_banner = format!(
                    "Saved PoE 2 settings (League: {}).",
                    g.config.poe2_league
                );
                (g.config.clone(), restart)
            };
            if let Some(new_log) = restart_p2_log {
                self.restart_client_log_watcher(super::commands::GameEdition::Poe2, &new_log);
            }
            let _ = save_config(&cfg_to_save);
            let _ = self.handle
                .cmd_tx
                .send(TrackerCommand::RefreshPoe2Prices { force: false });
            self.handle.request_repaint();
        }
        TrackerCommand::RefreshPoe2Prices { force } => {
            let (req_league, resolved_league, already_loading, prev_loaded_table) = {
                let g = self.handle.state.lock();
                let resolved = resolve_poe2_pricing_league(
                    &g.config.poe2_league,
                    &g.poe2_league_catalog,
                );
                let prev = (g.poe2_prices.total_entries > 0
                    && g.poe2_prices.league.eq_ignore_ascii_case(&resolved))
                .then(|| (*g.poe2_prices).clone());
                (
                    g.config.poe2_league.clone(),
                    resolved,
                    g.poe2_prices_loading,
                    prev,
                )
            };
            if already_loading {
                return;
            }
            if force {
                if let Some((ref last_lg, last_at)) = self.last_poe2_price_check {
                    if last_lg.eq_ignore_ascii_case(&resolved_league)
                        && last_at.elapsed() < std::time::Duration::from_secs(45)
                        && prev_loaded_table.is_some()
                    {
                        return;
                    }
                }
            }
            if !force {
                if let Some(cached) = Poe2PriceTable::load_cached(&resolved_league, 25)
                {
                    let stale_ids = {
                        let mut g = self.handle.state.lock();
                        g.poe2_status_banner = format!(
                            "Loaded {} {} PoE 2 prices from cache (1 div = {} ex, {} icons)",
                            cached.total_entries,
                            cached.league,
                            format_poe2_rate(cached.divine_exalted),
                            cached.icons_by_name.len()
                        );
                        g.poe2_prices = Arc::new(cached);
                        g.poe2_prices_gen = g.poe2_prices_gen.wrapping_add(1);
                        g.recompute_poe2_valuation();
                        check_and_fire_poe2_goal_notifications(&mut g, &self.db);
                        stale_poe2_goal_ids_for_prices(&g.poe2_goals, &g.poe2_prices)
                    };
                    for gid in stale_ids {
                        spawn_poe2_goal_details_fetch(&self.handle, gid, &self.http_pool);
                    }
                    self.handle.request_repaint();
                    return;
                }
            }
            {
                let mut g = self.handle.state.lock();
                g.poe2_prices_loading = true;
                g.poe2_status_banner = format!(
                    "Fetching poe.ninja/poe2 prices and icons for {resolved_league}..."
                );
            }
            self.handle.request_repaint();

            let http_c = self.http_pool.clone();
            let tx = self.handle.cmd_tx.clone();
            let prev_for_etag = prev_loaded_table
                .or_else(|| Poe2PriceTable::load_any_cached(&resolved_league));
            tokio::spawn(async move {
                let fallback_perm = if resolved_league.to_ascii_lowercase().starts_with("hc ")
                    || resolved_league.to_ascii_lowercase().contains("hardcore")
                {
                    "Hardcore"
                } else {
                    "Standard"
                };
                let res = match Poe2PriceTable::refresh_live_with_client(
                    &http_c,
                    &resolved_league,
                    prev_for_etag.as_ref(),
                )
                .await
                {
                    Ok(t) if t.total_entries > 0 => Ok(Box::new(t)),
                    _ if !resolved_league.eq_ignore_ascii_case(fallback_perm) => {
                        let perm_prev = Poe2PriceTable::load_any_cached(fallback_perm);
                        Poe2PriceTable::refresh_live_with_client(
                            &http_c,
                            fallback_perm,
                            perm_prev.as_ref(),
                        )
                        .await
                        .map(Box::new)
                        .map_err(|e| format!("{e:#}"))
                    }
                    Ok(t) => Ok(Box::new(t)),
                    Err(e) => Err(format!("{e:#}")),
                };
                let _ = tx.send(TrackerCommand::Poe2PricesLoaded {
                    requested_league: req_league,
                    result: res,
                });
            });
        }
        TrackerCommand::Poe2PricesLoaded {
            requested_league,
            result,
        } => {
            if let Ok(ref t) = result {
                if t.total_entries > 0 {
                    self.last_poe2_price_check =
                        Some((t.league.clone(), std::time::Instant::now()));
                }
            }
            let stale_ids = {
                let mut g = self.handle.state.lock();
                g.poe2_prices_loading = false;
                if !requested_league.eq_ignore_ascii_case(&g.config.poe2_league) {
                    Vec::new()
                } else {
                    match result {
                        Ok(table_box) => {
                            let table = *table_box;
                            if table.total_entries > 0 {
                                g.poe2_status_banner = if table
                                    .league
                                    .eq_ignore_ascii_case(&requested_league)
                                {
                                    format!(
                                        "Synced {} {} PoE 2 prices (1 div = {} ex, {} icons)",
                                        table.total_entries,
                                        table.league,
                                        format_poe2_rate(table.divine_exalted),
                                        table.icons_by_name.len()
                                    )
                                } else {
                                    format!(
                                        "Synced {} {} reference PoE 2 prices for {} (1 div = {} ex)",
                                        table.total_entries,
                                        table.league,
                                        requested_league,
                                        format_poe2_rate(table.divine_exalted)
                                    )
                                };
                                g.poe2_prices = Arc::new(table);
                                g.poe2_prices_gen = g.poe2_prices_gen.wrapping_add(1);
                                g.recompute_poe2_valuation();
                                check_and_fire_poe2_goal_notifications(&mut g, &self.db);
                                stale_poe2_goal_ids_for_prices(
                                    &g.poe2_goals,
                                    &g.poe2_prices,
                                )
                            } else {
                                g.poe2_status_banner = format!(
                                    "No poe.ninja/poe2 prices returned for {requested_league}."
                                );
                                Vec::new()
                            }
                        }
                        Err(err) => {
                            g.poe2_status_banner =
                                format!("poe.ninja/poe2 error: {err}");
                            Vec::new()
                        }
                    }
                }
            };
            for gid in stale_ids {
                spawn_poe2_goal_details_fetch(&self.handle, gid, &self.http_pool);
            }
            self.handle.request_repaint();
        }
        TrackerCommand::UpdatePoe2CurrencyRatePairs(mut pairs) => {
            pairs.retain(|p| !p.base.trim().is_empty() && !p.quote.trim().is_empty());
            pairs.truncate(3);
            if pairs.is_empty() {
                pairs = crate::config::default_poe2_currency_rate_pairs();
            }
            let mut g = self.handle.state.lock();
            g.config.poe2_currency_rate_pairs = pairs;
            let _ = save_config(&g.config);
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::AcceptScreenshotConsent(typed) => {
            let mut g = self.handle.state.lock();
            match save_screenshot_consent(&typed) {
                Ok(consent) => {
                    g.screenshot_consent = Some(consent);
                    g.poe2_parse_error = None;
                    // Seed a default Currency tab if the active PoE 2 league has no virtual tabs yet
                    if g.poe2_tabs.is_empty() {
                        let lg = g.config.poe2_league.clone();
                        let _ = self.db.create_poe2_tab(&lg, "Currency", "Currency");
                        reload_poe2_stash_from_db(&mut g, &self.db);
                    }
                    g.poe2_status_banner = format!(
                        "Offline screenshot import enabled (saved {}).",
                        crate::config::screenshot_consent_path().display()
                    );
                }
                Err(err) => {
                    g.poe2_parse_error = Some(format!("{err:#}"));
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::SetPoe2ScreenCaptureConsent(allowed) => {
            let mut g = self.handle.state.lock();
            match set_screen_capture_consent(allowed) {
                Ok(consent) => {
                    g.screenshot_consent = Some(consent);
                    g.poe2_parse_error = None;
                    g.poe2_status_banner = if allowed {
                        "Interactive screen-region capture enabled (saved in screenshot-consent.json)."
                            .to_string()
                    } else {
                        "Interactive screen-region capture permission revoked."
                            .to_string()
                    };
                }
                Err(err) => {
                    g.poe2_parse_error = Some(format!("{err:#}"));
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::RevokeScreenshotConsent => {
            let _ = revoke_screenshot_consent();
            let mut g = self.handle.state.lock();
            g.screenshot_consent = None;
            g.poe2_pending_parse = None;
            g.poe2_parsing_screenshot = false;
            g.poe2_parse_error = None;
            g.poe2_status_banner =
                "Screenshot import consent revoked and consent file deleted."
                    .to_string();
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::CreatePoe2Tab { name, tab_kind } => {
            let mut g = self.handle.state.lock();
            let lg = g.config.poe2_league.clone();
            match self.db.create_poe2_tab(&lg, &name, &tab_kind) {
                Ok(tab) => {
                    let next_seq = g
                        .poe2_last_created_tab
                        .as_ref()
                        .map_or(1, |(s, _)| s.saturating_add(1));
                    g.poe2_last_created_tab = Some((next_seq, tab.id.clone()));
                    reload_poe2_items_only_from_db(&mut g, &self.db);
                    g.poe2_status_banner = format!(
                        "Created PoE 2 virtual tab \"{}\" ({}).",
                        tab.name, tab.tab_kind
                    );
                }
                Err(err) => {
                    g.poe2_parse_error = Some(format!("Failed creating tab: {err:#}"));
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::UpdatePoe2TabMeta {
            tab_id,
            name,
            tab_kind,
        } => {
            let mut g = self.handle.state.lock();
            if self.db.update_poe2_tab_meta(&tab_id, &name, &tab_kind).is_ok() {
                reload_poe2_items_only_from_db(&mut g, &self.db);
                g.poe2_status_banner =
                    format!("Updated tab \"{}\" ({}).", name.trim(), tab_kind.trim());
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::TogglePoe2TabIncluded { tab_id, included } => {
            let mut g = self.handle.state.lock();
            if self.db.set_poe2_tab_included(&tab_id, included).is_ok() {
                reload_poe2_items_only_from_db(&mut g, &self.db);
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::DeletePoe2Tab(tab_id) => {
            let mut g = self.handle.state.lock();
            if self.db.delete_poe2_tab(&tab_id).is_ok() {
                if g.poe2_pending_parse
                    .as_ref()
                    .is_some_and(|p| p.tab_id == tab_id)
                {
                    g.poe2_pending_parse = None;
                }
                reload_poe2_items_only_from_db(&mut g, &self.db);
                g.poe2_status_banner = "Deleted PoE 2 virtual tab.".to_string();
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::ParsePoe2ScreenshotBytes {
            tab_id,
            tab_kind,
            sub_tab,
            source_label,
            bytes,
        } => {
            let (consent_ok, prices_arc) = {
                let mut g = self.handle.state.lock();
                if g.screenshot_consent.is_none() {
                    g.poe2_parse_error = Some(
                        "Please accept offline screenshot import consent before importing."
                            .to_string(),
                    );
                    (false, g.poe2_prices.clone())
                } else {
                    g.poe2_parsing_screenshot = true;
                    g.poe2_parse_error = None;
                    g.poe2_status_banner = format!(
                        "Parsing \"{source_label}\" offline against cached PoE 2 icons..."
                    );
                    (true, g.poe2_prices.clone())
                }
            };
            self.handle.request_repaint();
            if !consent_ok {
                return;
            }
            let http_c = self.http_pool.clone();
            let tx = self.handle.cmd_tx.clone();
            tokio::spawn(async move {
                // Ensure local icon cache is warm for this specialty tab kind (only fetches missing icons)
                warm_poe2_icons_for_tab_kind(&http_c, &prices_arc, &tab_kind).await;
                let res = tokio::task::spawn_blocking(move || {
                    parse_poe2_stash_screenshot_bytes(
                        &bytes,
                        &tab_id,
                        &tab_kind,
                        &sub_tab,
                        &source_label,
                        &prices_arc,
                    )
                })
                .await
                .map_err(|e| format!("Screenshot worker failed: {e}"))
                .and_then(|r| r.map_err(|e| format!("{e:#}")))
                .map(Box::new);
                let _ = tx.send(TrackerCommand::Poe2ScreenshotParsed(res));
            });
        }
        TrackerCommand::Poe2ScreenshotParsed(res) => {
            let mut g = self.handle.state.lock();
            g.poe2_parsing_screenshot = false;
            match res {
                Ok(parsed_box) => {
                    let parsed = *parsed_box;
                    let matched = parsed.slots.len();
                    let detected = parsed.detected_slot_count;
                    let ms = parsed.elapsed_ms;
                    let quality_warn = parsed.quality_warning.clone();
                    g.poe2_pending_parse = Some(Arc::new(parsed));
                    g.poe2_parse_seq = g.poe2_parse_seq.saturating_add(1);
                    g.poe2_parse_error = None;
                    g.poe2_status_banner = if let Some(warn) = quality_warn {
                        warn
                    } else {
                        format!(
                            "Parsed {matched} item(s) across {detected} occupied slot(s) in {ms}ms. Review and click Apply to Tab."
                        )
                    };
                }
                Err(err) => {
                    g.poe2_parse_error = Some(err.clone());
                    g.poe2_status_banner =
                        format!("Screenshot parse failed: {err}");
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::DismissPoe2ScreenshotPreview => {
            let mut g = self.handle.state.lock();
            g.poe2_pending_parse = None;
            g.poe2_parse_error = None;
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::ApplyPoe2ParsedTab {
            tab_id,
            sub_tab,
            merge,
            items,
            take_snapshot,
        } => {
            let mut g = self.handle.state.lock();
            let lg = g.config.poe2_league.clone();
            let tab_meta = g.poe2_tabs.iter().find(|t| t.id == tab_id).cloned();
            let is_augment = tab_meta
                .as_ref()
                .is_some_and(|t| crate::db::is_poe2_augment_tab_kind(&t.tab_kind));
            // For Augment tabs, always scope writes to one of the 5 sub-tabs so the other 4
            // sub-tabs are never accidentally erased.
            let effective_sub_tab: &str = if is_augment {
                let canon = crate::db::canonicalize_poe2_augment_sub_tab(&sub_tab);
                if !canon.is_empty() {
                    canon
                } else if let Some(first) = items.first() {
                    crate::db::infer_poe2_augment_sub_tab(&first.name, &first.category)
                } else {
                    "Runes"
                }
            } else {
                ""
            };
            match self
                .db
                .apply_poe2_tab_items(&tab_id, &lg, effective_sub_tab, merge, &items)
            {
                Ok(()) => {
                    g.poe2_pending_parse = None;
                    g.poe2_parse_error = None;
                    reload_poe2_items_only_from_db(&mut g, &self.db);
                    if take_snapshot {
                        let snap_items = build_poe2_snapshot_entries(&g);
                        let _ = self.db.insert_poe2_snapshot(
                            &lg,
                            g.poe2_total_exalted,
                            g.poe2_divine_exalted(),
                            "screenshot",
                            &snap_items,
                        );
                        reload_poe2_snapshots_only_from_db(&mut g, &self.db);
                    }
                    let tab_name = tab_meta
                        .map(|t| t.name)
                        .unwrap_or_else(|| "tab".to_string());
                    let target_lbl = if effective_sub_tab.is_empty() {
                        tab_name
                    } else {
                        format!("{tab_name} · {effective_sub_tab}")
                    };
                    let verb = if merge { "Merged into" } else { "Updated" };
                    g.poe2_status_banner = if take_snapshot {
                        format!(
                            "{verb} \"{target_lbl}\" ({} stack(s)) and recorded PoE 2 snapshot.",
                            items.len()
                        )
                    } else {
                        format!("{verb} \"{target_lbl}\" ({} stack(s)).", items.len())
                    };
                }
                Err(err) => {
                    g.poe2_parse_error =
                        Some(format!("Failed saving parsed items: {err:#}"));
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::AddPoe2ManualItem {
            tab_id,
            sub_tab,
            name,
            quantity,
        } => {
            let mut g = self.handle.state.lock();
            let lg = g.config.poe2_league.clone();
            let is_augment = g
                .poe2_tabs
                .iter()
                .find(|t| t.id == tab_id)
                .is_some_and(|t| crate::db::is_poe2_augment_tab_kind(&t.tab_kind));
            let key = name.trim().to_ascii_lowercase();
            let (canon_name, cat, icon) =
                if let Some(e) = g.poe2_prices.by_name.get(&key) {
                    (
                        e.name.clone(),
                        e.category.clone(),
                        g.poe2_prices
                            .icon_for(&e.name)
                            .unwrap_or(&e.icon)
                            .to_string(),
                    )
                } else {
                    (
                        name.trim().to_string(),
                        "Currency".to_string(),
                        g.poe2_prices
                            .icon_for(name.trim())
                            .unwrap_or("")
                            .to_string(),
                    )
                };
            let effective_sub_tab: &str = if is_augment {
                let canon = crate::db::canonicalize_poe2_augment_sub_tab(&sub_tab);
                if !canon.is_empty() {
                    canon
                } else {
                    crate::db::infer_poe2_augment_sub_tab(&canon_name, &cat)
                }
            } else {
                ""
            };
            if !canon_name.is_empty() && quantity > 0 {
                if let Err(err) = self.db.upsert_poe2_tab_item(
                    &tab_id,
                    &lg,
                    effective_sub_tab,
                    &canon_name,
                    &cat,
                    quantity,
                    &icon,
                ) {
                    g.poe2_parse_error = Some(format!("Failed adding item: {err:#}"));
                } else {
                    reload_poe2_items_only_from_db(&mut g, &self.db);
                    g.poe2_status_banner =
                        format!("Added {quantity}x {canon_name} to PoE 2 stash.");
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::DeletePoe2Item(item_id) => {
            let mut g = self.handle.state.lock();
            if self.db.delete_poe2_item(item_id).is_ok() {
                reload_poe2_items_only_from_db(&mut g, &self.db);
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::TakePoe2Snapshot => {
            let mut g = self.handle.state.lock();
            let lg = g.config.poe2_league.clone();
            let snap_items = build_poe2_snapshot_entries(&g);
            match self.db.insert_poe2_snapshot(
                &lg,
                g.poe2_total_exalted,
                g.poe2_divine_exalted(),
                "manual",
                &snap_items,
            ) {
                Ok(_) => {
                    reload_poe2_snapshots_only_from_db(&mut g, &self.db);
                    let div_ex = g.poe2_divine_exalted();
                    g.poe2_status_banner = format!(
                        "Recorded PoE 2 snapshot ({:.2} div / {} ex).",
                        g.poe2_total_exalted / div_ex,
                        format_grouped_int(g.poe2_total_exalted)
                    );
                }
                Err(err) => {
                    g.poe2_parse_error =
                        Some(format!("Failed recording PoE 2 snapshot: {err:#}"));
                }
            }
            drop(g);
            self.handle.request_repaint();
        }
        TrackerCommand::DeletePoe2Snapshot(snapshot_id) => {
            let mut g = self.handle.state.lock();
            if self.db.delete_poe2_snapshot(snapshot_id).is_ok() {
                reload_poe2_snapshots_only_from_db(&mut g, &self.db);
                g.poe2_status_banner = "Deleted PoE 2 snapshot.".to_string();
            }
            drop(g);
            self.handle.request_repaint();
        }
            _ => unreachable!(),
        }
    }
}
