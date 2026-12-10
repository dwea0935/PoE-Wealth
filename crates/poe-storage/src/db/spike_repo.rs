use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::collections::HashMap;

use super::archive::encode_archived_payload;
use super::snapshot_repo::relink_league_snapshots;
use super::WealthDb;
use poe_core::models::snapshot::ArchivedSnapshotPayload;
use poe_core::models::storage::{PriceSpikeGuardRow, SnapshotFilteredSpike};

impl WealthDb {
    pub fn load_price_spike_guards(
        &self,
        league: &str,
    ) -> Result<HashMap<String, PriceSpikeGuardRow>> {
        let conn = self.conn.lock();
        let mut st = conn.prepare(
            "SELECT item_key, item_name, category, safe_unit_chaos, decision, decided_chaos, updated_at
               FROM price_spike_guards
              WHERE league = ?1",
        )?;
        let mut rows = st.query(params![league])?;
        let mut map = HashMap::new();
        while let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            let ts_str: String = r.get(6)?;
            let updated_at = DateTime::parse_from_rfc3339(&ts_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            map.insert(
                key.clone(),
                PriceSpikeGuardRow {
                    item_key: key,
                    item_name: r.get(1)?,
                    category: r.get(2)?,
                    safe_unit_chaos: r.get(3)?,
                    decision: r.get(4)?,
                    decided_chaos: r.get(5)?,
                    updated_at,
                },
            );
        }
        Ok(map)
    }

