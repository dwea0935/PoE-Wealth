use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

use super::WealthDb;
use poe_core::item_helpers::friendly_slot_label;
use poe_core::models::poe_item::{
    viscera_slot_order, CharacterGearSnapshot, CharacterItem, CharacterSummary,
};
use poe_core::models::storage::{
    BuildApproxBreakdown, CharacterGearEvent, GearCostRecord, GearQueryPrefs, PendingGearUpgrade,
};

#[derive(Copy, Clone)]
enum CharTable {
    Poe1,
    Poe2,
}

impl CharTable {
    fn sql_name(self) -> &'static str {
        match self {
            CharTable::Poe1 => "characters",
            CharTable::Poe2 => "poe2_characters",
        }
    }
}

struct QueuedGearEventRow<'a> {
    league: &'a str,
    character_name: &'a str,
    timestamp: &'a str,
    event_kind: &'a str,
    item_kind: &'a str,
    slot_id: &'a str,
    new_item_id: &'a str,
    new_name: &'a str,
    new_base_type: &'a str,
    new_frame_type: i64,
    new_icon: &'a str,
    old_item_id: &'a str,
    old_name: &'a str,
    old_est_chaos: f64,
    new_est_chaos: f64,
    divine_chaos: f64,
}

fn insert_queued_gear_event(
    tx: &rusqlite::Transaction<'_>,
    ev: &QueuedGearEventRow<'_>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO character_gear_events (
            league, character_name, timestamp, event_kind, item_kind, slot_id,
            new_item_id, new_name, new_base_type, new_frame_type, new_icon,
            old_item_id, old_name, old_est_chaos, new_est_chaos,
            paid_chaos, paid_currency, divine_chaos, snapshot_id, queued
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, NULL, NULL, ?16, NULL, 1)",
        params![
            ev.league,
            ev.character_name,
            ev.timestamp,
            ev.event_kind,
            ev.item_kind,
            ev.slot_id,
            ev.new_item_id,
            ev.new_name,
            ev.new_base_type,
            ev.new_frame_type,
            ev.new_icon,
            ev.old_item_id,
            ev.old_name,
            ev.old_est_chaos,
            ev.new_est_chaos,
            ev.divine_chaos,
        ],
    )?;
    Ok(())
}

