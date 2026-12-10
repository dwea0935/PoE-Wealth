use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::collections::HashMap;
use std::path::Path;

use super::archive::{decode_archived_payload, encode_archived_payload, target_archive_tier_for_age};
use super::character_repo::row_to_gear_event;
use super::WealthDb;
use poe_core::models::poe_item::is_ignored_scroll_name;
use poe_core::models::snapshot::{
    ArchivedSnapshotPayload, BaselineStack, DbMaintenanceStats, EconomySnapshot, SnapshotItemDelta,
    SnapshotPriceDelta,
};

impl WealthDb {
    pub fn load_snapshot_baseline(
        &self,
        league: &str,
    ) -> Result<std::collections::HashMap<String, BaselineStack>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT item_key, name, category, quantity, unit_chaos, icon
             FROM snapshot_baseline_items WHERE league = ?1",
        )?;
        let mut out = std::collections::HashMap::new();
        let mut rows = stmt.query(params![league])?;
        while let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            let name: String = r.get(1)?;
            if is_ignored_scroll_name(&name) {
                continue;
            }
            out.insert(
                key,
                BaselineStack {
                    name,
                    category: r.get(2)?,
                    quantity: r.get::<_, i64>(3)?.max(0) as u32,
                    unit_chaos: r.get(4)?,
                    icon: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                },
            );
        }
        Ok(out)
    }

    /// Atomically replaces the single compact rolling economy baseline map for `league`.
    pub fn replace_snapshot_baseline(
        &self,
        league: &str,
        stacks: &std::collections::HashMap<String, BaselineStack>,
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM snapshot_baseline_items WHERE league = ?1",
            params![league],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO snapshot_baseline_items
                 (league, item_key, name, category, quantity, unit_chaos, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (key, s) in stacks {
                stmt.execute(params![
                    league,
                    key,
                    s.name,
                    s.category,
                    s.quantity as i64,
                    s.unit_chaos,
                    s.icon,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Persists one economy snapshot together with its changed item deltas (capped to top 120),
    /// current character build valuation (`gear_chaos + gems_chaos`), and atomically binds any
    /// queued `character_gear_events` (`snapshot_id IS NULL`) in this league to the new snapshot.
    pub fn insert_economy_snapshot(&self, league: &str, snap: &EconomySnapshot) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let flow_cnt = snap.deltas.len().min(120) as i64;
        let price_cnt = snap.price_deltas.len().min(120) as i64;
        tx.execute(
            "INSERT INTO economy_snapshots
             (league, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
              stash_chaos, backpack_chaos, item_count, trigger_kind,
              build_chaos, build_delta_chaos, gear_chaos, gems_chaos,
              archive_tier, flow_count, price_count, build_character)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0, ?15, ?16, ?17)",
            params![
                league,
                snap.timestamp.to_rfc3339(),
                snap.duration_secs as i64,
                snap.total_chaos,
                snap.delta_chaos,
                snap.divine_chaos,
                snap.stash_chaos,
                snap.backpack_chaos,
                snap.item_count as i64,
                snap.trigger_kind,
                snap.build_chaos,
                snap.build_delta_chaos,
                snap.gear_chaos,
                snap.gems_chaos,
                flow_cnt,
                price_cnt,
                snap.build_character,
            ],
        )?;
        let snap_id = tx.last_insert_rowid();
        {
            let mut stmt = tx.prepare(
                "INSERT INTO snapshot_deltas
                 (snapshot_id, name, category, quantity, unit_chaos, total_chaos, icon, delta_kind, prev_unit_chaos)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for d in snap.deltas.iter().take(120) {
                stmt.execute(params![
                    snap_id,
                    d.name,
                    d.category,
                    d.quantity as i64,
                    d.unit_chaos,
                    d.total_chaos,
                    d.icon,
                    "flow",
                    0.0_f64,
                ])?;
            }
            for pd in snap.price_deltas.iter().take(120) {
                stmt.execute(params![
                    snap_id,
                    pd.name,
                    pd.category,
                    pd.quantity as i64,
                    pd.curr_unit_chaos,
                    pd.total_chaos,
                    pd.icon,
                    "price",
                    pd.prev_unit_chaos,
                ])?;
            }
        }
        // Attach all queued gear/gem upgrade events in this league to this global snapshot
        tx.execute(
            "UPDATE character_gear_events
                SET snapshot_id = ?1, queued = 0
              WHERE league = ?2 AND queued = 1",
            params![snap_id, league],
        )?;
        tx.commit()?;
        Ok(snap_id)
    }

    /// Deletes a snapshot (cascading its hot or archived deltas; gear upgrade events remain preserved with
    /// `snapshot_id = NULL` and `queued = 0` in `All History`) and re-links consecutive `delta_chaos`,
    /// `build_delta_chaos`, and `duration_secs` across surviving snapshots in that league.
    pub fn delete_economy_snapshot(&self, snapshot_id: i64) -> Result<()> {
        let mut archived_tier = 0u8;
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            let meta: Option<(String, i64)> = tx
                .query_row(
                    "SELECT league, archive_tier FROM economy_snapshots WHERE id = ?1",
                    params![snapshot_id],
                    |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0))),
                )
                .ok();
            tx.execute(
                "DELETE FROM economy_snapshots WHERE id = ?1",
                params![snapshot_id],
            )?;
            if let Some((lg, tier)) = meta {
                archived_tier = tier.clamp(0, 3) as u8;
                relink_league_snapshots(&tx, &lg)?;
            }
            tx.commit()?;
        }
        if archived_tier > 0 {
            let mut arch = self.archives.lock();
            if let Ok(Some(aconn)) = arch.open_for_read(archived_tier) {
                let _ = aconn.execute(
                    "DELETE FROM archived_snapshot_payloads WHERE snapshot_id = ?1",
                    params![snapshot_id],
                );
            }
        }
        Ok(())
    }

    pub fn load_economy_snapshots(
        &self,
        league: &str,
        limit: usize,
    ) -> Result<Vec<EconomySnapshot>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                    stash_chaos, backpack_chaos, item_count, trigger_kind,
                    build_chaos, build_delta_chaos, gear_chaos, gems_chaos,
                    archive_tier, flow_count, price_count, build_character
             FROM (
                SELECT id, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                       stash_chaos, backpack_chaos, item_count, trigger_kind,
                       build_chaos, build_delta_chaos, gear_chaos, gems_chaos,
                       archive_tier, flow_count, price_count, build_character
                FROM economy_snapshots
                WHERE league = ?1
                ORDER BY timestamp DESC, id DESC
                LIMIT ?2
             ) sub
             ORDER BY timestamp ASC, id ASC",
        )?;

        let mut out = Vec::new();
        let mut rows = stmt.query(params![league, limit as i64])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let ts_s: String = r.get(1)?;
            let timestamp = DateTime::parse_from_rfc3339(&ts_s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let archive_tier = r.get::<_, Option<i64>>(14)?.unwrap_or(0).clamp(0, 3) as u8;
            let flow_count = r.get::<_, Option<i64>>(15)?.unwrap_or(0).max(0) as usize;
            let price_count = r.get::<_, Option<i64>>(16)?.unwrap_or(0).max(0) as usize;
            let build_character = r.get::<_, Option<String>>(17)?.unwrap_or_default();
            out.push(EconomySnapshot {
                id,
                timestamp,
                duration_secs: r.get::<_, i64>(2)?.max(0) as u64,
                total_chaos: r.get(3)?,
                delta_chaos: r.get(4)?,
                divine_chaos: r.get(5)?,
                stash_chaos: r.get(6)?,
                backpack_chaos: r.get(7)?,
                item_count: r.get::<_, i64>(8)?.max(0) as usize,
                trigger_kind: r
                    .get::<_, Option<String>>(9)?
                    .unwrap_or_else(|| "manual".to_string()),
                build_character,
                build_chaos: r.get::<_, Option<f64>>(10)?.unwrap_or(0.0),
                build_delta_chaos: r.get::<_, Option<f64>>(11)?.unwrap_or(0.0),
                gear_chaos: r.get::<_, Option<f64>>(12)?.unwrap_or(0.0),
                gems_chaos: r.get::<_, Option<f64>>(13)?.unwrap_or(0.0),
                archive_tier,
                flow_count,
                price_count,
                deltas: Vec::new(),
                price_deltas: Vec::new(),
                gear_events: Vec::new(),
            });
        }
        drop(rows);
        drop(stmt);

        if out.is_empty() {
            return Ok(out);
        }

        // Batch-load ONLY hot (`archive_tier = 0`, `< 7 days`) `snapshot_deltas` into memory up front!
        // Archived snapshots (`>= 7 days`) keep their 120-byte summary headers in RAM and decompress
        // on demand into a bounded 32-slot LRU cache when viewed.
        let mut idx_by_id = std::collections::HashMap::with_capacity(out.len());
        for (i, snap) in out.iter().enumerate() {
            idx_by_id.insert(snap.id, i);
        }

        let mut delta_stmt = conn.prepare_cached(
            "SELECT snapshot_id, name, category, quantity, unit_chaos, total_chaos, icon, delta_kind, prev_unit_chaos
               FROM snapshot_deltas
              WHERE snapshot_id IN (
                    SELECT id FROM economy_snapshots
                     WHERE league = ?1 AND archive_tier = 0
                     ORDER BY timestamp DESC, id DESC
                     LIMIT ?2
              )
              ORDER BY (total_chaos >= 0) DESC, ABS(total_chaos) DESC",
        )?;
        let mut drows = delta_stmt.query(params![league, limit as i64])?;
        while let Some(dr) = drows.next()? {
            let sid: i64 = dr.get(0)?;
            let Some(&slot) = idx_by_id.get(&sid) else {
                continue;
            };
            let name: String = dr.get(1)?;
            let category: String = dr.get(2)?;
            let qty: i64 = dr.get(3)?;
            let unit_chaos: f64 = dr.get(4)?;
            let total_chaos: f64 = dr.get(5)?;
            let icon: String = dr.get::<_, Option<String>>(6)?.unwrap_or_default();
            let kind: String = dr
                .get::<_, Option<String>>(7)?
                .unwrap_or_else(|| "flow".to_string());
            let prev_unit_chaos: f64 = dr.get::<_, Option<f64>>(8)?.unwrap_or(0.0);
            if kind == "price" {
                out[slot].price_deltas.push(SnapshotPriceDelta {
                    name,
                    category,
                    quantity: qty.max(0).min(u32::MAX as i64) as u32,
                    prev_unit_chaos,
                    curr_unit_chaos: unit_chaos,
                    total_chaos,
                    icon,
                });
            } else {
                out[slot].deltas.push(SnapshotItemDelta {
                    name,
                    category,
                    quantity: qty.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                    unit_chaos,
                    total_chaos,
                    icon,
                });
            }
        }
        drop(drows);
        drop(delta_stmt);

        for snap in &mut out {
            if snap.archive_tier == 0 {
                snap.flow_count = snap.deltas.len();
                snap.price_count = snap.price_deltas.len();
            }
        }

        let mut gear_ev_stmt = conn.prepare_cached(
            "SELECT id, league, character_name, timestamp, event_kind, item_kind, slot_id,
                    new_item_id, new_name, new_base_type, new_frame_type, new_icon,
                    old_item_id, old_name, old_est_chaos, new_est_chaos,
                    paid_chaos, paid_currency, divine_chaos, snapshot_id
               FROM character_gear_events
              WHERE snapshot_id IN (
                    SELECT id FROM economy_snapshots
                     WHERE league = ?1
                     ORDER BY timestamp DESC, id DESC
                     LIMIT ?2
              )
              ORDER BY timestamp DESC, id DESC",
        )?;
        let mut erows = gear_ev_stmt.query(params![league, limit as i64])?;
        while let Some(er) = erows.next()? {
            let ev = row_to_gear_event(er)?;
            if let Some(sid) = ev.snapshot_id {
                if let Some(&slot) = idx_by_id.get(&sid) {
                    out[slot].gear_events.push(ev);
                }
            }
        }
        Ok(out)
    }

    /// Loads and decompresses specific archived snapshot detail payloads (`tier` in `1..=3`) from
    /// `poe-wealth-7d.db`, `poe-wealth-30d.db`, or `poe-wealth-180d.db` without touching or locking
    /// the hot `poe-wealth.db` connection. Decompression runs outside all SQLite locks.
    pub fn load_archived_snapshot_payloads(
        &self,
        requests: &[(i64, u8)],
    ) -> Result<Vec<(i64, ArchivedSnapshotPayload)>> {
        if requests.is_empty() {
            return Ok(Vec::new());
        }
        let mut raw_blobs: Vec<(i64, Vec<u8>)> = Vec::with_capacity(requests.len());
        {
            let mut arch = self.archives.lock();
            for &(snap_id, hint_tier) in requests {
                let candidate_tiers: &[u8] = match hint_tier {
                    1 => &[1, 2, 3],
                    2 => &[2, 3, 1],
                    3 => &[3, 2, 1],
                    _ => &[1, 2, 3],
                };
                for &tier in candidate_tiers {
                    if let Ok(Some(aconn)) = arch.open_for_read(tier) {
                        if let Ok(blob) = aconn.query_row(
                            "SELECT compressed_blob FROM archived_snapshot_payloads WHERE snapshot_id = ?1",
                            params![snap_id],
                            |r| r.get::<_, Vec<u8>>(0),
                        ) {
                            raw_blobs.push((snap_id, blob));
                            break;
                        }
                    }
                }
            }
        }

        let mut decoded = Vec::with_capacity(raw_blobs.len());
        for (snap_id, blob) in raw_blobs {
            if let Ok(payload) = decode_archived_payload(&blob) {
                decoded.push((snap_id, payload));
            }
        }
        Ok(decoded)
    }

    /// Lossless age-tiered SQLite archival & compaction (zero historical data deletion):
    /// - `< 7 days` (Tier 0 Hot): uncompressed live `snapshot_deltas` in `poe-wealth.db`.
    /// - `7 .. 30 days` (Tier 1 Warm): string-interned DEFLATE level-3 blob in `poe-wealth-7d.db`.
    /// - `30 .. 180 days` (Tier 2 Cold): string-interned DEFLATE level-6 blob in `poe-wealth-30d.db`.
    /// - `>= 180 days` (Tier 3 Deep): string-interned DEFLATE level-9 blob in `poe-wealth-180d.db`.
    pub fn maintain_snapshots(
        &self,
        league: &str,
        now: DateTime<Utc>,
        db_path: Option<&Path>,
        full_vacuum: bool,
    ) -> Result<DbMaintenanceStats> {
        struct PromotionJob {
            snap_id: i64,
            ts_rfc3339: String,
            old_tier: u8,
            new_tier: u8,
            deltas: Vec<SnapshotItemDelta>,
            price_deltas: Vec<SnapshotPriceDelta>,
        }

        // Step 1: Identify snapshots ready to graduate to a colder tier (locking `conn` only)
        let mut jobs: Vec<PromotionJob> = Vec::new();
        {
            let conn = self.conn.lock();
            let mut st = conn.prepare(
                "SELECT id, timestamp, archive_tier FROM economy_snapshots
                  WHERE league = ?1 ORDER BY timestamp ASC, id ASC",
            )?;
            let mut rows = st.query(params![league])?;
            let mut hot_ids_to_load: HashMap<i64, usize> = HashMap::new();
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let ts_s: String = r.get(1)?;
                let old_tier = r.get::<_, Option<i64>>(2)?.unwrap_or(0).clamp(0, 3) as u8;
                let ts = DateTime::parse_from_rfc3339(&ts_s)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or(now);
                let new_tier = target_archive_tier_for_age(now, ts);
                if new_tier > old_tier {
                    let idx = jobs.len();
                    if old_tier == 0 {
                        hot_ids_to_load.insert(id, idx);
                    }
                    jobs.push(PromotionJob {
                        snap_id: id,
                        ts_rfc3339: ts_s,
                        old_tier,
                        new_tier,
                        deltas: Vec::new(),
                        price_deltas: Vec::new(),
                    });
                }
            }
            drop(rows);
            drop(st);

            if !hot_ids_to_load.is_empty() {
                let mut dst = conn.prepare(
                    "SELECT snapshot_id, name, category, quantity, unit_chaos, total_chaos, icon, delta_kind, prev_unit_chaos
                       FROM snapshot_deltas
                      WHERE snapshot_id IN (SELECT id FROM economy_snapshots WHERE league = ?1 AND archive_tier = 0)
                      ORDER BY (total_chaos >= 0) DESC, ABS(total_chaos) DESC",
                )?;
                let mut drows = dst.query(params![league])?;
                while let Some(dr) = drows.next()? {
                    let sid: i64 = dr.get(0)?;
                    let Some(&jidx) = hot_ids_to_load.get(&sid) else {
                        continue;
                    };
                    let name: String = dr.get(1)?;
                    let category: String = dr.get(2)?;
                    let qty: i64 = dr.get(3)?;
                    let unit_chaos: f64 = dr.get(4)?;
                    let total_chaos: f64 = dr.get(5)?;
                    let icon: String = dr.get::<_, Option<String>>(6)?.unwrap_or_default();
                    let kind: String = dr
                        .get::<_, Option<String>>(7)?
                        .unwrap_or_else(|| "flow".to_string());
                    let prev_unit_chaos: f64 = dr.get::<_, Option<f64>>(8)?.unwrap_or(0.0);
                    if kind == "price" {
                        jobs[jidx].price_deltas.push(SnapshotPriceDelta {
                            name,
                            category,
                            quantity: qty.max(0).min(u32::MAX as i64) as u32,
                            prev_unit_chaos,
                            curr_unit_chaos: unit_chaos,
                            total_chaos,
                            icon,
                        });
                    } else {
                        jobs[jidx].deltas.push(SnapshotItemDelta {
                            name,
                            category,
                            quantity: qty.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                            unit_chaos,
                            total_chaos,
                            icon,
                        });
                    }
                }
            }
        }

        // Step 2: Load existing payloads for archive-to-archive promotions (`1 -> 2/3` or `2 -> 3`)
        let archive_promotions: Vec<(i64, u8)> = jobs
            .iter()
            .filter(|j| j.old_tier > 0)
            .map(|j| (j.snap_id, j.old_tier))
            .collect();
        if !archive_promotions.is_empty() {
            let loaded_map: HashMap<i64, ArchivedSnapshotPayload> = self
                .load_archived_snapshot_payloads(&archive_promotions)?
                .into_iter()
                .collect();
            for j in &mut jobs {
                if j.old_tier > 0 {
                    if let Some(p) = loaded_map.get(&j.snap_id) {
                        j.deltas = p.deltas.clone();
                        j.price_deltas = p.price_deltas.clone();
                    }
                }
            }
        }

        // Step 3: Encode & compress payloads outside ALL SQLite locks
        struct EncodedJob {
            snap_id: i64,
            ts_rfc3339: String,
            old_tier: u8,
            new_tier: u8,
            flow_count: usize,
            price_count: usize,
            raw_bytes: usize,
            blob: Vec<u8>,
        }
        let mut encoded: Vec<EncodedJob> = Vec::with_capacity(jobs.len());
        for j in jobs {
            let (blob, raw_bytes) =
                encode_archived_payload(&j.deltas, &j.price_deltas, j.new_tier)?;
            encoded.push(EncodedJob {
                snap_id: j.snap_id,
                ts_rfc3339: j.ts_rfc3339,
                old_tier: j.old_tier,
                new_tier: j.new_tier,
                flow_count: j.deltas.len(),
                price_count: j.price_deltas.len(),
                raw_bytes,
                blob,
            });
        }

        let promoted_snapshots = encoded.len();

        // Step 4: Write compressed blobs to target tier DBs and commit BEFORE mutating `poe-wealth.db`
        if !encoded.is_empty() {
            let mut arch = self.archives.lock();
            for target_tier in 1..=3u8 {
                if !encoded.iter().any(|e| e.new_tier == target_tier) {
                    continue;
                }
                let aconn = arch.open_for_write(target_tier)?;
                let tx = aconn.transaction()?;
                {
                    let mut ins = tx.prepare(
                        "INSERT OR REPLACE INTO archived_snapshot_payloads
                         (snapshot_id, league, timestamp, flow_count, price_count, raw_bytes, compressed_blob)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    )?;
                    for e in encoded.iter().filter(|e| e.new_tier == target_tier) {
                        ins.execute(params![
                            e.snap_id,
                            league,
                            e.ts_rfc3339,
                            e.flow_count as i64,
                            e.price_count as i64,
                            e.raw_bytes as i64,
                            e.blob,
                        ])?;
                    }
                }
                tx.commit()?;
            }
        }

        // Step 5: Atomically update `economy_snapshots.archive_tier` & remove migrated hot `snapshot_deltas`
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            if !encoded.is_empty() {
                let mut upd = tx.prepare(
                    "UPDATE economy_snapshots
                        SET archive_tier = ?2, flow_count = ?3, price_count = ?4
                      WHERE id = ?1",
                )?;
                let mut del_hot =
                    tx.prepare("DELETE FROM snapshot_deltas WHERE snapshot_id = ?1")?;
                for e in &encoded {
                    upd.execute(params![
                        e.snap_id,
                        e.new_tier as i64,
                        e.flow_count as i64,
                        e.price_count as i64,
                    ])?;
                    if e.old_tier == 0 {
                        del_hot.execute(params![e.snap_id])?;
                    }
                }
            }
            if full_vacuum {
                let _ = tx.execute("DELETE FROM net_worth_snapshots", []);
                let _ = tx.execute("DELETE FROM runs", []);
            }
            tx.commit()?;

            if full_vacuum {
                let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
            } else if !encoded.is_empty() {
                let _ = conn.execute_batch("PRAGMA incremental_vacuum(64);");
            }
        }

        // Step 6: Remove rows promoted out of older archive tiers (`7d -> 30d`, `30d -> 180d`) & compact archives
        {
            let mut arch = self.archives.lock();
            for prev_tier in 1..=2u8 {
                let moved_ids: Vec<i64> = encoded
                    .iter()
                    .filter(|e| e.old_tier == prev_tier && e.new_tier > prev_tier)
                    .map(|e| e.snap_id)
                    .collect();
                if !moved_ids.is_empty() {
                    if let Ok(Some(aconn)) = arch.open_for_read(prev_tier) {
                        if let Ok(tx) = aconn.transaction() {
                            if let Ok(mut del) = tx.prepare(
                                "DELETE FROM archived_snapshot_payloads WHERE snapshot_id = ?1",
                            ) {
                                for sid in moved_ids {
                                    let _ = del.execute(params![sid]);
                                }
                            }
                            let _ = tx.commit();
                        }
                    }
                }
            }
            for tier in 1..=3u8 {
                if let Ok(Some(aconn)) = arch.open_for_read(tier) {
                    if full_vacuum {
                        let _ = aconn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
                    } else if !encoded.is_empty() {
                        let _ = aconn.execute_batch("PRAGMA incremental_vacuum(32);");
                    }
                }
            }
        }

        let mut stats = self.db_stats(league, db_path);
        stats.promoted_snapshots = promoted_snapshots;
        Ok(stats)
    }

}

