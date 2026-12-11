//! PoE 1 league catalog & `poe.ninja` pricing service.

use anyhow::Result;
use chrono::Utc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::config::{save_config, GameMode};
use crate::pricing::{
    build_sorted_league_list, is_private_league, resolve_pricing_league, PriceTable,
};
use crate::trade_pricing::UniqueRollIndex;

use super::character_service::backfill_viscera_icons_from_prices;
use super::stash_service::{reload_valuation_from_db, set_busy};
use super::{TrackerCommand, TrackerRuntime, TrackerState};

pub(super) fn rebuild_available_leagues(g: &mut TrackerState) {
    let char_leagues: Vec<String> = g.characters.iter().map(|c| c.league.clone()).collect();
    g.available_leagues =
        build_sorted_league_list(&g.league_catalog, &char_leagues, &g.config.league);
}


impl TrackerRuntime {
    pub(super) async fn handle_pricing_command(&mut self, cmd: TrackerCommand) {
        match cmd {
        TrackerCommand::FetchLeagues => {
            if let Ok(catalog) =
                crate::pricing::fetch_league_catalog_with_client(&self.http_pool).await
            {
                let (need_price_refresh, resolved_for_rolls) = {
                    let mut g = self.handle.state.lock();
                    g.league_catalog = catalog;
                    if !g.is_account_bound() && g.config.league.trim().is_empty() {
                        if let Some(cur) = g.league_catalog.current_challenge.clone() {
                            g.config.league = cur;
                        }
                    }
                    rebuild_available_leagues(&mut g);
                    let resolved =
                        resolve_pricing_league(&g.config.league, &g.league_catalog);
                    let need_prices = g.prices.total_entries == 0
                        || !g.prices.league.eq_ignore_ascii_case(&resolved);
                    (need_prices, resolved)
                };
                self.handle.request_repaint();
                if self.handle.active_game_mode() == GameMode::Poe1 && need_price_refresh {
                    let _ = self.handle
                        .cmd_tx
                        .send(TrackerCommand::RefreshPrices { force: false });
                }
                if self.handle.active_game_mode() == GameMode::Poe1
                    && !self.unique_rolls_fetching
                    && self.unique_rolls.by_name.is_empty()
                    && !UniqueRollIndex::is_cache_fresh()
                {
                    if let Some(ref tc) = self.trade_client {
                        self.unique_rolls_fetching = true;
                        let tc_c = tc.clone();
                        let tx_c = self.handle.cmd_tx.clone();
                        tokio::spawn(async move {
                            let idx =
                                tc_c.load_or_fetch_unique_rolls(&resolved_for_rolls).await;
                            let _ = tx_c.send(TrackerCommand::UniqueRollsLoaded(idx));
                        });
                    }
                }
            }
        }
        TrackerCommand::RefreshPrices { force } => {
            let (league, fallback_price_league, price_mins) = {
                let g = self.handle.state.lock();
                let fallback =
                    resolve_pricing_league(&g.config.league, &g.league_catalog);
                (
                    g.config.league.clone(),
                    fallback,
                    g.config.auto_price_refresh_mins,
                )
            };
            let try_own_private = is_private_league(&league);
            let primary_cache_key = if try_own_private {
                league.as_str()
            } else {
                fallback_price_league.as_str()
            };
            self.mins_since_price_refresh = 0;

            if force {
                if let Some((ref last_lg, last_at)) = self.last_poe1_price_check {
                    if last_lg.eq_ignore_ascii_case(primary_cache_key)
                        && last_at.elapsed() < Duration::from_secs(45)
                    {
                        let mut g = self.handle.state.lock();
                        if g.prices.total_entries > 0 {
                            g.next_price_refresh_at = (price_mins > 0).then(|| {
                                Utc::now() + chrono::Duration::minutes(price_mins as i64)
                            });
                            return;
                        }
                    }
                }
            }

            if !force {
                let cached_opt = PriceTable::load_cached(primary_cache_key, 25)
                    .or_else(|| {
                        if try_own_private {
                            PriceTable::load_cached(&fallback_price_league, 25)
                        } else {
                            None
                        }
                    });
                if let Some(cached) = cached_opt {
                    let mut g = self.handle.state.lock();
                    g.status_banner = if cached.league.eq_ignore_ascii_case(&league) {
                        format!(
                            "Loaded {} {} prices from cache (1 div = {:.1}c)",
                            cached.total_entries, cached.league, cached.divine_chaos
                        )
                    } else {
                        format!(
                            "Loaded {} {} reference prices for {} (1 div = {:.1}c)",
                            cached.total_entries,
                            cached.league,
                            league,
                            cached.divine_chaos
                        )
                    };
                    g.prices = Arc::new(cached);
                    g.prices_gen = g.prices_gen.wrapping_add(1);
                    g.next_price_refresh_at = (price_mins > 0).then(|| {
                        Utc::now() + chrono::Duration::minutes(price_mins as i64)
                    });
                    reload_valuation_from_db(&mut g, &self.db);
                    backfill_viscera_icons_from_prices(&mut g, &self.db);
                    drop(g);
                    self.handle.request_repaint();
                    return;
                }
            }

            // Supply currently loaded / disk-cached table so poewealth.cc returns 0-byte 304
            // Not Modified whenever prices have not changed since the last fetch.
            let prev_for_fallback: Option<PriceTable> = {
                let g = self.handle.state.lock();
                if g.prices.total_entries > 0
                    && g.prices.league.eq_ignore_ascii_case(&fallback_price_league)
                {
                    Some((*g.prices).clone())
                } else {
                    PriceTable::load_any_cached(&fallback_price_league)
                }
            };

            // For Private Leagues, try their own poe.ninja economy first; if poe.ninja
            // doesn't index that private league (0 entries), fall back cleanly to the
            // parent regular trade league so valuation still works!
            let mut live_result: Option<Result<PriceTable>> = None;
            if try_own_private {
                set_busy(
                    &self.handle,
                    Some(format!("Fetching poe.ninja prices for {league}...")),
                );
                if let Ok(pl_table) =
                    PriceTable::refresh_live_with_client(&self.http_pool, &league, None).await
                {
                    if pl_table.total_entries > 0 {
                        live_result = Some(Ok(pl_table));
                    }
                }
            }
            let final_res = match live_result {
                Some(ok) => ok,
                None => {
                    set_busy(
                        &self.handle,
                        Some(format!(
                            "Fetching poe.ninja prices for {fallback_price_league}..."
                        )),
                    );
                    PriceTable::refresh_live_with_client(
                        &self.http_pool,
                        &fallback_price_league,
                        prev_for_fallback.as_ref(),
                    )
                    .await
                }
            };

            match final_res {
                Ok(table) => {
                    self.last_poe1_price_check =
                        Some((primary_cache_key.to_string(), Instant::now()));
                    let mut g = self.handle.state.lock();
                    g.status_banner = if table.league.eq_ignore_ascii_case(&league) {
                        format!(
                            "Synced {} {} prices from poe.ninja (1 div = {:.1}c)",
                            table.total_entries, table.league, table.divine_chaos
                        )
                    } else {
                        format!(
                            "Synced {} {} reference prices for {} (1 div = {:.1}c)",
                            table.total_entries,
                            table.league,
                            league,
                            table.divine_chaos
                        )
                    };
                    g.last_error = None;
                    g.prices = Arc::new(table);
                    g.prices_gen = g.prices_gen.wrapping_add(1);
                    g.next_price_refresh_at = (price_mins > 0).then(|| {
                        Utc::now() + chrono::Duration::minutes(price_mins as i64)
                    });
                    reload_valuation_from_db(&mut g, &self.db);
                    backfill_viscera_icons_from_prices(&mut g, &self.db);
                }
                Err(err) => {
                    let mut g = self.handle.state.lock();
                    g.last_error = Some(format!("poe.ninja error: {err:#}"));
                }
            }
            if !self.handle.is_stash_sync_running() {
                set_busy(&self.handle, None);
            }
        }
        TrackerCommand::UpdateCurrencyRatePairs(mut pairs) => {
            pairs.truncate(3);
            if pairs.is_empty() {
                pairs = crate::config::default_currency_rate_pairs();
            }
            let cfg_to_save = {
                let mut g = self.handle.state.lock();
                g.config.currency_rate_pairs = pairs;
                g.config.clone()
            };
            let _ = save_config(&cfg_to_save);
            self.handle.request_repaint();
        }
            _ => unreachable!(),
        }
    }
}