impl WealthDb {
    fn replace_characters_in(&self, table: CharTable, chars: &[CharacterSummary]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let t = table.sql_name();
        tx.execute(&format!("DELETE FROM {t}"), [])?;
        let now = Utc::now().to_rfc3339();
        {
            let mut stmt = tx.prepare(&format!(
                "INSERT OR REPLACE INTO {t} (league, name, class, level, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)"
            ))?;
            for ch in chars {
                stmt.execute(params![ch.league, ch.name, ch.class, ch.level, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn load_characters_in(&self, table: CharTable) -> Result<Vec<CharacterSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT league, name, class, level FROM {} ORDER BY level DESC, name ASC",
            table.sql_name()
        ))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CharacterSummary {
                    league: r.get(0)?,
                    name: r.get(1)?,
                    class: r.get(2)?,
                    level: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn replace_characters(&self, chars: &[CharacterSummary]) -> Result<()> {
        self.replace_characters_in(CharTable::Poe1, chars)
    }

    pub fn load_characters(&self) -> Result<Vec<CharacterSummary>> {
        self.load_characters_in(CharTable::Poe1)
    }

    pub fn replace_poe2_characters(&self, chars: &[CharacterSummary]) -> Result<()> {
        self.replace_characters_in(CharTable::Poe2, chars)
    }

    pub fn load_poe2_characters(&self) -> Result<Vec<CharacterSummary>> {
        self.load_characters_in(CharTable::Poe2)
    }


    /// Syncs a character's equipped gear + socketed skill gems against persistent SQLite
    /// `character_gear_items` AND records append-only build upgrade events in
    /// `character_gear_events` (`snapshot_id = NULL`, queued for the next global snapshot):
    /// - First sync of `'gear'` and first sync of `'gem'` are seeded silently as `"baseline"`
    ///   independently (so upgrading an existing gear-only DB to track gems never floods false prompts!).
    /// - Subsequent syncs detect brand-new item/gem IDs (including in-place upgrades like a better
    ///   `Ashes of the Stars` or swapping a 20/20 gem for a 21/20 gem), queue `PendingGearUpgrade`
    ///   cost prompts, and append queued `character_gear_events`.
    /// - Moving the same item/gem ID between slots/sockets never creates a fake upgrade event.
    pub fn sync_character_gear_ledger(
        &self,
        league: &str,
        character_name: &str,
        snap: &CharacterGearSnapshot,
        divine_chaos: f64,
    ) -> Result<(
        HashMap<String, GearCostRecord>,
        Vec<PendingGearUpgrade>,
        usize,
    )> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let div_rate = divine_chaos.max(1.0);

        struct ExistingRow {
            item_kind: String,
            slot_id: String,
            name: String,
            currently_equipped: bool,
            est_chaos: f64,
        }
        let mut existing: HashMap<String, ExistingRow> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT item_id, item_kind, slot_id, name, currently_equipped,
                        trade_chaos, ninja_chaos, paid_chaos
                   FROM character_gear_items
                  WHERE league = ?1 AND character_name = ?2",
            )?;
            let rows = stmt.query_map(params![league, character_name], |r| {
                let tc: Option<f64> = r.get(5)?;
                let nc: Option<f64> = r.get(6)?;
                let pc: Option<f64> = r.get(7)?;
                let est = tc
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .or_else(|| nc.filter(|v| v.is_finite() && *v > 0.0))
                    .or_else(|| pc.filter(|v| v.is_finite() && *v > 0.0))
                    .unwrap_or(0.0);
                Ok((
                    r.get::<_, String>(0)?,
                    ExistingRow {
                        item_kind: r
                            .get::<_, Option<String>>(1)?
                            .unwrap_or_else(|| "gear".to_string()),
                        slot_id: r.get(2)?,
                        name: r.get(3)?,
                        currently_equipped: r.get::<_, i64>(4)? != 0,
                        est_chaos: est,
                    },
                ))
            })?;
            for row in rows {
                let (id, info) = row?;
                existing.insert(id, info);
            }
        }

        let is_first_gear_sync = !existing.values().any(|r| r.item_kind == "gear");
        let is_first_gem_sync = !existing.values().any(|r| r.item_kind == "gem");
        let is_first_viscera_sync = !existing.values().any(|r| r.item_kind == "viscera");

        // Collect all trackable equipped items + passive jewels + socketed skill gems (`frame_type == 4`)
        struct TrackedEntry<'a> {
            item_kind: &'static str,
            slot_id: String,
            item: &'a CharacterItem,
        }
        let mut current_entries: Vec<TrackedEntry<'_>> = Vec::new();
        for it in &snap.equipped {
            if !it.id.trim().is_empty()
                && (matches!(it.frame_type, 2 | 3 | 9 | 10)
                    || (it.frame_type == 1 && it.inventory_id.eq_ignore_ascii_case("Flask")))
            {
                current_entries.push(TrackedEntry {
                    item_kind: "gear",
                    slot_id: it.inventory_id.clone(),
                    item: it,
                });
            }
            for sock in &it.socketed_items {
                if sock.frame_type == 4 && !sock.is_abyss_jewel && !sock.id.trim().is_empty() {
                    current_entries.push(TrackedEntry {
                        item_kind: "gem",
                        slot_id: it.inventory_id.clone(),
                        item: sock,
                    });
                }
            }
        }
        for j in &snap.passive_jewels {
            if !j.id.trim().is_empty() && matches!(j.frame_type, 1 | 2 | 3 | 9 | 10) {
                current_entries.push(TrackedEntry {
                    item_kind: "gear",
                    slot_id: "PassiveJewels".to_string(),
                    item: j,
                });
            }
        }
        for v in &snap.viscera {
            if !v.id.trim().is_empty() {
                current_entries.push(TrackedEntry {
                    item_kind: "viscera",
                    slot_id: v.inventory_id.clone(),
                    item: v,
                });
            }
        }

        let current_ids: HashSet<&str> =
            current_entries.iter().map(|e| e.item.id.as_str()).collect();

        // Track previously-equipped items/gems/viscera per `(item_kind, slot_id)` no longer equipped
        type RemovedSlotItems = Vec<(String, String, f64)>;
        let mut removed_by_slot: HashMap<(&str, String), RemovedSlotItems> = HashMap::new();
        for (old_id, old_row) in &existing {
            if old_row.currently_equipped && !current_ids.contains(old_id.as_str()) {
                let k: &str = match old_row.item_kind.as_str() {
                    "gem" => "gem",
                    "viscera" => "viscera",
                    _ => "gear",
                };
                removed_by_slot
                    .entry((k, old_row.slot_id.clone()))
                    .or_default()
                    .push((old_id.clone(), old_row.name.clone(), old_row.est_chaos));
            }
        }

        tx.execute(
            "UPDATE character_gear_items
                SET currently_equipped = 0
              WHERE league = ?1 AND character_name = ?2",
            params![league, character_name],
        )?;

        let mut queued_events = 0usize;

        for entry in &current_entries {
            let item = entry.item;
            let is_first_for_kind = match entry.item_kind {
                "gem" => is_first_gem_sync,
                "viscera" => is_first_viscera_sync,
                _ => is_first_gear_sync,
            };
            if let Some(old_meta) = existing.get(&item.id) {
                tx.execute(
                    "UPDATE character_gear_items
                        SET item_kind = ?1, slot_id = ?2, name = ?3, base_type = ?4, frame_type = ?5,
                            icon = ?6, currently_equipped = 1, last_seen_at = ?7
                      WHERE league = ?8 AND character_name = ?9 AND item_id = ?10",
                    params![
                        entry.item_kind,
                        entry.slot_id,
                        item.name,
                        item.base_type,
                        item.frame_type as i64,
                        item.icon,
                        now,
                        league,
                        character_name,
                        item.id
                    ],
                )?;
                // If an existing previously-unequipped item was re-equipped in place of another item
                if !is_first_for_kind && !old_meta.currently_equipped {
                    let replaced = removed_by_slot
                        .get_mut(&(entry.item_kind, entry.slot_id.clone()))
                        .and_then(|v| (!v.is_empty()).then(|| v.remove(0)));
                    let (ev_kind, old_id, old_name, old_est) = match replaced {
                        Some((oid, oname, oest)) => ("upgraded", oid, oname, oest),
                        None => ("equipped", String::new(), String::new(), 0.0),
                    };
                    insert_queued_gear_event(
                        &tx,
                        &QueuedGearEventRow {
                            league,
                            character_name,
                            timestamp: &now,
                            event_kind: ev_kind,
                            item_kind: entry.item_kind,
                            slot_id: &entry.slot_id,
                            new_item_id: &item.id,
                            new_name: &item.name,
                            new_base_type: &item.base_type,
                            new_frame_type: item.frame_type as i64,
                            new_icon: &item.icon,
                            old_item_id: &old_id,
                            old_name: &old_name,
                            old_est_chaos: old_est,
                            new_est_chaos: old_meta.est_chaos,
                            divine_chaos: div_rate,
                        },
                    )?;
                    queued_events += 1;
                }
            } else {
                let replaced = if is_first_for_kind {
                    None
                } else {
                    removed_by_slot
                        .get_mut(&(entry.item_kind, entry.slot_id.clone()))
                        .and_then(|v| (!v.is_empty()).then(|| v.remove(0)))
                };
                let replaced_name = replaced.as_ref().map(|(_, n, _)| n.clone());
                let initial_currency: Option<&str> = if is_first_for_kind {
                    Some("baseline")
                } else {
                    None
                };
                tx.execute(
                    "INSERT INTO character_gear_items (
                        league, character_name, item_id, item_kind, slot_id, name, base_type, frame_type, icon,
                        currently_equipped, first_seen_at, last_seen_at,
                        paid_amount, paid_currency, paid_chaos, replaced_name
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?10, NULL, ?11, NULL, ?12)",
                    params![
                        league,
                        character_name,
                        item.id,
                        entry.item_kind,
                        entry.slot_id,
                        item.name,
                        item.base_type,
                        item.frame_type as i64,
                        item.icon,
                        now,
                        initial_currency,
                        replaced_name
                    ],
                )?;

                if !is_first_for_kind {
                    let (ev_kind, old_id, old_name, old_est) = match replaced {
                        Some((oid, oname, oest)) => ("upgraded", oid, oname, oest),
                        None => ("equipped", String::new(), String::new(), 0.0),
                    };
                    insert_queued_gear_event(
                        &tx,
                        &QueuedGearEventRow {
                            league,
                            character_name,
                            timestamp: &now,
                            event_kind: ev_kind,
                            item_kind: entry.item_kind,
                            slot_id: &entry.slot_id,
                            new_item_id: &item.id,
                            new_name: &item.name,
                            new_base_type: &item.base_type,
                            new_frame_type: item.frame_type as i64,
                            new_icon: &item.icon,
                            old_item_id: &old_id,
                            old_name: &old_name,
                            old_est_chaos: old_est,
                            new_est_chaos: 0.0,
                            divine_chaos: div_rate,
                        },
                    )?;
                    queued_events += 1;
                }
            }
        }

