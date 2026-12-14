use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

use super::WealthDb;
use poe_core::models::storage::{
    canonicalize_poe2_tab_kind, Poe2Snapshot, Poe2SnapshotItemEntry, Poe2SnapshotItemFlow,
    Poe2VirtualItem, Poe2VirtualTab,
};

impl WealthDb {
    pub fn load_poe2_tabs(&self, league: &str) -> Result<Vec<Poe2VirtualTab>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, league, name, tab_kind, sort_order, included, last_scanned_at
             FROM poe2_stash_tabs
             WHERE league = ?1
             ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = stmt
            .query_map(params![league], |r| {
                let ts_opt: Option<String> = r.get(6)?;
                let last_scanned_at = ts_opt
                    .as_deref()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc));
                Ok(Poe2VirtualTab {
                    id: r.get(0)?,
                    league: r.get(1)?,
                    name: r.get(2)?,
                    tab_kind: r.get(3)?,
                    sort_order: r.get(4)?,
                    included: r.get::<_, i64>(5)? != 0,
                    last_scanned_at,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn create_poe2_tab(&self, league: &str, name: &str, tab_kind: &str) -> Result<Poe2VirtualTab> {
        let clean_name = name.trim();
        let final_name = if clean_name.is_empty() {
            "Stash Tab"
        } else {
            clean_name
        };
        let kind = if tab_kind.trim().is_empty() {
            "Currency"
        } else {
            canonicalize_poe2_tab_kind(tab_kind)
        };
        let conn = self.conn.lock();
        let next_order: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM poe2_stash_tabs WHERE league = ?1",
                params![league],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let id = format!(
            "p2tab_{}_{}",
            Utc::now().timestamp_millis(),
            next_order
        );
        conn.execute(
            "INSERT INTO poe2_stash_tabs (id, league, name, tab_kind, sort_order, included, last_scanned_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, NULL)",
            params![id, league, final_name, kind, next_order],
        )?;
        Ok(Poe2VirtualTab {
            id,
            league: league.to_string(),
            name: final_name.to_string(),
            tab_kind: kind.to_string(),
            sort_order: next_order,
            included: true,
            last_scanned_at: None,
        })
    }

    pub fn set_poe2_tab_included(&self, tab_id: &str, included: bool) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE poe2_stash_tabs SET included = ?1 WHERE id = ?2",
            params![if included { 1i64 } else { 0i64 }, tab_id],
        )?;
        Ok(())
    }

    pub fn update_poe2_tab_meta(&self, tab_id: &str, name: &str, tab_kind: &str) -> Result<()> {
        let conn = self.conn.lock();
        let kind = canonicalize_poe2_tab_kind(tab_kind);
        conn.execute(
            "UPDATE poe2_stash_tabs SET name = ?1, tab_kind = ?2 WHERE id = ?3",
            params![name.trim(), kind, tab_id],
        )?;
        Ok(())
    }