pub(super) fn relink_league_snapshots(tx: &rusqlite::Transaction<'_>, league: &str) -> Result<()> {
    let surviving: Vec<(i64, String, f64, f64, String)> = {
        let mut st = tx.prepare(
            "SELECT id, timestamp, total_chaos, build_chaos, build_character
               FROM economy_snapshots
              WHERE league = ?1 ORDER BY timestamp ASC, id ASC",
        )?;
        let mut rows = st.query(params![league])?;
        let mut acc = Vec::new();
        while let Some(r) = rows.next()? {
            acc.push((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            ));
        }
        acc
    };
    let mut upd = tx.prepare(
        "UPDATE economy_snapshots
            SET duration_secs = ?2, delta_chaos = ?3, build_delta_chaos = ?4
          WHERE id = ?1",
    )?;
    let mut prev_stash: Option<(DateTime<Utc>, f64)> = None;
    let mut last_build_by_char: HashMap<String, f64> = HashMap::new();
    for (id, ts_s, total_c, build_c, build_char) in surviving {
        let ts = DateTime::parse_from_rfc3339(&ts_s)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let (dur, delta) = match prev_stash {
            Some((pts, pc)) => (
                ts.signed_duration_since(pts).num_seconds().max(0),
                total_c - pc,
            ),
            None => (0, 0.0),
        };
        let char_key = build_char.trim().to_ascii_lowercase();
        let b_delta = if build_c > 0.0 {
            let prev_b = last_build_by_char.get(&char_key).copied().unwrap_or(0.0);
            last_build_by_char.insert(char_key, build_c);
            if prev_b > 0.0 {
                build_c - prev_b
            } else {
                0.0
            }
        } else {
            0.0
        };
        upd.execute(params![id, dur, delta, b_delta])?;
        prev_stash = Some((ts, total_c));
    }
    Ok(())
}