        // Any remaining removed items/gems/viscera that weren't paired as replacements -> log as `"unequipped"`
        for ((item_kind, slot_id), leftovers) in removed_by_slot {
            let is_first_for_kind = match item_kind {
                "gem" => is_first_gem_sync,
                "viscera" => is_first_viscera_sync,
                _ => is_first_gear_sync,
            };
            if is_first_for_kind {
                continue;
            }
            for (old_id, old_name, old_est) in leftovers {
                insert_queued_gear_event(
                    &tx,
                    &QueuedGearEventRow {
                        league,
                        character_name,
                        timestamp: &now,
                        event_kind: "unequipped",
                        item_kind,
                        slot_id: &slot_id,
                        new_item_id: "",
                        new_name: "",
                        new_base_type: "",
                        new_frame_type: 0,
                        new_icon: "",
                        old_item_id: &old_id,
                        old_name: &old_name,
                        old_est_chaos: old_est,
                        new_est_chaos: 0.0,
                        divine_chaos: div_rate,
                    },
                )?;
                queued_events += 1;
            }
        }

        tx.commit()?;
        drop(conn);

        let (costs, pending) = self.load_character_gear_costs(league, character_name)?;
        Ok((costs, pending, queued_events))
    }

    pub fn load_character_gear_costs(
        &self,
        league: &str,
        character_name: &str,
    ) -> Result<(HashMap<String, GearCostRecord>, Vec<PendingGearUpgrade>)> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT item_id, item_kind, slot_id, name, base_type, frame_type, icon,
                    paid_amount, paid_currency, paid_chaos, replaced_name, currently_equipped,
                    trade_chaos, trade_listing_count, trade_query_url, trade_note, ninja_chaos,
                    query_prefs_json
               FROM character_gear_items
              WHERE league = ?1 AND character_name = ?2
              ORDER BY first_seen_at ASC",
        )?;
        let mut costs: HashMap<String, GearCostRecord> = HashMap::new();
        let mut pending: Vec<PendingGearUpgrade> = Vec::new();
        let rows = stmt.query_map(params![league, character_name], |r| {
            let prefs_raw: Option<String> = r.get(17)?;
            let query_prefs = prefs_raw
                .as_deref()
                .and_then(|s| serde_json::from_str::<GearQueryPrefs>(s).ok());
            let item_kind = r
                .get::<_, Option<String>>(1)?
                .unwrap_or_else(|| "gear".to_string());
            let rec = GearCostRecord {
                item_id: r.get(0)?,
                item_kind,
                slot_id: r.get(2)?,
                name: r.get(3)?,
                base_type: r.get(4)?,
                frame_type: r.get::<_, i64>(5)?.clamp(0, 255) as u8,
                icon: r.get(6)?,
                paid_amount: r.get(7)?,
                paid_currency: r.get(8)?,
                paid_chaos: r.get(9)?,
                replaced_name: r.get(10)?,
                trade_chaos: r.get(12)?,
                trade_listing_count: r.get::<_, i64>(13)?.max(0) as u32,
                trade_query_url: r.get(14)?,
                trade_note: r.get(15)?,
                ninja_chaos: r.get(16)?,
                query_prefs,
            };
            let equipped = r.get::<_, i64>(11)? != 0;
            Ok((rec, equipped))
        })?;
        for row in rows {
            let (rec, equipped) = row?;
            if equipped && rec.paid_currency.is_none() {
                pending.push(PendingGearUpgrade {
                    item_id: rec.item_id.clone(),
                    item_kind: rec.item_kind.clone(),
                    slot_label: if rec.item_kind == "gem" {
                        format!(
                            "{} · Gem",
                            friendly_slot_label(&rec.slot_id)
                        )
                    } else if rec.item_kind == "viscera" {
                        format!(
                            "{} · Viscera",
                            friendly_slot_label(&rec.slot_id)
                        )
                    } else {
                        friendly_slot_label(&rec.slot_id).to_string()
                    },
                    slot_id: rec.slot_id.clone(),
                    name: rec.name.clone(),
                    base_type: rec.base_type.clone(),
                    frame_type: rec.frame_type,
                    icon: rec.icon.clone(),
                    replaced_name: rec.replaced_name.clone(),
                });
            }
            costs.insert(rec.item_id.clone(), rec);
        }
        Ok((costs, pending))
    }

    pub fn set_character_gear_cost(
        &self,
        league: &str,
        character_name: &str,
        item_id: &str,
        paid_amount: Option<f64>,
        paid_currency: &str,
        paid_chaos: Option<f64>,
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE character_gear_items
                SET paid_amount = ?1, paid_currency = ?2, paid_chaos = ?3
              WHERE league = ?4 AND character_name = ?5 AND item_id = ?6",
            params![
                paid_amount,
                paid_currency,
                paid_chaos,
                league,
                character_name,
                item_id
            ],
        )?;
        // Retroactively sync recorded cost onto the latest upgrade event for this item/gem
        tx.execute(
            "UPDATE character_gear_events
                SET paid_chaos = ?1, paid_currency = ?2
              WHERE id = (
                  SELECT id FROM character_gear_events
                   WHERE league = ?3 AND character_name = ?4 AND new_item_id = ?5
                   ORDER BY timestamp DESC, id DESC
                   LIMIT 1
              )",
            params![paid_chaos, paid_currency, league, character_name, item_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Persists a manual or batch Trade API price check into `character_gear_items` so it survives
    /// app restarts. When a query returns a positive `trade_chaos`, it updates the saved estimate
    /// (and retroactively updates any queued or unpriced `character_gear_events` row without
    /// mutating already-priced historical snapshot valuations); when a strict test query returns
    /// `None` (0 listings), any existing valid `trade_chaos` is preserved.
    #[allow(clippy::too_many_arguments)]
    pub fn save_character_gear_trade_estimate(
        &self,
        league: &str,
        character_name: &str,
        item_id: &str,
        trade_chaos: Option<f64>,
        listing_count: u32,
        query_url: Option<&str>,
        note: &str,
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        if let Some(tc) = trade_chaos.filter(|v| v.is_finite() && *v > 0.0) {
            tx.execute(
                "UPDATE character_gear_items
                    SET trade_chaos = ?1,
                        trade_listing_count = ?2,
                        trade_query_url = ?3,
                        trade_note = ?4,
                        trade_checked_at = ?5
                  WHERE league = ?6 AND character_name = ?7 AND item_id = ?8",
                params![
                    tc,
                    listing_count as i64,
                    query_url,
                    note,
                    now,
                    league,
                    character_name,
                    item_id
                ],
            )?;
            tx.execute(
                "UPDATE character_gear_events
                    SET new_est_chaos = ?1
                  WHERE league = ?2 AND character_name = ?3 AND new_item_id = ?4
                    AND (queued = 1 OR snapshot_id IS NULL OR new_est_chaos <= 0.0)",
                params![tc, league, character_name, item_id],
            )?;
        } else {
            // Preserve any previously saved positive estimate when a strict query finds 0 listings
            tx.execute(
                "UPDATE character_gear_items
                    SET trade_query_url = COALESCE(?1, trade_query_url),
                        trade_note = CASE WHEN trade_chaos IS NULL THEN ?2 ELSE trade_note END,
                        trade_checked_at = ?3
                  WHERE league = ?4 AND character_name = ?5 AND item_id = ?6",
                params![query_url, note, now, league, character_name, item_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Persists user-selected Trade query checkboxes & options (`Non-corrupted`, `Exact base`,
    /// per-mod `selected` + `exact_roll`) so `Estimate Gear` / `Estimate Gems` retain exact memory
    /// across sessions and app restarts.
    pub fn save_character_gear_query_prefs(
        &self,
        league: &str,
        character_name: &str,
        item_id: &str,
        prefs: &GearQueryPrefs,
    ) -> Result<()> {
        let json = serde_json::to_string(prefs)?;
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE character_gear_items
                SET query_prefs_json = ?1
              WHERE league = ?2 AND character_name = ?3 AND item_id = ?4",
            params![json, league, character_name, item_id],
        )?;
        Ok(())
    }

    /// Saves instant `poe.ninja` baseline prices for currently equipped gear & gems so the Overview
    /// `BUILD PRICE APPROX` card and queued upgrade events have accurate baselines immediately.
    pub fn update_character_gear_ninja_baselines(
        &self,
        league: &str,
        character_name: &str,
        baselines: &[(String, Option<f64>)],
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE character_gear_items
                    SET ninja_chaos = ?1
                  WHERE league = ?2 AND character_name = ?3 AND item_id = ?4",
            )?;
            let mut ev_stmt = tx.prepare(
                "UPDATE character_gear_events
                    SET new_est_chaos = ?1
                  WHERE league = ?2 AND character_name = ?3
                    AND new_item_id = ?4 AND new_est_chaos <= 0.0",
            )?;
            for (item_id, nc) in baselines {
                stmt.execute(params![nc, league, character_name, item_id])?;
                if let Some(v) = nc.filter(|x| x.is_finite() && *x > 0.0) {
                    ev_stmt.execute(params![v, league, character_name, item_id])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Computes separated primary Gear + active Gem build valuation from persisted SQLite estimates
    /// (`trade_chaos -> ninja_chaos -> paid_chaos`), excluding inactive weapon swap (`Weapon2`/`Offhand2`).
    pub fn compute_character_build_breakdown(
        &self,
        league: &str,
        character_name: &str,
    ) -> BuildApproxBreakdown {
        if league.trim().is_empty() || character_name.trim().is_empty() {
            return BuildApproxBreakdown::default();
        }
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare_cached(
            "SELECT item_kind, trade_chaos, ninja_chaos, paid_chaos
               FROM character_gear_items
              WHERE league = ?1
                AND character_name = ?2
                AND currently_equipped = 1
                AND slot_id NOT IN ('Weapon2', 'Offhand2')",
        ) else {
            return BuildApproxBreakdown::default();
        };
        let Ok(rows) = stmt.query_map(params![league, character_name], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?
                    .unwrap_or_else(|| "gear".to_string()),
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, Option<f64>>(2)?,
                r.get::<_, Option<f64>>(3)?,
            ))
        }) else {
            return BuildApproxBreakdown::default();
        };
        let mut out = BuildApproxBreakdown::default();
        for row in rows.flatten() {
            let eff = row
                .1
                .filter(|v| v.is_finite() && *v > 0.0)
                .or_else(|| row.2.filter(|v| v.is_finite() && *v > 0.0))
                .or_else(|| row.3.filter(|v| v.is_finite() && *v > 0.0));
            match row.0.as_str() {
                "gem" => {
                    out.gems_total += 1;
                    if let Some(v) = eff {
                        out.gems_chaos += v;
                        out.gems_priced += 1;
                    }
                }
                "viscera" => {
                    out.viscera_total += 1;
                    if let Some(v) = eff {
                        out.viscera_chaos += v;
                        out.viscera_priced += 1;
                    }
                }
                _ => {
                    out.gear_total += 1;
                    if let Some(v) = eff {
                        out.gear_chaos += v;
                        out.gear_priced += 1;
                    }
                }
            }
        }
        out
    }

    /// Loads chronological build upgrade history across the league (both queued and snapshot-bound,
    /// newest first) for the Snapshots `Gear Upgrades -> All History` view.
    pub fn load_all_character_gear_events(
        &self,
        league: &str,
        limit: usize,
    ) -> Result<Vec<CharacterGearEvent>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, league, character_name, timestamp, event_kind, item_kind, slot_id,
                    new_item_id, new_name, new_base_type, new_frame_type, new_icon,
                    old_item_id, old_name, old_est_chaos, new_est_chaos,
                    paid_chaos, paid_currency, divine_chaos, snapshot_id
               FROM character_gear_events
              WHERE league = ?1
              ORDER BY timestamp DESC, id DESC
              LIMIT ?2",
        )?;
        let mut out = Vec::new();
        let mut rows = stmt.query(params![league, limit as i64])?;
        while let Some(r) = rows.next()? {
            out.push(row_to_gear_event(r)?);
        }
        Ok(out)
    }

    /// Returns how many character gear/gem upgrade events are currently queued (`queued = 1`)
    /// waiting to attach to the next global economy snapshot in this league.
    pub fn count_queued_character_gear_events(&self, league: &str) -> usize {
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare_cached(
            "SELECT COUNT(*) FROM character_gear_events WHERE league = ?1 AND queued = 1",
        ) else {
            return 0;
        };
        stmt.query_row(params![league], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as usize
    }

    /// Persists the full equipped paper-doll `CharacterGearSnapshot` for `(league, character_name)`
    /// so switching characters in the top bar or Settings restores the complete Inventory layout
    /// and saved Gear/Gem prices instantaneously with zero GGG API calls.
    pub fn save_character_equipment_cache(
        &self,
        league: &str,
        character_name: &str,
        snap: &CharacterGearSnapshot,
    ) -> Result<()> {
        let lg = league.trim();
        let ch = character_name.trim();
        if lg.is_empty() || ch.is_empty() {
            return Ok(());
        }
        let raw_json = serde_json::to_string(snap)?;
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM character_equipment_cache
              WHERE lower(league) = lower(?1) AND lower(character_name) = lower(?2)",
            params![lg, ch],
        )?;
        tx.execute(
            "INSERT INTO character_equipment_cache (league, character_name, snapshot_json, synced_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![lg, ch, raw_json, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Loads the cached `CharacterGearSnapshot` for `(league, character_name)` if previously synced.
    pub fn load_character_equipment_cache(
        &self,
        league: &str,
        character_name: &str,
    ) -> Option<CharacterGearSnapshot> {
        let lg = league.trim();
        let ch = character_name.trim();
        if lg.is_empty() || ch.is_empty() {
            return None;
        }
        let conn = self.conn.lock();
        let raw_json: String = conn
            .query_row(
                "SELECT snapshot_json
                   FROM character_equipment_cache
                  WHERE lower(league) = lower(?1) AND lower(character_name) = lower(?2)
                  LIMIT 1",
                params![lg, ch],
                |r| r.get(0),
            )
            .ok()?;
        serde_json::from_str(&raw_json).ok()
    }

    /// Upserts one or more manually added / pasted / PoB-imported Viscera slots for
    /// `(league, character_name)`, persisting them independently so `Sync Char` never wipes them.
    pub fn upsert_character_manual_viscera(
        &self,
        league: &str,
        character_name: &str,
        items: &[CharacterItem],
    ) -> Result<Vec<CharacterItem>> {
        let lg = league.trim();
        let ch = character_name.trim();
        if lg.is_empty() || ch.is_empty() {
            return Ok(Vec::new());
        }
        let now = Utc::now().to_rfc3339();
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            for item in items {
                let slot = if item.inventory_id.trim().is_empty() {
                    "Viscera"
                } else {
                    item.inventory_id.trim()
                };
                let raw_json = serde_json::to_string(item)?;
                tx.execute(
                    "DELETE FROM character_manual_viscera
                      WHERE lower(league) = lower(?1)
                        AND lower(character_name) = lower(?2)
                        AND lower(slot_id) = lower(?3)",
                    params![lg, ch, slot],
                )?;
                tx.execute(
                    "INSERT INTO character_manual_viscera
                        (league, character_name, slot_id, item_json, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![lg, ch, slot, raw_json, now],
                )?;
            }
            tx.commit()?;
        }
        Ok(self.load_character_manual_viscera(lg, ch))
    }

    /// Removes a manually added / imported Viscera slot for `(league, character_name)`.
    pub fn remove_character_manual_viscera(
        &self,
        league: &str,
        character_name: &str,
        slot_id: &str,
    ) -> Result<Vec<CharacterItem>> {
        let lg = league.trim();
        let ch = character_name.trim();
        if !lg.is_empty() && !ch.is_empty() {
            let conn = self.conn.lock();
            conn.execute(
                "DELETE FROM character_manual_viscera
                  WHERE lower(league) = lower(?1)
                    AND lower(character_name) = lower(?2)
                    AND lower(slot_id) = lower(?3)",
                params![lg, ch, slot_id.trim()],
            )?;
        }
        Ok(self.load_character_manual_viscera(lg, ch))
    }

    /// Loads persisted manual / pasted / PoB-imported Viscera for `(league, character_name)`,
    /// sorted canonically (`Head -> Body -> Arm -> Leg`).
    pub fn load_character_manual_viscera(
        &self,
        league: &str,
        character_name: &str,
    ) -> Vec<CharacterItem> {
        let lg = league.trim();
        let ch = character_name.trim();
        if lg.is_empty() || ch.is_empty() {
            return Vec::new();
        }
        let conn = self.conn.lock();
        let Ok(mut stmt) = conn.prepare_cached(
            "SELECT item_json
               FROM character_manual_viscera
              WHERE lower(league) = lower(?1) AND lower(character_name) = lower(?2)",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![lg, ch], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        let mut out: Vec<CharacterItem> = rows
            .flatten()
            .filter_map(|raw| serde_json::from_str::<CharacterItem>(&raw).ok())
            .collect();
        out.sort_by(|a, b| {
            viscera_slot_order(&a.inventory_id)
                .cmp(&viscera_slot_order(&b.inventory_id))
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

}

pub(super) fn row_to_gear_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<CharacterGearEvent> {
    let ts_s: String = r.get(3)?;
    let timestamp = DateTime::parse_from_rfc3339(&ts_s)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let item_kind: String = r
        .get::<_, Option<String>>(5)?
        .unwrap_or_else(|| "gear".to_string());
    let slot_id: String = r.get(6)?;
    let slot_label = if item_kind == "gem" {
        format!(
            "{} · Gem",
            friendly_slot_label(&slot_id)
        )
    } else if item_kind == "viscera" {
        format!(
            "{} · Viscera",
            friendly_slot_label(&slot_id)
        )
    } else {
        friendly_slot_label(&slot_id).to_string()
    };
    Ok(CharacterGearEvent {
        id: r.get(0)?,
        league: r.get(1)?,
        character_name: r.get(2)?,
        timestamp,
        event_kind: r.get(4)?,
        item_kind,
        slot_id,
        slot_label,
        new_item_id: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
        new_name: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
        new_base_type: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
        new_frame_type: r.get::<_, Option<i64>>(10)?.unwrap_or(0).clamp(0, 255) as u8,
        new_icon: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
        old_item_id: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
        old_name: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
        old_est_chaos: r.get::<_, Option<f64>>(14)?.unwrap_or(0.0),
        new_est_chaos: r.get::<_, Option<f64>>(15)?.unwrap_or(0.0),
        paid_chaos: r.get(16)?,
        paid_currency: r.get(17)?,
        divine_chaos: r.get::<_, Option<f64>>(18)?.unwrap_or(190.0),
        snapshot_id: r.get(19)?,
    })
}