    pub fn delete_poe2_tab(&self, tab_id: &str) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM poe2_stash_items WHERE tab_id = ?1", params![tab_id])?;
        tx.execute("DELETE FROM poe2_stash_tabs WHERE id = ?1", params![tab_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_poe2_items(&self, league: &str) -> Result<Vec<Poe2VirtualItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, tab_id, league, sub_tab, name, category, quantity, icon, confidence
             FROM poe2_stash_items
             WHERE league = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map(params![league], |r| {
                Ok(Poe2VirtualItem {
                    id: r.get(0)?,
                    tab_id: r.get(1)?,
                    league: r.get(2)?,
                    sub_tab: r.get(3)?,
                    name: r.get(4)?,
                    category: r.get(5)?,
                    quantity: r.get::<_, i64>(6)?.max(0) as u32,
                    icon: r.get(7)?,
                    confidence: r.get::<_, f64>(8)? as f32,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Replaces all items inside one virtual PoE 2 stash tab atomically (aggregating duplicates by name).
    pub fn replace_poe2_tab_items(
        &self,
        tab_id: &str,
        league: &str,
        items: &[Poe2VirtualItem],
    ) -> Result<()> {
        self.apply_poe2_tab_items(tab_id, league, "", false, items)
    }

    /// Applies scanned items to a virtual PoE 2 stash tab (or one `sub_tab` slice of an `Augment` tab).
    ///
    /// - When `merge == false`: replaces only rows belonging to `(tab_id, sub_tab)` (leaving other
    ///   sub-tabs untouched when `sub_tab` is non-empty, or replacing the whole tab when empty).
    /// - When `merge == true`: preserves unscanned items in `(tab_id, sub_tab)` and updates the
    ///   quantity/metadata of matched items (or inserts new items).
    pub fn apply_poe2_tab_items(
        &self,
        tab_id: &str,
        league: &str,
        sub_tab: &str,
        merge: bool,
        items: &[Poe2VirtualItem],
    ) -> Result<()> {
        let clean_sub = sub_tab.trim();
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        // Aggregate duplicate item names cleanly inside the same scan payload
        let mut merged: Vec<(String, String, u32, String, f32)> = Vec::new();
        for it in items {
            let nm = it.name.trim();
            if nm.is_empty() || it.quantity == 0 {
                continue;
            }
            if let Some(existing) = merged
                .iter_mut()
                .find(|(n, _, _, _, _)| n.eq_ignore_ascii_case(nm))
            {
                existing.2 = existing.2.saturating_add(it.quantity);
                existing.4 = existing.4.min(it.confidence);
            } else {
                merged.push((
                    nm.to_string(),
                    it.category.clone(),
                    it.quantity,
                    it.icon.clone(),
                    it.confidence,
                ));
            }
        }

        if merge {
            let mut find_stmt = tx.prepare(
                "SELECT id FROM poe2_stash_items
                 WHERE tab_id = ?1 AND sub_tab = ?2 AND lower(name) = lower(?3)
                 LIMIT 1",
            )?;
            let mut update_stmt = tx.prepare(
                "UPDATE poe2_stash_items
                 SET quantity = ?1,
                     category = ?2,
                     icon = CASE WHEN ?3 != '' THEN ?3 ELSE icon END,
                     confidence = ?4
                 WHERE id = ?5",
            )?;
            let mut insert_stmt = tx.prepare(
                "INSERT INTO poe2_stash_items (tab_id, league, sub_tab, name, category, quantity, icon, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (name, cat, qty, icon, conf) in &merged {
                let existing_id: Option<i64> = find_stmt
                    .query_row(params![tab_id, clean_sub, name], |r| r.get(0))
                    .ok();
                if let Some(eid) = existing_id {
                    update_stmt.execute(params![*qty as i64, cat, icon, *conf as f64, eid])?;
                } else {
                    insert_stmt.execute(params![
                        tab_id,
                        league,
                        clean_sub,
                        name,
                        cat,
                        *qty as i64,
                        icon,
                        *conf as f64
                    ])?;
                }
            }
        } else {
            if clean_sub.is_empty() {
                tx.execute(
                    "DELETE FROM poe2_stash_items WHERE tab_id = ?1",
                    params![tab_id],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM poe2_stash_items WHERE tab_id = ?1 AND sub_tab = ?2",
                    params![tab_id, clean_sub],
                )?;
            }
            let mut stmt = tx.prepare(
                "INSERT INTO poe2_stash_items (tab_id, league, sub_tab, name, category, quantity, icon, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (name, cat, qty, icon, conf) in &merged {
                stmt.execute(params![
                    tab_id,
                    league,
                    clean_sub,
                    name,
                    cat,
                    *qty as i64,
                    icon,
                    *conf as f64
                ])?;
            }
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE poe2_stash_tabs SET last_scanned_at = ?1 WHERE id = ?2",
            params![now, tab_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_poe2_tab_item(
        &self,
        tab_id: &str,
        league: &str,
        sub_tab: &str,
        name: &str,
        category: &str,
        quantity: u32,
        icon: &str,
    ) -> Result<()> {
        let clean = name.trim();
        let clean_sub = sub_tab.trim();
        if clean.is_empty() || quantity == 0 {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT id, quantity FROM poe2_stash_items
                 WHERE tab_id = ?1 AND sub_tab = ?2 AND lower(name) = lower(?3) LIMIT 1",
                params![tab_id, clean_sub, clean],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        if let Some((eid, prev_q)) = existing {
            tx.execute(
                "UPDATE poe2_stash_items SET quantity = ?1, category = ?2, icon = CASE WHEN ?3 != '' THEN ?3 ELSE icon END WHERE id = ?4",
                params![prev_q.saturating_add(quantity as i64), category, icon, eid],
            )?;
        } else {
            tx.execute(
                "INSERT INTO poe2_stash_items (tab_id, league, sub_tab, name, category, quantity, icon, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1.0)",
                params![tab_id, league, clean_sub, clean, category, quantity as i64, icon],
            )?;
        }
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE poe2_stash_tabs SET last_scanned_at = ?1 WHERE id = ?2",
            params![now, tab_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_poe2_item(&self, item_id: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM poe2_stash_items WHERE id = ?1", params![item_id])?;
        Ok(())
    }

    pub fn insert_poe2_snapshot(
        &self,
        league: &str,
        total_exalted: f64,
        divine_exalted: f64,
        trigger_kind: &str,
        items: &[Poe2SnapshotItemEntry],
    ) -> Result<i64> {
        let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".to_string());
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock();
        let prev_total: Option<f64> = conn
            .query_row(
                "SELECT total_exalted FROM poe2_snapshots WHERE league = ?1 ORDER BY id DESC LIMIT 1",
                params![league],
                |r| r.get(0),
            )
            .ok();
        let delta_exalted = prev_total.map(|p| total_exalted - p).unwrap_or(0.0);
        conn.execute(
            "INSERT INTO poe2_snapshots
             (league, timestamp, total_exalted, divine_exalted, delta_exalted, item_count, trigger_kind, items_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                league,
                now,
                total_exalted,
                divine_exalted,
                delta_exalted,
                items.len() as i64,
                trigger_kind,
                items_json,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn load_poe2_snapshots(&self, league: &str) -> Result<Vec<Poe2Snapshot>> {
        type RawPoe2SnapRow = (i64, String, String, f64, f64, f64, usize, String, String);
        let raw_rows: Vec<RawPoe2SnapRow> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare_cached(
                "SELECT id, league, timestamp, total_exalted, divine_exalted, delta_exalted, item_count, trigger_kind, items_json
                 FROM (
                     SELECT id, league, timestamp, total_exalted, divine_exalted, delta_exalted, item_count, trigger_kind, items_json
                     FROM poe2_snapshots
                     WHERE league = ?1
                     ORDER BY id DESC
                     LIMIT 5000
                 )
                 ORDER BY id ASC",
            )?;
            let mapped = stmt
                .query_map(params![league], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get::<_, i64>(6)?.max(0) as usize,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            mapped
        };

        // Deserialize JSON and compute O(S * N) chronological Item Flow diffs outside the SQLite lock
        let mut raw: Vec<Poe2Snapshot> = raw_rows
            .into_iter()
            .map(
                |(
                    id,
                    lg,
                    ts_s,
                    total_exalted,
                    divine_exalted,
                    delta_exalted,
                    item_count,
                    trigger_kind,
                    items_json,
                )| {
                    let timestamp = DateTime::parse_from_rfc3339(&ts_s)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    let items: Vec<Poe2SnapshotItemEntry> =
                        serde_json::from_str(&items_json).unwrap_or_default();
                    Poe2Snapshot {
                        id,
                        league: lg,
                        timestamp,
                        total_exalted,
                        divine_exalted,
                        delta_exalted,
                        item_count,
                        trigger_kind,
                        items,
                        flows: Vec::new(),
                    }
                },
            )
            .collect();

        for i in 0..raw.len() {
            if i == 0 {
                raw[i].delta_exalted = 0.0;
                continue;
            }
            raw[i].delta_exalted = raw[i].total_exalted - raw[i - 1].total_exalted;
            // Value tuple: (display_name, qty, unit_exalted, category, icon) for O(1) removed-item lookup
            let mut prev_map: std::collections::HashMap<
                String,
                (&str, i64, f64, &str, &str),
            > = std::collections::HashMap::with_capacity(raw[i - 1].items.len());
            for it in &raw[i - 1].items {
                let key = it.name.to_ascii_lowercase();
                let e = prev_map.entry(key).or_insert((
                    it.name.as_str(),
                    0,
                    it.unit_exalted,
                    it.category.as_str(),
                    it.icon.as_str(),
                ));
                e.1 += it.quantity as i64;
            }
            let mut curr_map: std::collections::HashMap<
                String,
                (&str, i64, f64, &str, &str),
            > = std::collections::HashMap::with_capacity(raw[i].items.len());
            for it in &raw[i].items {
                let key = it.name.to_ascii_lowercase();
                let e = curr_map.entry(key).or_insert((
                    it.name.as_str(),
                    0,
                    it.unit_exalted,
                    it.category.as_str(),
                    it.icon.as_str(),
                ));
                e.1 += it.quantity as i64;
                if it.unit_exalted > 0.0 {
                    e.2 = it.unit_exalted;
                }
            }
            let mut flows = Vec::new();
            for (key, c) in &curr_map {
                let prev_q = prev_map.get(key).map(|p| p.1).unwrap_or(0);
                let dq = c.1 - prev_q;
                if dq == 0 {
                    continue;
                }
                let unit = if c.2 > 0.0 {
                    c.2
                } else {
                    prev_map.get(key).map(|p| p.2).unwrap_or(0.0)
                };
                flows.push(Poe2SnapshotItemFlow {
                    name: c.0.to_string(),
                    category: c.3.to_string(),
                    icon: c.4.to_string(),
                    qty_delta: dq,
                    unit_exalted: unit,
                    value_delta_exalted: dq as f64 * unit,
                });
            }
            for (key, p) in &prev_map {
                if curr_map.contains_key(key) || p.1 == 0 {
                    continue;
                }
                let dq = -p.1;
                flows.push(Poe2SnapshotItemFlow {
                    name: p.0.to_string(),
                    category: p.3.to_string(),
                    icon: p.4.to_string(),
                    qty_delta: dq,
                    unit_exalted: p.2,
                    value_delta_exalted: dq as f64 * p.2,
                });
            }
            flows.sort_by(|a, b| {
                b.value_delta_exalted
                    .abs()
                    .total_cmp(&a.value_delta_exalted.abs())
            });
            raw[i].flows = flows;
        }
        raw.reverse(); // Newest first
        Ok(raw)
    }

    pub fn delete_poe2_snapshot(&self, snapshot_id: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM poe2_snapshots WHERE id = ?1",
            params![snapshot_id],
        )?;
        Ok(())
    }

}