    pub fn upsert_price_spike_guards(
        &self,
        league: &str,
        rows: &[PriceSpikeGuardRow],
    ) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT INTO price_spike_guards
                    (league, item_key, item_name, category, safe_unit_chaos, decision, decided_chaos, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(league, item_key) DO UPDATE SET
                    item_name       = excluded.item_name,
                    category        = excluded.category,
                    safe_unit_chaos = excluded.safe_unit_chaos,
                    decision        = excluded.decision,
                    decided_chaos   = excluded.decided_chaos,
                    updated_at      = excluded.updated_at",
            )?;
            for row in rows {
                st.execute(params![
                    league,
                    row.item_key,
                    row.item_name,
                    row.category,
                    row.safe_unit_chaos,
                    row.decision,
                    row.decided_chaos,
                    row.updated_at.to_rfc3339(),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_price_spike_decision(&self, league: &str, row: &PriceSpikeGuardRow) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO price_spike_guards
                (league, item_key, item_name, category, safe_unit_chaos, decision, decided_chaos, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(league, item_key) DO UPDATE SET
                item_name       = excluded.item_name,
                category        = excluded.category,
                safe_unit_chaos = excluded.safe_unit_chaos,
                decision        = excluded.decision,
                decided_chaos   = excluded.decided_chaos,
                updated_at      = excluded.updated_at",
            params![
                league,
                row.item_key,
                row.item_name,
                row.category,
                row.safe_unit_chaos,
                row.decision,
                row.decided_chaos,
                row.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    /// Scans hot `snapshot_deltas` (and archived snapshots with large positive `delta_chaos`)
    /// for positive `'price'` delta rows (`total_chaos >= min_jump_chaos`) in chronological order.
    /// Returns `(snapshot_id, item_name, prev_unit_chaos, curr_unit_chaos)`.
    pub fn find_historical_price_spike_candidates(
        &self,
        league: &str,
        min_jump_chaos: f64,
    ) -> Result<Vec<(i64, String, f64, f64)>> {
        let mut candidates: Vec<(String, i64, String, f64, f64)> = Vec::new();
        let archived_big_snaps: Vec<(i64, String, u8)> = {
            let conn = self.conn.lock();
            {
                let mut st = conn.prepare(
                    "SELECT es.timestamp, sd.snapshot_id, sd.name, sd.prev_unit_chaos, sd.unit_chaos
                       FROM snapshot_deltas sd
                       JOIN economy_snapshots es ON es.id = sd.snapshot_id
                      WHERE es.league = ?1
                        AND es.archive_tier = 0
                        AND sd.delta_kind = 'price'
                        AND sd.total_chaos >= ?2
                      ORDER BY es.timestamp ASC, es.id ASC",
                )?;
                let mut rows = st.query(params![league, min_jump_chaos])?;
                while let Some(r) = rows.next()? {
                    candidates.push((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                        r.get(4)?,
                    ));
                }
            }
            let mut ast = conn.prepare(
                "SELECT id, timestamp, archive_tier
                   FROM economy_snapshots
                  WHERE league = ?1
                    AND archive_tier > 0
                    AND price_count > 0
                    AND delta_chaos >= ?2
                  ORDER BY timestamp ASC, id ASC",
            )?;
            let mut arows = ast.query(params![league, min_jump_chaos * 0.5])?;
            let mut out = Vec::new();
            while let Some(r) = arows.next()? {
                out.push((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, Option<i64>>(2)?.unwrap_or(1).clamp(1, 3) as u8,
                ));
            }
            out
        };

        if !archived_big_snaps.is_empty() {
            let reqs: Vec<(i64, u8)> = archived_big_snaps
                .iter()
                .map(|&(id, _, tier)| (id, tier))
                .collect();
            if let Ok(payloads) = self.load_archived_snapshot_payloads(&reqs) {
                let ts_by_id: HashMap<i64, String> = archived_big_snaps
                    .into_iter()
                    .map(|(id, ts, _)| (id, ts))
                    .collect();
                for (sid, payload) in payloads {
                    if let Some(ts) = ts_by_id.get(&sid) {
                        for pd in payload.price_deltas {
                            if pd.total_chaos >= min_jump_chaos {
                                candidates.push((
                                    ts.clone(),
                                    sid,
                                    pd.name,
                                    pd.prev_unit_chaos,
                                    pd.curr_unit_chaos,
                                ));
                            }
                        }
                    }
                }
            }
        }

        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Ok(candidates
            .into_iter()
            .map(|(_, sid, name, prev_u, curr_u)| (sid, name, prev_u, curr_u))
            .collect())
    }

    /// Clamps any poisoned `snapshot_baseline_items` entry for `item_name` exceeding
    /// `max_normal_unit_chaos` down to `clamped_unit_chaos`.
    pub fn clamp_poisoned_baseline_item(
        &self,
        league: &str,
        item_name: &str,
        max_normal_unit_chaos: f64,
        clamped_unit_chaos: f64,
    ) -> Result<bool> {
        let conn = self.conn.lock();
        let updated = conn.execute(
            "UPDATE snapshot_baseline_items
                SET unit_chaos = ?4
              WHERE league = ?1
                AND lower(name) = lower(?2)
                AND unit_chaos > ?3",
            params![
                league,
                item_name.trim(),
                max_normal_unit_chaos,
                clamped_unit_chaos.max(0.0)
            ],
        )?;
        Ok(updated > 0)
    }

    /// Atomically scrubs a historical price spike excursion starting at `(start_snapshot_id, item_name)`
    /// across `economy_snapshots`, `snapshot_deltas` (and archived tier blobs if `archive_tier > 0`),
    /// and `snapshot_baseline_items`, then relinks `delta_chaos` across the league so every snapshot
    /// satisfies `delta_chaos[i] == total_chaos[i] - total_chaos[i - 1]`.
    ///
    /// Returns `Ok(Some((anchor_unit_chaos, spiked_unit_chaos, category)))` if a spike was reverted.
    pub fn revert_historical_price_spike(
        &self,
        league: &str,
        start_snapshot_id: i64,
        item_name: &str,
        max_normal_unit_chaos: Option<f64>,
        audit_note: Option<(&str, &str)>,
    ) -> Result<Option<(f64, f64, String)>> {
        #[derive(Clone)]
        struct SnapHeader {
            id: i64,
            total_chaos: f64,
            stash_chaos: f64,
            tier: u8,
            flow_count: usize,
            price_count: usize,
        }
        #[derive(Clone)]
        struct HotDeltaRow {
            row_id: i64,
            kind: String,
            category: String,
            qty: i64,
            prev_unit: f64,
            curr_unit: f64,
            icon: String,
        }

        let target_lc = item_name.trim().to_ascii_lowercase();
        if target_lc.is_empty() {
            return Ok(None);
        }

        // 1. Read chronological headers & hot deltas for `target_lc`
        let (tail_snaps, mut hot_by_snap): (Vec<SnapHeader>, HashMap<i64, Vec<HotDeltaRow>>) = {
            let conn = self.conn.lock();
            let mut all = Vec::new();
            {
                let mut st = conn.prepare(
                    "SELECT id, total_chaos, stash_chaos, archive_tier, flow_count, price_count
                       FROM economy_snapshots
                      WHERE league = ?1
                      ORDER BY timestamp ASC, id ASC",
                )?;
                let mut rows = st.query(params![league])?;
                while let Some(r) = rows.next()? {
                    all.push(SnapHeader {
                        id: r.get(0)?,
                        total_chaos: r.get(1)?,
                        stash_chaos: r.get(2)?,
                        tier: r.get::<_, Option<i64>>(3)?.unwrap_or(0).clamp(0, 3) as u8,
                        flow_count: r.get::<_, Option<i64>>(4)?.unwrap_or(0).max(0) as usize,
                        price_count: r.get::<_, Option<i64>>(5)?.unwrap_or(0).max(0) as usize,
                    });
                }
            }
            let Some(start_pos) = all.iter().position(|s| s.id == start_snapshot_id) else {
                return Ok(None);
            };
            let tail: Vec<SnapHeader> = all.into_iter().skip(start_pos).collect();
            let mut map: HashMap<i64, Vec<HotDeltaRow>> = HashMap::new();
            {
                let mut dst = conn.prepare(
                    "SELECT sd.id, sd.snapshot_id, sd.delta_kind, sd.category, sd.quantity,
                            sd.prev_unit_chaos, sd.unit_chaos, sd.icon
                       FROM snapshot_deltas sd
                       JOIN economy_snapshots es ON es.id = sd.snapshot_id
                      WHERE es.league = ?1
                        AND es.archive_tier = 0
                        AND lower(sd.name) = ?2",
                )?;
                let mut rows = dst.query(params![league, target_lc])?;
                while let Some(r) = rows.next()? {
                    let sid: i64 = r.get(1)?;
                    map.entry(sid).or_default().push(HotDeltaRow {
                        row_id: r.get(0)?,
                        kind: r
                            .get::<_, Option<String>>(2)?
                            .unwrap_or_else(|| "flow".to_string()),
                        category: r.get(3)?,
                        qty: r.get(4)?,
                        prev_unit: r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                        curr_unit: r.get(6)?,
                        icon: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    });
                }
            }
            (tail, map)
        };

        // 2. Load archived payloads for any `tier > 0` snapshots in `tail_snaps`
        let arch_reqs: Vec<(i64, u8)> = tail_snaps
            .iter()
            .filter(|s| s.tier > 0)
            .map(|s| (s.id, s.tier))
            .collect();
        let mut arch_by_snap: HashMap<i64, ArchivedSnapshotPayload> = if !arch_reqs.is_empty() {
            self.load_archived_snapshot_payloads(&arch_reqs)?
                .into_iter()
                .collect()
        } else {
            HashMap::new()
        };

        // 3. Locate the triggering `'price'` delta in `start_snapshot_id`
        let start_snap = &tail_snaps[0];
        let trigger_opt: Option<(f64, f64, i64, String, String)> = if start_snap.tier == 0 {
            hot_by_snap.get(&start_snap.id).and_then(|rows| {
                rows.iter().find(|r| r.kind == "price").map(|r| {
                    (
                        r.prev_unit.max(0.0),
                        r.curr_unit,
                        r.qty,
                        r.category.clone(),
                        r.icon.clone(),
                    )
                })
            })
        } else {
            arch_by_snap.get(&start_snap.id).and_then(|p| {
                p.price_deltas
                    .iter()
                    .find(|d| d.name.trim().eq_ignore_ascii_case(&target_lc))
                    .map(|d| {
                        (
                            d.prev_unit_chaos.max(0.0),
                            d.curr_unit_chaos,
                            d.quantity as i64,
                            d.category.clone(),
                            d.icon.clone(),
                        )
                    })
            })
        };
        let Some((anchor_unit, spiked_unit, init_qty, category, trigger_icon)) = trigger_opt else {
            return Ok(None);
        };
        if spiked_unit <= anchor_unit + 0.01 || init_qty <= 0 {
            return Ok(None);
        }

        let normal_threshold = match max_normal_unit_chaos {
            Some(ceil) => ceil.max(anchor_unit * 2.0 + 5.0),
            None if anchor_unit > 0.0 => (anchor_unit * 2.5).max(anchor_unit + 25.0),
            None => (spiked_unit * 0.10).clamp(5.0, 50.0),
        };

        // 4. Walk chronological excursion across `tail_snaps` (unified hot + archive state machine)
        enum PriceRowAction {
            Keep,
            Delete,
            UpdateShift { prev_unit: f64, curr_unit: f64, net_shift: f64 },
        }
        struct ExcursionTracker {
            anchor_unit: f64,
            normal_threshold: f64,
            active_qty: i64,
            active_spiked_unit: f64,
            open: bool,
        }
        impl ExcursionTracker {
            fn subtract_excess(&self, total: &mut f64, stash: &mut f64) {
                let excess =
                    (self.active_qty.max(0) as f64) * (self.active_spiked_unit - self.anchor_unit).max(0.0);
                *total = (*total - excess).max(0.0);
                *stash = (*stash - excess).max(0.0);
            }

            fn evaluate_step(
                &mut self,
                is_start: bool,
                price_row: Option<(i64, f64)>,
                total: &mut f64,
                stash: &mut f64,
            ) -> PriceRowAction {
                if is_start {
                    self.subtract_excess(total, stash);
                    return PriceRowAction::Delete;
                }
                if let Some((qty, curr_u)) = price_row {
                    if curr_u <= self.normal_threshold {
                        let net_shift = (qty as f64) * (curr_u - self.anchor_unit);
                        self.open = false;
                        return if net_shift.abs() < 0.5 {
                            PriceRowAction::Delete
                        } else {
                            PriceRowAction::UpdateShift {
                                prev_unit: self.anchor_unit,
                                curr_unit: curr_u,
                                net_shift,
                            }
                        };
                    }
                    self.active_qty = qty.max(0);
                    self.active_spiked_unit = curr_u;
                    self.subtract_excess(total, stash);
                    return PriceRowAction::Delete;
                }
                if self.active_qty <= 0 {
                    self.open = false;
                } else {
                    self.subtract_excess(total, stash);
                }
                PriceRowAction::Keep
            }
        }

        let mut tracker = ExcursionTracker {
            anchor_unit,
            normal_threshold,
            active_qty: init_qty,
            active_spiked_unit: spiked_unit,
            open: true,
        };

        let mut hot_deletes: Vec<i64> = Vec::new();
        let mut hot_updates: Vec<(i64, f64, f64, f64)> = Vec::new();
        let mut snap_updates: Vec<(i64, f64, f64, usize, usize)> = Vec::new();
        let mut archive_rewrites: Vec<(u8, i64, usize, usize, usize, Vec<u8>)> = Vec::new();

        for (idx, snap) in tail_snaps.iter().enumerate() {
            if !tracker.open {
                break;
            }
            let is_start = idx == 0;
            let mut new_total = snap.total_chaos;
            let mut new_stash = snap.stash_chaos;
            let new_flow_cnt = snap.flow_count;
            let mut new_price_cnt = snap.price_count;

            if snap.tier == 0 {
                let rows = hot_by_snap.remove(&snap.id).unwrap_or_default();
                for r in &rows {
                    if r.kind == "flow" {
                        if !is_start {
                            tracker.active_qty = (tracker.active_qty + r.qty).max(0);
                        }
                        if r.curr_unit > normal_threshold {
                            hot_updates.push((r.row_id, 0.0, anchor_unit, (r.qty as f64) * anchor_unit));
                        }
                    }
                }
                let price_row = rows.iter().find(|r| r.kind == "price");
                let action = tracker.evaluate_step(
                    is_start,
                    price_row.map(|pr| (pr.qty, pr.curr_unit)),
                    &mut new_total,
                    &mut new_stash,
                );
                match action {
                    PriceRowAction::Keep => {}
                    PriceRowAction::Delete => {
                        if is_start {
                            for r in rows.iter().filter(|r| r.kind == "price") {
                                hot_deletes.push(r.row_id);
                                new_price_cnt = new_price_cnt.saturating_sub(1);
                            }
                        } else if let Some(pr) = price_row {
                            hot_deletes.push(pr.row_id);
                            new_price_cnt = new_price_cnt.saturating_sub(1);
                        }
                    }
                    PriceRowAction::UpdateShift { prev_unit, curr_unit, net_shift } => {
                        if let Some(pr) = price_row {
                            hot_updates.push((pr.row_id, prev_unit, curr_unit, net_shift));
                        }
                    }
                }
                snap_updates.push((snap.id, new_total, new_stash, new_flow_cnt, new_price_cnt));
            } else if let Some(mut payload) = arch_by_snap.remove(&snap.id) {
                let mut payload_dirty = false;
                for fd in &mut payload.deltas {
                    if fd.name.trim().eq_ignore_ascii_case(&target_lc) {
                        if !is_start {
                            tracker.active_qty = (tracker.active_qty + fd.quantity as i64).max(0);
                        }
                        if fd.unit_chaos > normal_threshold {
                            fd.unit_chaos = anchor_unit;
                            fd.total_chaos = (fd.quantity as f64) * anchor_unit;
                            payload_dirty = true;
                        }
                    }
                }
                let pos_opt = payload
                    .price_deltas
                    .iter()
                    .position(|d| d.name.trim().eq_ignore_ascii_case(&target_lc));
                let price_arg = pos_opt.map(|pos| {
                    let pd = &payload.price_deltas[pos];
                    (pd.quantity as i64, pd.curr_unit_chaos)
                });
                match tracker.evaluate_step(is_start, price_arg, &mut new_total, &mut new_stash) {
                    PriceRowAction::Keep => {}
                    PriceRowAction::Delete => {
                        if is_start {
                            let before = payload.price_deltas.len();
                            payload
                                .price_deltas
                                .retain(|d| !d.name.trim().eq_ignore_ascii_case(&target_lc));
                            payload_dirty |= payload.price_deltas.len() != before;
                        } else if let Some(pos) = pos_opt {
                            payload.price_deltas.remove(pos);
                            payload_dirty = true;
                        }
                    }
                    PriceRowAction::UpdateShift { prev_unit, net_shift, .. } => {
                        if let Some(pos) = pos_opt {
                            payload.price_deltas[pos].prev_unit_chaos = prev_unit;
                            payload.price_deltas[pos].total_chaos = net_shift;
                            payload_dirty = true;
                        }
                    }
                }
                let fc = payload.deltas.len();
                let pc = payload.price_deltas.len();
                snap_updates.push((snap.id, new_total, new_stash, fc, pc));
                if payload_dirty {
                    if let Ok((blob, raw_len)) =
                        encode_archived_payload(&payload.deltas, &payload.price_deltas, snap.tier)
                    {
                        archive_rewrites.push((snap.tier, snap.id, fc, pc, raw_len, blob));
                    }
                }
            } else if tracker.active_qty > 0 {
                // Archived header without payload on disk: subtract open excess safely
                tracker.subtract_excess(&mut new_total, &mut new_stash);
                snap_updates.push((snap.id, new_total, new_stash, new_flow_cnt, new_price_cnt));
            }
        }
        let excursion_open = tracker.open;

        // 5. Commit hot SQLite updates atomically and relink all `delta_chaos` across `league`
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            if !hot_deletes.is_empty() {
                let mut del_st = tx.prepare("DELETE FROM snapshot_deltas WHERE id = ?1")?;
                for rid in hot_deletes {
                    del_st.execute(params![rid])?;
                }
            }
            if !hot_updates.is_empty() {
                let mut upd_st = tx.prepare(
                    "UPDATE snapshot_deltas
                        SET prev_unit_chaos = ?2, unit_chaos = ?3, total_chaos = ?4
                      WHERE id = ?1",
                )?;
                for (rid, prev_u, curr_u, tot_c) in hot_updates {
                    upd_st.execute(params![rid, prev_u, curr_u, tot_c])?;
                }
            }
            if !snap_updates.is_empty() {
                let mut sup_st = tx.prepare(
                    "UPDATE economy_snapshots
                        SET total_chaos = ?2, stash_chaos = ?3, flow_count = ?4, price_count = ?5
                      WHERE id = ?1",
                )?;
                for (sid, tot_c, st_c, fc, pc) in snap_updates {
                    sup_st.execute(params![sid, tot_c, st_c, fc as i64, pc as i64])?;
                }
            }
            if excursion_open {
                tx.execute(
                    "UPDATE snapshot_baseline_items
                        SET unit_chaos = ?3
                      WHERE league = ?1
                        AND lower(name) = ?2
                        AND unit_chaos > ?4",
                    params![league, target_lc, anchor_unit, normal_threshold],
                )?;
            }
            let (act_kind, act_reason) = audit_note.unwrap_or((
                "reverted",
                "Manually reverted price spike from snapshot history",
            ));
            let avoided = (init_qty.max(1) as f64) * (spiked_unit - anchor_unit).max(0.0);
            tx.execute(
                "DELETE FROM snapshot_filtered_spikes
                  WHERE snapshot_id = ?1 AND lower(name) = ?2",
                params![start_snapshot_id, target_lc],
            )?;
            tx.execute(
                "INSERT INTO snapshot_filtered_spikes
                    (snapshot_id, name, category, quantity, raw_unit_chaos, safe_unit_chaos,
                     avoided_chaos, action_kind, reason, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    start_snapshot_id,
                    item_name.trim(),
                    category,
                    init_qty.max(1),
                    spiked_unit,
                    anchor_unit,
                    avoided,
                    act_kind,
                    act_reason,
                    trigger_icon,
                ],
            )?;
            relink_league_snapshots(&tx, league)?;
            tx.commit()?;
        }

        // 6. Persist any updated compressed archive blobs atomically per tier
        if !archive_rewrites.is_empty() {
            let mut arch = self.archives.lock();
            for tier_id in 1..=3u8 {
                let batch: Vec<_> = archive_rewrites
                    .iter()
                    .filter(|(t, _, _, _, _, _)| *t == tier_id)
                    .collect();
                if batch.is_empty() {
                    continue;
                }
                if let Ok(aconn) = arch.open_for_write(tier_id) {
                    if let Ok(tx) = aconn.transaction() {
                        for (_, sid, fc, pc, raw_len, blob) in batch {
                            let _ = tx.execute(
                                "UPDATE archived_snapshot_payloads
                                    SET flow_count = ?2, price_count = ?3, raw_bytes = ?4, compressed_blob = ?5
                                  WHERE snapshot_id = ?1",
                                params![*sid, *fc as i64, *pc as i64, *raw_len as i64, blob.as_slice()],
                            );
                        }
                        let _ = tx.commit();
                    }
                }
            }
        }

        Ok(Some((anchor_unit, spiked_unit, category)))
    }


    /// Persists filtered / clamped / quarantined API spike audit records for `snapshot_id`.
    pub fn save_snapshot_filtered_spikes(
        &self,
        snapshot_id: i64,
        spikes: &[SnapshotFilteredSpike],
    ) -> Result<()> {
        if spikes.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM snapshot_filtered_spikes WHERE snapshot_id = ?1",
            params![snapshot_id],
        )?;
        {
            let mut st = tx.prepare(
                "INSERT INTO snapshot_filtered_spikes
                    (snapshot_id, name, category, quantity, raw_unit_chaos, safe_unit_chaos,
                     avoided_chaos, action_kind, reason, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for sp in spikes {
                st.execute(params![
                    snapshot_id,
                    sp.name,
                    sp.category,
                    sp.quantity as i64,
                    sp.raw_unit_chaos,
                    sp.safe_unit_chaos,
                    sp.avoided_chaos,
                    sp.action_kind,
                    sp.reason,
                    sp.icon,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Batch-loads all filtered / reverted spike audit rows per `snapshot_id` for `league`.
    pub fn load_filtered_spikes_for_league(
        &self,
        league: &str,
    ) -> Result<HashMap<i64, Vec<SnapshotFilteredSpike>>> {
        let conn = self.conn.lock();
        let mut st = conn.prepare_cached(
            "SELECT fs.snapshot_id, fs.name, fs.category, fs.quantity,
                    fs.raw_unit_chaos, fs.safe_unit_chaos, fs.avoided_chaos,
                    fs.action_kind, fs.reason, fs.icon
               FROM snapshot_filtered_spikes fs
               JOIN economy_snapshots es ON es.id = fs.snapshot_id
              WHERE es.league = ?1
              ORDER BY ABS(fs.avoided_chaos) DESC, fs.id ASC",
        )?;
        let mut rows = st.query(params![league])?;
        let mut out: HashMap<i64, Vec<SnapshotFilteredSpike>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let sid: i64 = r.get(0)?;
            out.entry(sid).or_default().push(SnapshotFilteredSpike {
                name: r.get(1)?,
                category: r.get(2)?,
                quantity: r.get::<_, i64>(3)?.max(1) as u32,
                raw_unit_chaos: r.get(4)?,
                safe_unit_chaos: r.get(5)?,
                avoided_chaos: r.get(6)?,
                action_kind: r.get(7)?,
                reason: r.get(8)?,
                icon: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            });
        }
        Ok(out)
    }

}