impl WealthDb {
    /// Infers `build_character` on pre-1.2.15 snapshots (`build_character = '' AND build_chaos > 0`)
    /// from committed `character_gear_events` or per-character build totals in `character_gear_items`,
    /// then repairs any cross-character `build_delta_chaos` transitions so switching characters never
    /// masquerades as a build value loss or gain.
    pub fn backfill_and_repair_snapshot_build_characters(&self, league: &str) -> Result<usize> {
        if league.trim().is_empty() {
            return Ok(0);
        }
        let known_chars: Vec<String> = {
            let conn = self.conn.lock();
            let mut st = conn.prepare(
                "SELECT DISTINCT character_name FROM character_gear_items WHERE league = ?1",
            )?;
            let rows = st.query_map(params![league], |r| r.get::<_, String>(0))?;
            rows.filter_map(Result::ok)
                .filter(|s| !s.trim().is_empty())
                .collect()
        };
        let char_totals: Vec<(String, f64)> = known_chars
            .into_iter()
            .map(|cn| {
                let tot = self.compute_character_build_breakdown(league, &cn).total_chaos();
                (cn, tot)
            })
            .filter(|(_, tot)| *tot > 0.0)
            .collect();

        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        let mut event_char_by_snap: HashMap<i64, String> = HashMap::new();
        {
            let mut st = tx.prepare(
                "SELECT snapshot_id, character_name
                   FROM character_gear_events
                  WHERE league = ?1 AND snapshot_id IS NOT NULL
                  ORDER BY id ASC",
            )?;
            let mut rows = st.query(params![league])?;
            while let Some(r) = rows.next()? {
                let sid: i64 = r.get(0)?;
                let cname: String = r.get(1)?;
                if !cname.trim().is_empty() {
                    event_char_by_snap.entry(sid).or_insert(cname);
                }
            }
        }

        let snaps: Vec<(i64, String, f64, f64)> = {
            let mut st = tx.prepare(
                "SELECT id, build_character, build_chaos, build_delta_chaos
                   FROM economy_snapshots
                  WHERE league = ?1
                  ORDER BY timestamp ASC, id ASC",
            )?;
            let mut rows = st.query(params![league])?;
            let mut out = Vec::new();
            while let Some(r) = rows.next()? {
                out.push((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                ));
            }
            out
        };

        let mut last_build_by_char: HashMap<String, f64> = HashMap::new();
        let mut updated = 0usize;
        {
            let mut upd = tx.prepare(
                "UPDATE economy_snapshots
                    SET build_character = ?2, build_delta_chaos = ?3
                  WHERE id = ?1",
            )?;
            for (id, orig_char, build_c, orig_b_delta) in snaps {
                let mut resolved_char = orig_char.trim().to_string();
                if resolved_char.is_empty() && build_c > 0.0 {
                    if let Some(ev_c) = event_char_by_snap.get(&id) {
                        resolved_char = ev_c.clone();
                    } else if let Some((best_c, _)) = char_totals
                        .iter()
                        .filter_map(|(cn, tot)| {
                            let dist = (build_c / *tot).ln().abs();
                            (dist <= 0.45).then_some((cn, dist))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                    {
                        resolved_char = best_c.clone();
                    } else if char_totals.len() == 1 {
                        resolved_char = char_totals[0].0.clone();
                    }
                }

                let expected_delta = if build_c > 0.0 && !resolved_char.is_empty() {
                    let key = resolved_char.to_ascii_lowercase();
                    let prev_b = last_build_by_char.get(&key).copied().unwrap_or(0.0);
                    last_build_by_char.insert(key, build_c);
                    if prev_b > 0.0 {
                        build_c - prev_b
                    } else {
                        0.0
                    }
                } else {
                    orig_b_delta
                };

                if resolved_char != orig_char || (expected_delta - orig_b_delta).abs() > 0.5 {
                    upd.execute(params![id, resolved_char, expected_delta])?;
                    updated += 1;
                }
            }
        }
        tx.commit()?;
        Ok(updated)
    }
}

