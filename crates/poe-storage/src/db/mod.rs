mod archive;
mod character_repo;
mod goal_repo;
mod poe2_repo;
mod snapshot_repo;
mod spike_repo;
mod stash_repo;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use archive::{archive_db_path_for_tier, decode_archived_payload, encode_archived_payload};
pub use poe_core::models::storage::*;

use archive::ArchiveConns;
#[cfg(test)]
use poe_core::models::goal::{GoalDetailsPayload, GOAL_TOOLTIP_REV};
#[cfg(test)]
use poe_core::models::poe_item::{
    CharacterGearSnapshot, CharacterItem, ItemTooltipData, NormalizedItem, StashTabMeta, TabColour,
};
use poe_core::models::snapshot::{DbMaintenanceStats, NetWorthPoint};
#[cfg(test)]
use poe_core::models::snapshot::{
    ArchivedSnapshotPayload, BaselineStack, EconomySnapshot, SnapshotItemDelta, SnapshotPriceDelta,
};
#[cfg(test)]
use std::collections::HashMap;

#[derive(Clone)]
pub struct WealthDb {
    conn: Arc<Mutex<Connection>>,
    archives: Arc<Mutex<ArchiveConns>>,
}

impl WealthDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed creating DB directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Failed opening SQLite database {}", path.display()))?;
        Self::init_conn_with_path(conn, Some(path.to_path_buf()))
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn_with_path(conn, None)
    }

    fn init_conn_with_path(mut conn: Connection, base_db_path: Option<PathBuf>) -> Result<Self> {
        conn.execute_batch(include_str!("../schema.sql"))
            .context("Failed initializing SQLite schema")?;

        const CURRENT_DB_SCHEMA_VERSION: i32 = 3;
        let schema_v: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);

        if schema_v < CURRENT_DB_SCHEMA_VERSION {
            // Seamless schema upgrades for pre-existing databases (run once per DB version)
            for ddl in [
                "ALTER TABLE run_loot ADD COLUMN icon TEXT NOT NULL DEFAULT ''",
                "ALTER TABLE tracked_goals ADD COLUMN notify_on_reach INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE tracked_goals ADD COLUMN notified_reached INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE tracked_goals ADD COLUMN properties_json TEXT NOT NULL DEFAULT '[]'",
                "ALTER TABLE tracked_goals ADD COLUMN enchant_mods_json TEXT NOT NULL DEFAULT '[]'",
                "ALTER TABLE tracked_goals ADD COLUMN mutated_mods_json TEXT NOT NULL DEFAULT '[]'",
                "ALTER TABLE tracked_goals ADD COLUMN sec_descr TEXT NOT NULL DEFAULT ''",
                "ALTER TABLE tracked_goals ADD COLUMN corrupted INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE tracked_goals ADD COLUMN description TEXT NOT NULL DEFAULT ''",
                "ALTER TABLE tracked_goals ADD COLUMN tooltip_rev INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE tracked_goals ADD COLUMN last_unit_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE stash_items ADD COLUMN map_hint TEXT",
                "ALTER TABLE stash_items ADD COLUMN tooltip_json TEXT",
                "ALTER TABLE backpack_items ADD COLUMN map_hint TEXT",
                "ALTER TABLE snapshot_deltas ADD COLUMN delta_kind TEXT NOT NULL DEFAULT 'flow'",
                "ALTER TABLE snapshot_deltas ADD COLUMN prev_unit_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE character_gear_items ADD COLUMN item_kind TEXT NOT NULL DEFAULT 'gear'",
                "ALTER TABLE character_gear_items ADD COLUMN trade_chaos REAL",
                "ALTER TABLE character_gear_items ADD COLUMN trade_listing_count INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE character_gear_items ADD COLUMN trade_query_url TEXT",
                "ALTER TABLE character_gear_items ADD COLUMN trade_note TEXT",
                "ALTER TABLE character_gear_items ADD COLUMN trade_checked_at TEXT",
                "ALTER TABLE character_gear_items ADD COLUMN ninja_chaos REAL",
                "ALTER TABLE character_gear_items ADD COLUMN query_prefs_json TEXT",
                "ALTER TABLE economy_snapshots ADD COLUMN build_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE economy_snapshots ADD COLUMN build_delta_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE economy_snapshots ADD COLUMN gear_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE economy_snapshots ADD COLUMN gems_chaos REAL NOT NULL DEFAULT 0.0",
                "ALTER TABLE economy_snapshots ADD COLUMN archive_tier INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE economy_snapshots ADD COLUMN flow_count INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE economy_snapshots ADD COLUMN price_count INTEGER NOT NULL DEFAULT 0",
                "ALTER TABLE economy_snapshots ADD COLUMN build_character TEXT NOT NULL DEFAULT ''",
                "ALTER TABLE poe2_stash_items ADD COLUMN sub_tab TEXT NOT NULL DEFAULT ''",
            ] {
                let _ = conn.execute(ddl, []);
            }
            if conn
                .execute(
                    "ALTER TABLE character_gear_events ADD COLUMN queued INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .is_ok()
            {
                // One-time upgrade for pre-existing databases: preserve any currently queued events
                let _ = conn.execute(
                    "UPDATE character_gear_events SET queued = 1 WHERE snapshot_id IS NULL",
                    [],
                );
            }
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_char_gear_events_queued
                    ON character_gear_events (league, queued) WHERE queued = 1;
                 CREATE INDEX IF NOT EXISTS idx_char_equip_cache_lc
                    ON character_equipment_cache (lower(league), lower(character_name));
                 CREATE INDEX IF NOT EXISTS idx_char_manual_viscera_lc
                    ON character_manual_viscera (lower(league), lower(character_name));
                 CREATE INDEX IF NOT EXISTS idx_poe2_items_tab_name_lc
                    ON poe2_stash_items (tab_id, lower(name));
                 CREATE INDEX IF NOT EXISTS idx_poe2_items_tab_sub_name_lc
                    ON poe2_stash_items (tab_id, sub_tab, lower(name));
                 CREATE INDEX IF NOT EXISTS idx_stash_items_league_frame
                    ON stash_items (league, frame_type);",
            )
            .context("Failed creating SQLite indexes")?;

            // Seamless migration for legacy PoE 2 "Socketables" tabs -> "Augment" + 5 sub-tabs,
            // and v2 -> v3 repair moving Kalguuran Runes (Ancient Rune / Warding Rune / Rune of)
            // previously misfiled under "Ancient Augments" into "Kalguuran Runes".
            let _ = conn.execute(
                "UPDATE poe2_stash_tabs
                 SET name = CASE WHEN lower(trim(name)) = 'socketables' THEN 'Augment' ELSE name END,
                     tab_kind = 'Augment'
                 WHERE lower(trim(tab_kind)) = 'socketables'",
                [],
            );
            let aug_fix_items: Vec<(i64, String, String, String)> = conn
                .prepare(
                    "SELECT i.id, i.sub_tab, i.name, i.category
                     FROM poe2_stash_items i
                     JOIN poe2_stash_tabs t ON t.id = i.tab_id
                     WHERE lower(trim(t.tab_kind)) IN ('augment', 'socketables')
                       AND (trim(i.sub_tab) = '' OR i.sub_tab = 'Ancient Augments')",
                )
                .and_then(|mut st| {
                    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                        .collect::<std::result::Result<Vec<_>, _>>()
                })
                .unwrap_or_default();
            if !aug_fix_items.is_empty() {
                if let Ok(mut up) =
                    conn.prepare("UPDATE poe2_stash_items SET sub_tab = ?1 WHERE id = ?2")
                {
                    for (item_id, cur_sub, name, cat) in aug_fix_items {
                        let inferred = infer_poe2_augment_sub_tab(&name, &cat);
                        if cur_sub.trim().is_empty() || inferred == "Kalguuran Runes" {
                            let _ = up.execute(params![inferred, item_id]);
                        }
                    }
                }
            }

            // Purge ignored basic scrolls/scraps from cached tables and rolling baseline
            // so they neither inflate valuation nor fabricate phantom negative snapshot diffs.
            for cleanup_sql in [
                "DELETE FROM stash_items
                  WHERE lower(display_name) IN ('portal scroll', 'scroll of wisdom', 'scroll fragment', 'scroll scrap')
                     OR lower(base_type)    IN ('portal scroll', 'scroll of wisdom', 'scroll fragment', 'scroll scrap')",
                "DELETE FROM backpack_items
                  WHERE lower(display_name) IN ('portal scroll', 'scroll of wisdom', 'scroll fragment', 'scroll scrap')
                     OR lower(base_type)    IN ('portal scroll', 'scroll of wisdom', 'scroll fragment', 'scroll scrap')",
                "DELETE FROM snapshot_baseline_items
                  WHERE lower(name) IN ('portal scroll', 'scroll of wisdom', 'scroll fragment', 'scroll scrap')",
            ] {
                let _ = conn.execute(cleanup_sql, []);
            }
            let _ = conn.execute(&format!("PRAGMA user_version = {CURRENT_DB_SCHEMA_VERSION}"), []);
        }

        // One-time seamless migration: seed `economy_snapshots` from legacy `net_worth_snapshots`
        let econ_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM economy_snapshots", [], |r| r.get(0))
            .unwrap_or(0);
        if econ_count == 0 {
            let mut prev_by_league: std::collections::HashMap<String, (DateTime<Utc>, f64)> =
                std::collections::HashMap::new();
            let legacy_rows: Vec<(String, String, f64, f64, f64, f64, i64)> = conn
                .prepare(
                    "SELECT league, timestamp, total_chaos, divine_chaos, stash_chaos, backpack_chaos, item_count
                     FROM net_worth_snapshots ORDER BY id ASC",
                )
                .and_then(|mut st| {
                    st.query_map([], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()
                })
                .unwrap_or_default();
            if !legacy_rows.is_empty() {
                if let Ok(tx) = conn.transaction() {
                    if let Ok(mut ins) = tx.prepare(
                        "INSERT INTO economy_snapshots
                         (league, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                          stash_chaos, backpack_chaos, item_count, trigger_kind)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'manual')",
                    ) {
                        for (league, ts_s, total_c, div_c, stash_c, bag_c, cnt) in legacy_rows {
                            let ts = DateTime::parse_from_rfc3339(&ts_s)
                                .map(|d| d.with_timezone(&Utc))
                                .unwrap_or_else(|_| Utc::now());
                            let (dur, delta) = match prev_by_league.get(&league) {
                                Some(&(prev_ts, prev_c)) => (
                                    ts.signed_duration_since(prev_ts).num_seconds().max(0),
                                    total_c - prev_c,
                                ),
                                None => (0, 0.0),
                            };
                            let _ = ins.execute(params![
                                league, ts_s, dur, total_c, delta, div_c, stash_c, bag_c, cnt
                            ]);
                            prev_by_league.insert(league, (ts, total_c));
                        }
                    }
                    let _ = tx.commit();
                }
            }
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            archives: Arc::new(Mutex::new(ArchiveConns::new(base_db_path))),
        })
    }


    /// Wipes every persisted account table (`characters`, `stash_tabs`, `stash_items`,
    /// `economy_snapshots`, `snapshot_deltas`, `snapshot_baseline_items`, `tracked_goals`, etc.)
    /// AND removes all companion archive databases (`poe-wealth-7d.db`, `30d`, `180d`)
    /// when disconnecting an authenticated account to reset the app cleanly back to default state.
    pub fn clear_all_data(&self) -> Result<()> {
        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;
            for table in [
                "snapshot_filtered_spikes",
                "snapshot_deltas",
                "economy_snapshots",
                "snapshot_baseline_items",
                "price_spike_guards",
                "run_loot",
                "runs",
                "net_worth_snapshots",
                "backpack_items",
                "stash_items",
                "stash_tabs",
                "characters",
                "poe2_characters",
                "poe2_stash_items",
                "poe2_stash_tabs",
                "poe2_snapshots",
                "tracked_goals",
                "character_gear_events",
                "character_gear_items",
                "character_equipment_cache",
                "character_manual_viscera",
            ] {
                tx.execute(&format!("DELETE FROM {table}"), [])?;
            }
            tx.commit()?;
            let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        }
        self.archives.lock().clear_and_remove_all();
        Ok(())
    }

    pub fn db_stats(&self, league: &str, db_path: Option<&Path>) -> DbMaintenanceStats {
        let conn = self.conn.lock();
        let total_snapshots: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM economy_snapshots WHERE league = ?1",
                params![league],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;
        let archived_snapshots: usize = conn
            .query_row(
                "SELECT COUNT(*) FROM economy_snapshots WHERE league = ?1 AND archive_tier > 0",
                params![league],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize;
        let total_delta_rows: usize = conn
            .query_row("SELECT COUNT(*) FROM snapshot_deltas", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as usize;
        drop(conn);

        let file_plus_wal = |p: &Path| -> u64 {
            let main_sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            let wal_p = PathBuf::from(format!("{}-wal", p.display()));
            let wal_sz = std::fs::metadata(wal_p).map(|m| m.len()).unwrap_or(0);
            main_sz + wal_sz
        };

        let (hot_size_bytes, archive_size_bytes) = match db_path {
            Some(p) => {
                let hot = file_plus_wal(p);
                let arch: u64 = (1..=3u8)
                    .map(|tier| file_plus_wal(&archive_db_path_for_tier(p, tier)))
                    .sum();
                (hot, arch)
            }
            None => (0, 0),
        };

        DbMaintenanceStats {
            db_size_bytes: hot_size_bytes + archive_size_bytes,
            hot_size_bytes,
            archive_size_bytes,
            total_snapshots,
            archived_snapshots,
            total_delta_rows,
            promoted_snapshots: 0,
        }
    }


    /// One-time migration from earlier JSONL history logs into `economy_snapshots` if empty.
    pub fn migrate_legacy_jsonl(&self, league: &str, nw_jsonl: &Path) {
        let existing = self
            .load_economy_snapshots(league, 1)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !existing {
            if let Ok(raw) = std::fs::read_to_string(nw_jsonl) {
                struct LegacySnapRow {
                    ts_s: String,
                    dur: i64,
                    total_c: f64,
                    delta_c: f64,
                    div_c: f64,
                    stash_c: f64,
                    bag_c: f64,
                    cnt: i64,
                }
                let mut parsed_pts: Vec<LegacySnapRow> = Vec::new();
                let mut prev: Option<(DateTime<Utc>, f64)> = None;
                for line in raw.lines() {
                    if let Ok(pt) = serde_json::from_str::<NetWorthPoint>(line) {
                        let (dur, delta) = match prev {
                            Some((pts, pc)) => (
                                pt.timestamp.signed_duration_since(pts).num_seconds().max(0),
                                pt.total_chaos - pc,
                            ),
                            None => (0, 0.0),
                        };
                        parsed_pts.push(LegacySnapRow {
                            ts_s: pt.timestamp.to_rfc3339(),
                            dur,
                            total_c: pt.total_chaos,
                            delta_c: delta,
                            div_c: pt.divine_chaos,
                            stash_c: pt.stash_chaos,
                            bag_c: pt.backpack_chaos,
                            cnt: pt.item_count as i64,
                        });
                        prev = Some((pt.timestamp, pt.total_chaos));
                    }
                }
                if !parsed_pts.is_empty() {
                    let mut conn = self.conn.lock();
                    if let Ok(tx) = conn.transaction() {
                        if let Ok(mut ins) = tx.prepare(
                            "INSERT INTO economy_snapshots
                             (league, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                              stash_chaos, backpack_chaos, item_count, trigger_kind)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'manual')",
                        ) {
                            for row in parsed_pts {
                                let _ = ins.execute(params![
                                    league,
                                    row.ts_s,
                                    row.dur,
                                    row.total_c,
                                    row.delta_c,
                                    row.div_c,
                                    row.stash_c,
                                    row.bag_c,
                                    row.cnt
                                ]);
                            }
                        }
                        let _ = tx.commit();
                    };
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use poe_core::models::goal::GoalHistoryPoint;

    #[test]
    fn persists_tabs_items_snapshots_and_runs_atomically() {
        let db = WealthDb::open_in_memory().expect("open memory db");
        let tabs = vec![
            StashTabMeta {
                id: "tab0".into(),
                name: "Currency".into(),
                index: 0,
                tab_type: "CurrencyStash".into(),
                colour: Some(TabColour {
                    r: 200,
                    g: 150,
                    b: 80,
                }),
                hidden: false,
            },
            StashTabMeta {
                id: "tab1".into(),
                name: "Delve".into(),
                index: 1,
                tab_type: "DelveStash".into(),
                colour: None,
                hidden: false,
            },
        ];
        db.replace_stash_tabs("Covens", &tabs).unwrap();
        assert_eq!(db.load_stash_tabs("Covens").unwrap().len(), 2);

        let item = NormalizedItem {
            id: "u1".into(),
            display_name: "Divine Orb".into(),
            base_type: "Divine Orb".into(),
            stack_size: 18,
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
            inventory_id: String::new(),
            source_tab: "Currency".into(),
            tab_id: "tab0".into(),
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
        };
        db.upsert_tab_items("Covens", "tab0", &[item]).unwrap();
        let loaded = db.load_stash_items_for_tabs("Covens", None).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].display_name, "Divine Orb");
        assert_eq!(loaded[0].stack_size, 18);
        assert!(db.last_stash_sync_time("Covens").is_some());

        let now = Utc::now();
        let snap1 = EconomySnapshot {
            id: 0,
            timestamp: now - chrono::Duration::minutes(10),
            duration_secs: 600,
            total_chaos: 15766.0,
            delta_chaos: 15766.0,
            divine_chaos: 190.0,
            stash_chaos: 15766.0,
            backpack_chaos: 0.0,
            item_count: 18,
            trigger_kind: "auto".into(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 2,
            price_count: 1,
            deltas: vec![
                SnapshotItemDelta {
                    name: "Uzaza's Valley".into(),
                    category: "Unique".into(),
                    quantity: 1,
                    unit_chaos: 15770.0,
                    total_chaos: 15770.0,
                    icon: "https://web.poecdn.com/gen/image/test/Uzaza.png".into(),
                },
                SnapshotItemDelta {
                    name: "Vaal Orb".into(),
                    category: "Currency".into(),
                    quantity: -2,
                    unit_chaos: 2.0,
                    total_chaos: -4.0,
                    icon: String::new(),
                },
            ],
            price_deltas: vec![SnapshotPriceDelta {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                quantity: 18,
                prev_unit_chaos: 192.0,
                curr_unit_chaos: 190.0,
                total_chaos: -36.0,
                icon: String::new(),
            }],
            gear_events: Vec::new(),
        };
        let sid = db.insert_economy_snapshot("Covens", &snap1).unwrap();
        let loaded_snaps = db.load_economy_snapshots("Covens", 50).unwrap();
        assert_eq!(loaded_snaps.len(), 1);
        assert_eq!(loaded_snaps[0].id, sid);
        assert_eq!(loaded_snaps[0].deltas[0].name, "Uzaza's Valley");
        assert_eq!(loaded_snaps[0].deltas[1].quantity, -2);
        assert_eq!(loaded_snaps[0].price_deltas.len(), 1);
        assert_eq!(loaded_snaps[0].price_deltas[0].name, "Divine Orb");
        assert!((loaded_snaps[0].price_deltas[0].prev_unit_chaos - 192.0).abs() < 0.01);
        assert!((loaded_snaps[0].price_deltas[0].total_chaos - (-36.0)).abs() < 0.01);

        // Rolling baseline replacement never grows unboundedly
        let mut baseline = std::collections::HashMap::new();
        baseline.insert(
            "divine orb|Currency".into(),
            BaselineStack {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                quantity: 18,
                unit_chaos: 190.0,
                icon: String::new(),
            },
        );
        db.replace_snapshot_baseline("Covens", &baseline).unwrap();
        let loaded_base = db.load_snapshot_baseline("Covens").unwrap();
        assert_eq!(loaded_base.len(), 1);
        assert_eq!(loaded_base["divine orb|Currency"].quantity, 18);

        db.delete_economy_snapshot(sid).unwrap();
        assert!(db.load_economy_snapshots("Covens", 50).unwrap().is_empty());

        // Verify deleting a middle snapshot immediately re-links consecutive deltas & durations
        let s1 = db
            .insert_economy_snapshot(
                "RelinkTest",
                &EconomySnapshot {
                    id: 0,
                    timestamp: now - chrono::Duration::minutes(30),
                    duration_secs: 0,
                    total_chaos: 1000.0,
                    delta_chaos: 0.0,
                    divine_chaos: 190.0,
                    stash_chaos: 1000.0,
                    backpack_chaos: 0.0,
                    item_count: 5,
                    trigger_kind: "manual".into(),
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
            )
            .unwrap();
        let s2 = db
            .insert_economy_snapshot(
                "RelinkTest",
                &EconomySnapshot {
                    id: 0,
                    timestamp: now - chrono::Duration::minutes(20),
                    duration_secs: 600,
                    total_chaos: 1500.0,
                    delta_chaos: 500.0,
                    divine_chaos: 190.0,
                    stash_chaos: 1500.0,
                    backpack_chaos: 0.0,
                    item_count: 6,
                    trigger_kind: "auto".into(),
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
            )
            .unwrap();
        let s3 = db
            .insert_economy_snapshot(
                "RelinkTest",
                &EconomySnapshot {
                    id: 0,
                    timestamp: now - chrono::Duration::minutes(10),
                    duration_secs: 600,
                    total_chaos: 1800.0,
                    delta_chaos: 300.0,
                    divine_chaos: 190.0,
                    stash_chaos: 1800.0,
                    backpack_chaos: 0.0,
                    item_count: 7,
                    trigger_kind: "auto".into(),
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
            )
            .unwrap();
        db.delete_economy_snapshot(s2).unwrap();
        let relinked = db.load_economy_snapshots("RelinkTest", 50).unwrap();
        assert_eq!(relinked.len(), 2);
        assert_eq!(relinked[0].id, s1);
        assert_eq!(relinked[0].duration_secs, 0);
        assert!((relinked[0].delta_chaos - 0.0).abs() < 0.01);
        assert_eq!(relinked[1].id, s3);
        assert_eq!(relinked[1].duration_secs, 1200);
        assert!((relinked[1].delta_chaos - 800.0).abs() < 0.01);

        // Verify lossless 4-tier age-based archival (Hot <7d -> Warm 7-30d -> Cold 30-180d -> Deep >=180d)
        // preserves 100% of historical snapshots & item/price deltas with progressive DEFLATE compression!
        let make_snap = |ts: DateTime<Utc>, val: f64| EconomySnapshot {
            id: 0,
            timestamp: ts,
            duration_secs: 600,
            total_chaos: val,
            delta_chaos: 10.0,
            divine_chaos: 190.0,
            stash_chaos: val,
            backpack_chaos: 0.0,
            item_count: 10,
            trigger_kind: "auto".into(),
            build_character: String::new(),
            build_chaos: 0.0,
            build_delta_chaos: 0.0,
            gear_chaos: 0.0,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 1,
            price_count: 1,
            deltas: vec![SnapshotItemDelta {
                name: "Chaos Orb".into(),
                category: "Currency".into(),
                quantity: 10,
                unit_chaos: 1.0,
                total_chaos: 10.0,
                icon: "https://web.poecdn.com/gen/image/2DItems/Currency/CurrencyRerollRare.png"
                    .into(),
            }],
            price_deltas: vec![SnapshotPriceDelta {
                name: "Divine Orb".into(),
                category: "Currency".into(),
                quantity: 5,
                prev_unit_chaos: 188.0,
                curr_unit_chaos: 190.0,
                total_chaos: 10.0,
                icon: "https://web.poecdn.com/gen/image/2DItems/Currency/CurrencyModValues.png"
                    .into(),
            }],
            gear_events: Vec::new(),
        };
        // 3 recent (<7d) -> Tier 0 Hot (deltas kept live in poe-wealth.db)
        for m in [30, 20, 10] {
            db.insert_economy_snapshot(
                "RetentionTest",
                &make_snap(now - chrono::Duration::minutes(m), 100.0),
            )
            .unwrap();
        }
        // 3 snapshots 4 days ago -> Tier 0 Hot (<7d, zero downsampling — all 3 kept!)
        let h_base = now - chrono::Duration::days(4);
        for m in [5, 25, 45] {
            db.insert_economy_snapshot(
                "RetentionTest",
                &make_snap(h_base + chrono::Duration::minutes(m), 200.0),
            )
            .unwrap();
        }
        // 2 snapshots 20 days ago -> Tier 1 Warm (`7-30d`)
        let d20 = now - chrono::Duration::days(20);
        for h in [3, 15] {
            db.insert_economy_snapshot(
                "RetentionTest",
                &make_snap(d20 + chrono::Duration::hours(h), 300.0),
            )
            .unwrap();
        }
        // 1 snapshot 60 days ago -> Tier 2 Cold (`30-180d`)
        db.insert_economy_snapshot(
            "RetentionTest",
            &make_snap(now - chrono::Duration::days(60), 400.0),
        )
        .unwrap();
        // 1 snapshot 200 days ago -> Tier 3 Deep (`>=180d`)
        db.insert_economy_snapshot(
            "RetentionTest",
            &make_snap(now - chrono::Duration::days(200), 50.0),
        )
        .unwrap();

        let stats = db
            .maintain_snapshots("RetentionTest", now, None, false)
            .unwrap();
        assert_eq!(
            stats.total_snapshots, 10,
            "Zero historical snapshots may ever be deleted"
        );
        assert_eq!(
            stats.archived_snapshots, 4,
            "20d (2) + 60d (1) + 200d (1) must archive cleanly"
        );
        assert_eq!(stats.promoted_snapshots, 4);

        let kept = db.load_economy_snapshots("RetentionTest", 50).unwrap();
        assert_eq!(kept.len(), 10);
        assert_eq!(kept[0].archive_tier, 3);
        assert!(
            kept[0].deltas.is_empty(),
            "Archived snapshots must not bloat startup RAM with raw deltas"
        );
        assert_eq!(kept[0].flow_count, 1);
        assert_eq!(kept[0].price_count, 1);
        assert_eq!(kept[1].archive_tier, 2);
        assert_eq!(kept[2].archive_tier, 1);
        assert_eq!(kept[3].archive_tier, 1);
        assert_eq!(kept[9].archive_tier, 0);
        assert_eq!(kept[9].deltas.len(), 1);

        let restored = db
            .load_archived_snapshot_payloads(&[
                (kept[0].id, kept[0].archive_tier),
                (kept[1].id, kept[1].archive_tier),
                (kept[2].id, kept[2].archive_tier),
            ])
            .unwrap();
        assert_eq!(restored.len(), 3);
        for (_, payload) in &restored {
            assert_eq!(payload.deltas.len(), 1);
            assert_eq!(payload.deltas[0].name, "Chaos Orb");
            assert_eq!(
                payload.deltas[0].icon,
                "https://web.poecdn.com/gen/image/2DItems/Currency/CurrencyRerollRare.png"
            );
            assert_eq!(payload.price_deltas.len(), 1);
            assert_eq!(payload.price_deltas[0].name, "Divine Orb");
            assert!((payload.price_deltas[0].prev_unit_chaos - 188.0).abs() < 0.01);
        }

        // Tracked goals round-trip
        let g1 = db
            .upsert_tracked_goal("Covens", "Mageblood", "4 Flasks", "UniqueAccessory")
            .unwrap();
        let g2 = db
            .upsert_tracked_goal("Covens", "Mirror of Kalandra", "", "Currency")
            .unwrap();
        assert_ne!(g1, g2);
        db.update_goal_details(
            g1,
            &GoalDetailsPayload {
                icon: "https://web.poecdn.com/gen/image/test/Mageblood.png".into(),
                base_type: "Heavy Belt".into(),
                level_required: Some(44),
                item_class: 3,
                properties: vec!["Belts".into()],
                enchant_mods: Vec::new(),
                implicit_mods: vec!["+(25-35) to Strength".into()],
                explicit_mods: vec![
                    "+(30-50) to Dexterity".into(),
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"
                        .into(),
                ],
                mutated_mods: Vec::new(),
                sec_descr: String::new(),
                corrupted: false,
                flavour_text: "Rivers of power course through your veins.".into(),
                description: String::new(),
                tooltip_rev: GOAL_TOOLTIP_REV,
                listing_count: 142,
                last_unit_chaos: 55000.0,
                history: vec![GoalHistoryPoint {
                    timestamp: now,
                    chaos_value: 55000.0,
                    listing_count: 142,
                }],
            },
        )
        .unwrap();
        db.set_goal_notify(g1, true).unwrap();
        db.set_goal_qty(g2, 2).unwrap();
        db.set_active_goal("Covens", g2).unwrap();

        let loaded_goals = db.load_goals("Covens").unwrap();
        assert_eq!(loaded_goals.len(), 2);
        assert_eq!(loaded_goals[0].id, g2);
        assert!(loaded_goals[0].is_active_goal);
        assert_eq!(loaded_goals[0].target_qty, 2);
        assert_eq!(loaded_goals[1].base_type, "Heavy Belt");
        assert_eq!(loaded_goals[1].properties, vec!["Belts"]);
        assert!(loaded_goals[1].notify_on_reach);
        assert!((loaded_goals[1].last_unit_chaos - 55000.0).abs() < 0.01);
        assert_eq!(loaded_goals[1].explicit_mods.len(), 2);
        assert_eq!(loaded_goals[1].history.len(), 1);

        db.delete_goal(g2).unwrap();
        assert_eq!(db.load_goals("Covens").unwrap().len(), 1);

        // Updating a goal's variant resets cached listing/price cleanly and avoids UNIQUE conflicts
        let mb1 = db
            .upsert_tracked_goal("poe2:Standard", "Mageblood", "", "UniqueAccessory")
            .unwrap();
        let mb2 = db
            .upsert_tracked_goal(
                "poe2:Standard",
                "Mageblood",
                "2x Quicksilver",
                "UniqueAccessory",
            )
            .unwrap();
        assert_ne!(mb1, mb2);
        // Updating mb1 to a fresh variant succeeds in place
        let updated_id = db.set_goal_variant(mb1, "2x Silver, Gold").unwrap();
        assert_eq!(updated_id, mb1);
        // Updating mb1 to mb2's already-tracked variant returns mb2 cleanly without failing
        let existing_id = db.set_goal_variant(mb1, "2x Quicksilver").unwrap();
        assert_eq!(existing_id, mb2);
        let p2_goals = db.load_goals("poe2:Standard").unwrap();
        assert_eq!(p2_goals.len(), 2);
        assert!(p2_goals
            .iter()
            .any(|g| g.id == mb1 && g.variant == "2x Silver, Gold"));

        // Full account disconnect reset clears all persisted tables cleanly
        db.clear_all_data().unwrap();
        assert!(db.load_characters().unwrap().is_empty());
        assert!(db.load_stash_tabs("Covens").unwrap().is_empty());
        assert!(db
            .load_stash_items_for_tabs("Covens", None)
            .unwrap()
            .is_empty());
        assert!(db.load_economy_snapshots("Covens", 100).unwrap().is_empty());
        assert!(db.load_goals("Covens").unwrap().is_empty());
    }

    #[test]
    fn character_gear_ledger_detects_new_item_ids_and_persists_paid_costs() {
        use poe_core::models::poe_item::CharacterItem;

        let db = WealthDb::open_in_memory().expect("open memory db");
        let mk = |id: &str, slot: &str, name: &str, base: &str, frame: u8| CharacterItem {
            id: id.into(),
            name: name.into(),
            type_line: base.into(),
            base_type: base.into(),
            frame_type: frame,
            ilvl: 85,
            w: 1,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: slot.into(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
            socketed_items: Vec::new(),
        };

        // 1. First sync seeds baseline with ZERO upgrade prompts
        let snap1 = CharacterGearSnapshot {
            character_name: "ExileOne".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 98,
            fetched_at: Utc::now(),
            equipped: vec![
                mk("amu_old", "Amulet", "Ashes of the Stars", "Onyx Amulet", 3),
                mk("ring_a", "Ring", "Storm Band", "Moonstone Ring", 2),
                mk("ring_b", "Ring2", "Kalandra's Touch", "Ring", 3),
            ],
            passive_jewels: Vec::new(),
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };
        let (costs1, pend1, q1) = db
            .sync_character_gear_ledger("Covens", "ExileOne", &snap1, 190.0)
            .unwrap();
        assert_eq!(costs1.len(), 3);
        assert!(
            pend1.is_empty(),
            "First sync must seed baseline with 0 prompts"
        );
        assert_eq!(q1, 0, "First sync must seed baseline with 0 upgrade events");

        // 2. Swapping existing rings between Ring <-> Ring2 must NOT prompt or emit events
        let mut snap2 = snap1.clone();
        snap2.equipped[1].inventory_id = "Ring2".into();
        snap2.equipped[2].inventory_id = "Ring".into();
        let (_, pend2, q2) = db
            .sync_character_gear_ledger("Covens", "ExileOne", &snap2, 190.0)
            .unwrap();
        assert!(
            pend2.is_empty(),
            "Moving existing item IDs between slots must not prompt"
        );
        assert_eq!(q2, 0);

        // 3. Replacing `Ashes of the Stars` (`amu_old`) with a newly bought `Ashes of the Stars` (`amu_new`)
        //    must detect the brand-new item ID, identify the replaced item, AND queue a gear event!
        let mut snap3 = snap2.clone();
        snap3.equipped[0] = mk("amu_new", "Amulet", "Ashes of the Stars", "Onyx Amulet", 3);
        let (_, pend3, q3) = db
            .sync_character_gear_ledger("Covens", "ExileOne", &snap3, 190.0)
            .unwrap();
        assert_eq!(pend3.len(), 1);
        assert_eq!(pend3[0].item_id, "amu_new");
        assert_eq!(pend3[0].name, "Ashes of the Stars");
        assert_eq!(
            pend3[0].replaced_name.as_deref(),
            Some("Ashes of the Stars")
        );
        assert_eq!(
            q3, 1,
            "Upgrading Ashes must queue 1 upgrade event for the next global snapshot"
        );
        assert_eq!(db.count_queued_character_gear_events("Covens"), 1);

        // 3b. First time gems appear on an existing gear-only character: MUST seed gems silently!
        let mut snap_gems = snap3.clone();
        let mut chest = mk("chest1", "BodyArmour", "Viper Shell", "Necrotic Armour", 2);
        let mut gem_old = mk("gem_old", "", "Cold Snap of Power", "Cold Snap of Power", 4);
        gem_old.gem_level = Some(20);
        gem_old.gem_quality = Some(20);
        chest.socketed_items.push(gem_old);
        snap_gems.equipped.push(chest);
        let (_, pend_g1, _) = db
            .sync_character_gear_ledger("Covens", "ExileOne", &snap_gems, 190.0)
            .unwrap();
        assert!(
            !pend_g1.iter().any(|p| p.item_kind == "gem"),
            "First gem sync on existing character must seed gems silently without false prompts"
        );

        // 3c. Upgrading that gem (`gem_old` -> `gem_new` 21/20) MUST detect gem upgrade & queue event!
        let mut snap_gems2 = snap_gems.clone();
        let mut gem_new = mk("gem_new", "", "Cold Snap of Power", "Cold Snap of Power", 4);
        gem_new.gem_level = Some(21);
        gem_new.gem_quality = Some(20);
        gem_new.corrupted = true;
        snap_gems2.equipped.last_mut().unwrap().socketed_items[0] = gem_new;
        let (_, pend_g2, q_gem) = db
            .sync_character_gear_ledger("Covens", "ExileOne", &snap_gems2, 190.0)
            .unwrap();
        assert_eq!(q_gem, 1);
        assert!(pend_g2
            .iter()
            .any(|p| p.item_id == "gem_new" && p.item_kind == "gem"));

        // 4. Persisting user-entered cost (`18 div` = 3420c) clears the prompt, survives reloads,
        //    and retroactively updates the queued upgrade event!
        db.set_character_gear_cost(
            "Covens",
            "ExileOne",
            "amu_new",
            Some(18.0),
            "divine",
            Some(3420.0),
        )
        .unwrap();
        db.set_character_gear_cost("Covens", "ExileOne", "chest1", None, "self_found", None)
            .unwrap();
        db.set_character_gear_cost(
            "Covens",
            "ExileOne",
            "gem_new",
            Some(6.0),
            "divine",
            Some(1140.0),
        )
        .unwrap();
        let (costs4, pend4) = db.load_character_gear_costs("Covens", "ExileOne").unwrap();
        assert!(
            pend4.is_empty(),
            "Recording paid costs must clear pending prompts"
        );
        assert_eq!(costs4["amu_new"].paid_amount, Some(18.0));
        assert_eq!(costs4["amu_new"].paid_currency.as_deref(), Some("divine"));
        assert_eq!(costs4["amu_new"].paid_chaos, Some(3420.0));

        // 5. Persisting manual Trade price checks survives reloads, never gets wiped by a 0-listing check,
        //    retroactively updates event est, and feeds `compute_character_build_breakdown`!
        db.save_character_gear_trade_estimate(
            "Covens",
            "ExileOne",
            "amu_new",
            Some(3800.0),
            12,
            Some("https://www.pathofexile.com/trade/search/Covens/abc123"),
            "12 listed",
        )
        .unwrap();
        db.update_character_gear_ninja_baselines(
            "Covens",
            "ExileOne",
            &[
                ("ring_b".to_string(), Some(12000.0)),
                ("gem_new".to_string(), Some(1200.0)),
            ],
        )
        .unwrap();
        // Subsequent overly-strict check returning 0 listings preserves saved 3800.0!
        db.save_character_gear_trade_estimate(
            "Covens",
            "ExileOne",
            "amu_new",
            None,
            0,
            Some("https://www.pathofexile.com/trade/search/Covens/strict0"),
            "0 live Trade listings",
        )
        .unwrap();
        let (costs5, _) = db.load_character_gear_costs("Covens", "ExileOne").unwrap();
        assert_eq!(costs5["amu_new"].trade_chaos, Some(3800.0));
        assert_eq!(costs5["amu_new"].trade_listing_count, 12);
        let bd = db.compute_character_build_breakdown("Covens", "ExileOne");
        assert!((bd.gear_chaos - 15800.0).abs() < 0.01);
        assert!((bd.gems_chaos - 1200.0).abs() < 0.01);
        assert!((bd.total_chaos() - 17000.0).abs() < 0.01);

        // 5b. Recording a global economy snapshot atomically binds all queued gear/gem upgrade events!
        let snap_id = db
            .insert_economy_snapshot(
                "Covens",
                &EconomySnapshot {
                    id: 0,
                    timestamp: Utc::now(),
                    duration_secs: 600,
                    total_chaos: 50000.0,
                    delta_chaos: -3420.0,
                    divine_chaos: 190.0,
                    stash_chaos: 50000.0,
                    backpack_chaos: 0.0,
                    item_count: 100,
                    trigger_kind: "auto".into(),
                    build_character: String::new(),
                    build_chaos: bd.total_chaos(),
                    build_delta_chaos: 3800.0,
                    gear_chaos: bd.gear_chaos,
                    gems_chaos: bd.gems_chaos,
                    archive_tier: 0,
                    flow_count: 0,
                    price_count: 0,
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
                    gear_events: Vec::new(),
                },
            )
            .unwrap();
        assert_eq!(
            db.count_queued_character_gear_events("Covens"),
            0,
            "Global snapshot must bind all queued events"
        );
        let snaps = db.load_economy_snapshots("Covens", 10).unwrap();
        assert_eq!(snaps.len(), 1);
        assert!((snaps[0].build_chaos - 17000.0).abs() < 0.01);
        assert!(snaps[0].gear_events.len() >= 2);
        let ashes_ev = snaps[0]
            .gear_events
            .iter()
            .find(|e| e.new_item_id == "amu_new")
            .expect("Ashes upgrade event bound to snapshot");
        assert_eq!(ashes_ev.paid_chaos, Some(3420.0));
        assert!((ashes_ev.new_est_chaos - 3800.0).abs() < 0.01);
        // Deleting snapshot preserves permanent upgrade events in `All History` (`ON DELETE SET NULL`)
        // AND does NOT re-queue them (`queued = 0`) onto future unrelated snapshots!
        db.delete_economy_snapshot(snap_id).unwrap();
        assert_eq!(db.count_queued_character_gear_events("Covens"), 0);
        let hist = db.load_all_character_gear_events("Covens", 50).unwrap();
        assert!(hist
            .iter()
            .any(|e| e.new_item_id == "amu_new" && e.snapshot_id.is_none()));
        assert!(hist
            .iter()
            .any(|e| e.new_item_id == "gem_new" && e.item_kind == "gem"));

        let snap_id_2 = db
            .insert_economy_snapshot(
                "Covens",
                &EconomySnapshot {
                    id: 0,
                    timestamp: Utc::now() + chrono::Duration::minutes(5),
                    duration_secs: 300,
                    total_chaos: 51000.0,
                    delta_chaos: 1000.0,
                    divine_chaos: 190.0,
                    stash_chaos: 51000.0,
                    backpack_chaos: 0.0,
                    item_count: 100,
                    trigger_kind: "manual".into(),
                    build_character: String::new(),
                    build_chaos: bd.total_chaos(),
                    build_delta_chaos: 0.0,
                    gear_chaos: bd.gear_chaos,
                    gems_chaos: bd.gems_chaos,
                    archive_tier: 0,
                    flow_count: 0,
                    price_count: 0,
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
                    gear_events: Vec::new(),
                },
            )
            .unwrap();
        let snaps_after = db.load_economy_snapshots("Covens", 10).unwrap();
        assert_eq!(snaps_after.len(), 1);
        assert_eq!(snaps_after[0].id, snap_id_2);
        assert!(
            snaps_after[0].gear_events.is_empty(),
            "Deleted snapshot's old gear upgrades must never be hijacked by a later snapshot!"
        );

        // 6. Persisting user-selected query checkboxes & exact-roll flags survives reloads
        let prefs = GearQueryPrefs {
            include_non_corrupted: false,
            match_base_type: true,
            mods: vec![GearModPref {
                id: "amu_new:m0".into(),
                selected: true,
                exact_roll: true,
            }],
        };
        db.save_character_gear_query_prefs("Covens", "ExileOne", "amu_new", &prefs)
            .unwrap();
        let (costs6, _) = db.load_character_gear_costs("Covens", "ExileOne").unwrap();
        let saved_p = costs6["amu_new"]
            .query_prefs
            .as_ref()
            .expect("query_prefs persisted");
        assert!(!saved_p.include_non_corrupted);
        assert!(saved_p.match_base_type);
        assert_eq!(saved_p.mods.len(), 1);
        assert!(saved_p.mods[0].selected && saved_p.mods[0].exact_roll);
    }

    #[test]
    fn upgrades_v123_database_without_queued_column_cleanly() {
        let conn = Connection::open_in_memory().unwrap();
        // Simulate pre-v1.2.4 `character_gear_events` schema (no `queued` column yet)
        conn.execute_batch(
            "
            CREATE TABLE economy_snapshots (
                id                INTEGER PRIMARY KEY AUTOINCREMENT,
                league            TEXT NOT NULL,
                timestamp         TEXT NOT NULL,
                duration_secs     INTEGER NOT NULL DEFAULT 0,
                total_chaos       REAL NOT NULL,
                delta_chaos       REAL NOT NULL DEFAULT 0.0,
                divine_chaos      REAL NOT NULL,
                stash_chaos       REAL NOT NULL,
                backpack_chaos    REAL NOT NULL,
                item_count        INTEGER NOT NULL,
                trigger_kind      TEXT NOT NULL DEFAULT 'manual'
            );
            INSERT INTO economy_snapshots (id, league, timestamp, total_chaos, divine_chaos, stash_chaos, backpack_chaos, item_count)
            VALUES (1, 'Mirage', '2026-12-06T12:00:00Z', 1000.0, 190.0, 1000.0, 0.0, 10);

            CREATE TABLE character_gear_events (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                league          TEXT NOT NULL,
                character_name  TEXT NOT NULL,
                timestamp       TEXT NOT NULL,
                event_kind      TEXT NOT NULL,
                item_kind       TEXT NOT NULL DEFAULT 'gear',
                slot_id         TEXT NOT NULL,
                new_item_id     TEXT NOT NULL DEFAULT '',
                new_name        TEXT NOT NULL DEFAULT '',
                new_base_type   TEXT NOT NULL DEFAULT '',
                new_frame_type  INTEGER NOT NULL DEFAULT 0,
                new_icon        TEXT NOT NULL DEFAULT '',
                old_item_id     TEXT NOT NULL DEFAULT '',
                old_name        TEXT NOT NULL DEFAULT '',
                old_est_chaos   REAL NOT NULL DEFAULT 0.0,
                new_est_chaos   REAL NOT NULL DEFAULT 0.0,
                paid_chaos      REAL,
                paid_currency   TEXT,
                divine_chaos    REAL NOT NULL DEFAULT 190.0,
                snapshot_id     INTEGER REFERENCES economy_snapshots(id) ON DELETE SET NULL
            );
            INSERT INTO character_gear_events (league, character_name, timestamp, event_kind, slot_id, new_item_id, new_name, snapshot_id)
            VALUES ('Mirage', 'Exile', '2026-12-06T12:00:00Z', 'equipped', 'Amulet', 'amu1', 'Ashes', 1);
            INSERT INTO character_gear_events (league, character_name, timestamp, event_kind, slot_id, new_item_id, new_name, snapshot_id)
            VALUES ('Mirage', 'Exile', '2026-12-06T12:05:00Z', 'equipped', 'Belt', 'belt1', 'Mageblood', NULL);
            ",
        )
        .unwrap();

        let db = WealthDb::init_conn_with_path(conn, None)
            .expect("v1.2.3 schema should upgrade cleanly to v1.2.4");
        assert_eq!(db.count_queued_character_gear_events("Mirage"), 1);
        let idx_exists: i64 = db
            .conn
            .lock()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_char_gear_events_queued'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(idx_exists, 1);
    }

    #[test]
    fn multi_tier_on_disk_archive_files_promote_compress_and_bound_lru_cleanly() {
        let tmp_dir =
            std::env::temp_dir().join(format!("poe-wealth-archive-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let main_path = tmp_dir.join("poe-wealth.db");
        let p_7d = archive_db_path_for_tier(&main_path, 1);
        let p_30d = archive_db_path_for_tier(&main_path, 2);
        let p_180d = archive_db_path_for_tier(&main_path, 3);

        let t0 = Utc::now();
        let db = WealthDb::open(&main_path).unwrap();

        // Build a realistic 60-item delta + 60-price-delta snapshot payload
        let mut rich_deltas = Vec::new();
        let mut rich_prices = Vec::new();
        for i in 0..60 {
            rich_deltas.push(SnapshotItemDelta {
                name: format!("Containment Scarab of #{i}"),
                category: "Scarab".into(),
                quantity: i + 1,
                unit_chaos: 42.5,
                total_chaos: ((i + 1) as f64) * 42.5,
                icon: format!(
                    "https://web.poecdn.com/gen/image/2DItems/Currency/Scarabs/Scarab{i}.png"
                ),
            });
            rich_prices.push(SnapshotPriceDelta {
                name: format!("Awakened Gem #{i}"),
                category: "Skill Gem".into(),
                quantity: 1,
                prev_unit_chaos: 1200.0,
                curr_unit_chaos: 1350.0,
                total_chaos: 150.0,
                icon: format!("https://web.poecdn.com/gen/image/2DItems/Gems/Support/Gem{i}.png"),
            });
        }
        let (b1, raw_len) = encode_archived_payload(&rich_deltas, &rich_prices, 1).unwrap();
        let (b2, _) = encode_archived_payload(&rich_deltas, &rich_prices, 2).unwrap();
        let (b3, _) = encode_archived_payload(&rich_deltas, &rich_prices, 3).unwrap();
        assert!(
            b1.len() < raw_len / 2,
            "Tier 1 DEFLATE must shrink binary frame significantly ({} vs {})",
            b1.len(),
            raw_len
        );
        assert!(b3.len() <= b2.len() && b2.len() <= b1.len(), "Higher archive tiers must achieve progressively tighter or equal compression ({} >= {} >= {})", b1.len(), b2.len(), b3.len());

        let sid = db
            .insert_economy_snapshot(
                "Mirage",
                &EconomySnapshot {
                    id: 0,
                    timestamp: t0,
                    duration_secs: 600,
                    total_chaos: 25000.0,
                    delta_chaos: 1800.0,
                    divine_chaos: 190.0,
                    stash_chaos: 25000.0,
                    backpack_chaos: 0.0,
                    item_count: 120,
                    trigger_kind: "auto".into(),
                    archive_tier: 0,
                    flow_count: 60,
                    price_count: 60,
                    deltas: rich_deltas,
                    price_deltas: rich_prices,
                    build_character: String::new(),
                    build_chaos: 0.0,
                    build_delta_chaos: 0.0,
                    gear_chaos: 0.0,
                    gems_chaos: 0.0,
                    gear_events: Vec::new(),
                },
            )
            .unwrap();

        // While <7d old, ZERO archive files exist on disk!
        db.maintain_snapshots(
            "Mirage",
            t0 + chrono::Duration::days(2),
            Some(&main_path),
            false,
        )
        .unwrap();
        assert!(!p_7d.exists() && !p_30d.exists() && !p_180d.exists());

        // At +10 days -> promotes `0 -> 1` into `poe-wealth-7d.db`
        db.maintain_snapshots(
            "Mirage",
            t0 + chrono::Duration::days(10),
            Some(&main_path),
            false,
        )
        .unwrap();
        assert!(p_7d.exists() && !p_30d.exists() && !p_180d.exists());

        // At +45 days -> promotes `1 -> 2` into `poe-wealth-30d.db`
        db.maintain_snapshots(
            "Mirage",
            t0 + chrono::Duration::days(45),
            Some(&main_path),
            false,
        )
        .unwrap();
        assert!(p_30d.exists() && !p_180d.exists());

        // At +210 days -> promotes `2 -> 3` into `poe-wealth-180d.db`
        let st_final = db
            .maintain_snapshots(
                "Mirage",
                t0 + chrono::Duration::days(210),
                Some(&main_path),
                true,
            )
            .unwrap();
        assert!(p_180d.exists());
        assert!(st_final.hot_size_bytes > 0 && st_final.archive_size_bytes > 0);
        assert_eq!(st_final.archived_snapshots, 1);

        // Reopen fresh from disk to prove persistence across process restarts
        drop(db);
        let db2 = WealthDb::open(&main_path).unwrap();
        let headers = db2.load_economy_snapshots("Mirage", 100).unwrap();
        assert_eq!(headers.len(), 1);
        assert_eq!(headers[0].archive_tier, 3);
        assert_eq!(headers[0].effective_flow_count(), 60);
        assert_eq!(headers[0].effective_price_count(), 60);

        let payloads = db2.load_archived_snapshot_payloads(&[(sid, 3)]).unwrap();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0].1.deltas.len(), 60);
        assert_eq!(payloads[0].1.price_deltas.len(), 60);
        assert_eq!(
            payloads[0].1.deltas[0].icon,
            "https://web.poecdn.com/gen/image/2DItems/Currency/Scarabs/Scarab59.png"
        );
        assert_eq!(
            payloads[0].1.deltas[59].icon,
            "https://web.poecdn.com/gen/image/2DItems/Currency/Scarabs/Scarab0.png"
        );

        // Disconnect / clear_all_data removes companion archive files cleanly
        db2.clear_all_data().unwrap();
        assert!(!p_7d.exists() && !p_30d.exists() && !p_180d.exists());
        let _ = std::fs::remove_dir_all(&tmp_dir);

        // Verify 32-slot LRU hard memory bound across 3,000 simulated historical snapshot visits
        let mut lru = poe_core::models::snapshot::SnapshotArchiveLru::default();
        for id in 1..=3_000_i64 {
            lru.insert(id, Arc::new(ArchivedSnapshotPayload::default()));
            assert!(lru.len() <= poe_core::models::snapshot::MAX_ARCHIVED_SNAPSHOT_CACHE);
        }
        assert_eq!(lru.len(), 32);
        assert!(!lru.contains(1) && !lru.contains(2_968));
        assert!(lru.contains(2_969) && lru.contains(3_000));
    }

    #[test]
    fn revert_historical_price_spike_scrubs_closed_and_open_excursions_and_conserves_deltas() {
        let db = WealthDb::open_in_memory().unwrap();
        let t0 = Utc::now() - chrono::Duration::hours(10);
        let mk_snap = |mins: i64,
                       total: f64,
                       delta: f64,
                       price_deltas: Vec<SnapshotPriceDelta>|
         -> EconomySnapshot {
            EconomySnapshot {
                id: 0,
                timestamp: t0 + chrono::Duration::minutes(mins),
                duration_secs: if mins == 0 { 0 } else { 1800 },
                total_chaos: total,
                delta_chaos: delta,
                divine_chaos: 200.0,
                stash_chaos: total,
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
                price_count: price_deltas.len(),
                deltas: Vec::new(),
                price_deltas,
                gear_events: Vec::new(),
            }
        };

        // 1. Clean baseline (#1: 90,230c)
        let _s1 = db
            .insert_economy_snapshot("Covens", &mk_snap(0, 90_230.0, 0.0, vec![]))
            .unwrap();
        // 2. Closed excursion: #2 spikes Wailing Essence `0 -> 74,131c` (+1,630c organic), #3 holds, #4 drifts `+144c`, #5 unwinds `74,275 -> 1.0c` (+1,451c organic)
        let s2 = db
            .insert_economy_snapshot(
                "Covens",
                &mk_snap(
                    30,
                    165_991.0,
                    75_761.0,
                    vec![SnapshotPriceDelta {
                        name: "Wailing Essence of Loathing".into(),
                        category: "Essence".into(),
                        quantity: 1,
                        prev_unit_chaos: 0.0,
                        curr_unit_chaos: 74_131.0,
                        total_chaos: 74_131.0,
                        icon: String::new(),
                    }],
                ),
            )
            .unwrap();
        let _s3 = db
            .insert_economy_snapshot("Covens", &mk_snap(60, 166_358.0, 367.0, vec![]))
            .unwrap();
        let _s4 = db
            .insert_economy_snapshot(
                "Covens",
                &mk_snap(
                    90,
                    166_708.0,
                    350.0,
                    vec![SnapshotPriceDelta {
                        name: "Wailing Essence of Loathing".into(),
                        category: "Essence".into(),
                        quantity: 1,
                        prev_unit_chaos: 74_131.0,
                        curr_unit_chaos: 74_275.0,
                        total_chaos: 144.0,
                        icon: String::new(),
                    }],
                ),
            )
            .unwrap();
        let _s5 = db
            .insert_economy_snapshot(
                "Covens",
                &mk_snap(
                    120,
                    93_885.0,
                    -72_823.0,
                    vec![SnapshotPriceDelta {
                        name: "Wailing Essence of Loathing".into(),
                        category: "Essence".into(),
                        quantity: 1,
                        prev_unit_chaos: 74_275.0,
                        curr_unit_chaos: 1.0,
                        total_chaos: -74_274.0,
                        icon: String::new(),
                    }],
                ),
            )
            .unwrap();

        // 3. Open excursion: #6 spikes Lucky Connections x5 `0 -> 20,449c` (+102,245c), #7 drifts `20,449 -> 20,597c` (+740c) + poisoned baseline!
        let s6 = db
            .insert_economy_snapshot(
                "Covens",
                &mk_snap(
                    150,
                    195_130.0,
                    101_245.0,
                    vec![SnapshotPriceDelta {
                        name: "Lucky Connections".into(),
                        category: "Div Card".into(),
                        quantity: 5,
                        prev_unit_chaos: 0.0,
                        curr_unit_chaos: 20_449.0,
                        total_chaos: 102_245.0,
                        icon: String::new(),
                    }],
                ),
            )
            .unwrap();
        let _s7 = db
            .insert_economy_snapshot(
                "Covens",
                &mk_snap(
                    180,
                    196_170.0,
                    1_040.0,
                    vec![SnapshotPriceDelta {
                        name: "Lucky Connections".into(),
                        category: "Div Card".into(),
                        quantity: 5,
                        prev_unit_chaos: 20_449.0,
                        curr_unit_chaos: 20_597.0,
                        total_chaos: 740.0,
                        icon: String::new(),
                    }],
                ),
            )
            .unwrap();

        let mut base = HashMap::new();
        base.insert(
            "v2|lucky connections|ft6".to_string(),
            BaselineStack {
                name: "Lucky Connections".to_string(),
                category: "Div Card".to_string(),
                quantity: 5,
                unit_chaos: 20_597.0,
                icon: String::new(),
            },
        );
        db.replace_snapshot_baseline("Covens", &base).unwrap();

        // Scrub both historical spikes!
        let r1 = db
            .revert_historical_price_spike(
                "Covens",
                s2,
                "Wailing Essence of Loathing",
                Some(15.0),
                Some((
                    "vendor_cap",
                    "Capped via 3:1 Essence vendor upgrade rule against Screaming Essence of Loathing",
                )),
            )
            .unwrap();
        assert!(r1.is_some());
        let r2 = db
            .revert_historical_price_spike(
                "Covens",
                s6,
                "Lucky Connections",
                Some(15.7),
                Some((
                    "card_cap",
                    "Capped via Divination Card turn-in reward (20x Orb of Fusing / 7 cards)",
                )),
            )
            .unwrap();
        assert!(r2.is_some());

        let spike_log = db.load_filtered_spikes_for_league("Covens").unwrap();
        assert_eq!(spike_log[&s2][0].name, "Wailing Essence of Loathing");
        assert_eq!(spike_log[&s2][0].action_kind, "vendor_cap");
        assert!((spike_log[&s2][0].avoided_chaos - 74_131.0).abs() < 0.01);
        assert_eq!(spike_log[&s6][0].name, "Lucky Connections");
        assert_eq!(spike_log[&s6][0].action_kind, "card_cap");
        assert!((spike_log[&s6][0].avoided_chaos - 102_245.0).abs() < 0.01);

        let repaired = db.load_economy_snapshots("Covens", 100).unwrap();
        assert_eq!(repaired.len(), 7);
        // Every snapshot must now live cleanly in the ~90k..94k range with exact telescoping delta conservation!
        for (idx, s) in repaired.iter().enumerate() {
            assert!(
                s.total_chaos >= 90_000.0 && s.total_chaos <= 95_000.0,
                "Snapshot #{idx} total_chaos still bloated after spike scrub: {}",
                s.total_chaos
            );
            if idx == 0 {
                assert!(s.delta_chaos.abs() < 1e-6);
            } else {
                let expected_delta = s.total_chaos - repaired[idx - 1].total_chaos;
                assert!(
                    (s.delta_chaos - expected_delta).abs() < 1e-4,
                    "Snapshot #{idx} delta_chaos {} != telescoping diff {}",
                    s.delta_chaos,
                    expected_delta
                );
            }
            assert!(
                !s.price_deltas
                    .iter()
                    .any(|p| p.name == "Lucky Connections" || p.curr_unit_chaos > 100.0),
                "Spiked price delta survived in snapshot #{idx}: {:?}",
                s.price_deltas
            );
        }

        // Open excursion must also clean `snapshot_baseline_items` so the next snapshot never suffers a -500d crash!
        let fixed_base = db.load_snapshot_baseline("Covens").unwrap();
        assert!(
            fixed_base["v2|lucky connections|ft6"].unit_chaos < 1.0,
            "Baseline must be scrubbed back to 0.0c; got {}",
            fixed_base["v2|lucky connections|ft6"].unit_chaos
        );
    }

    #[test]
    fn per_character_snapshot_builds_isolate_character_switches_and_auto_repair_legacy_deltas() {
        let db = WealthDb::open_in_memory().unwrap();
        let mk_item = |id: &str, name: &str, base: &str, ft: u8, ilvl: u16, w: u8, h: u8, inv: &str| {
            CharacterItem {
                id: id.into(),
                name: name.into(),
                type_line: base.into(),
                base_type: base.into(),
                frame_type: ft,
                ilvl,
                w,
                h,
                x: 0,
                y: 0,
                inventory_id: inv.into(),
                corrupted: false,
                twice_corrupted: false,
                identified: true,
                mirrored: false,
                split: false,
                fractured: false,
                synthesised: false,
                is_relic: false,
                searing: false,
                tangled: false,
                influences: Vec::new(),
                sockets: Vec::new(),
                links: 0,
                socket_index: None,
                gem_colour: String::new(),
                is_support: false,
                is_abyss_jewel: false,
                gem_level: None,
                gem_quality: None,
                icon: String::new(),
                tooltip: ItemTooltipData::default(),
                socketed_items: Vec::new(),
            }
        };
        let snap_a = CharacterGearSnapshot {
            character_name: "DweatideBrand".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 97,
            fetched_at: Utc::now(),
            equipped: vec![mk_item("mb_a", "Mageblood", "Heavy Belt", 3, 85, 2, 1, "Belt")],
            passive_jewels: Vec::new(),
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };
        let snap_b = CharacterGearSnapshot {
            character_name: "TurboblastingRainer".into(),
            league: "Covens".into(),
            class: "Deadeye".into(),
            level: 89,
            fetched_at: Utc::now(),
            equipped: vec![mk_item("bow_b", "Storm Scratch", "Spine Bow", 2, 82, 2, 4, "Weapon")],
            passive_jewels: Vec::new(),
            viscera: Vec::new(),
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };

        db.sync_character_gear_ledger("Covens", "DweatideBrand", &snap_a, 200.0)
            .unwrap();
        db.save_character_gear_trade_estimate(
            "Covens",
            "DweatideBrand",
            "mb_a",
            Some(168_206.4),
            7,
            None,
            "Trade (7)",
        )
        .unwrap();

        db.sync_character_gear_ledger("Covens", "TurboblastingRainer", &snap_b, 200.0)
            .unwrap();
        db.save_character_gear_trade_estimate(
            "Covens",
            "TurboblastingRainer",
            "bow_b",
            Some(1_695.2),
            14,
            None,
            "Trade (14)",
        )
        .unwrap();

        let t0 = Utc::now() - chrono::Duration::hours(2);
        let mk_legacy = |mins: i64, build_c: f64, bogus_b_delta: f64| EconomySnapshot {
            id: 0,
            timestamp: t0 + chrono::Duration::minutes(mins),
            duration_secs: 1800,
            total_chaos: 100_000.0,
            delta_chaos: 0.0,
            divine_chaos: 200.0,
            stash_chaos: 100_000.0,
            backpack_chaos: 0.0,
            item_count: 100,
            trigger_kind: "auto".into(),
            build_character: String::new(),
            build_chaos: build_c,
            build_delta_chaos: bogus_b_delta,
            gear_chaos: build_c,
            gems_chaos: 0.0,
            archive_tier: 0,
            flow_count: 0,
            price_count: 0,
            deltas: Vec::new(),
            price_deltas: Vec::new(),
            gear_events: Vec::new(),
        };

        // Simulate legacy #72 (DweatideBrand 168,206.4c) -> #73 (TurboblastingRainer 1,695.2c with bogus -166,511.2c!)
        let _ = db
            .insert_economy_snapshot("Covens", &mk_legacy(0, 168_206.4, 0.0))
            .unwrap();
        let s73 = db
            .insert_economy_snapshot("Covens", &mk_legacy(30, 1_695.2, -166_511.2))
            .unwrap();
        // Later upgrade on DweatideBrand (+1,800c -> 170,006.4c)
        let _ = db
            .insert_economy_snapshot("Covens", &mk_legacy(60, 170_006.4, 168_311.2))
            .unwrap();

        let fixed_cnt = db
            .backfill_and_repair_snapshot_build_characters("Covens")
            .unwrap();
        assert_eq!(fixed_cnt, 3);

        let loaded = db.load_economy_snapshots("Covens", 10).unwrap();
        assert_eq!(loaded[0].build_character, "DweatideBrand");
        assert_eq!(loaded[0].build_delta_chaos, 0.0);

        assert_eq!(loaded[1].build_character, "TurboblastingRainer");
        assert_eq!(
            loaded[1].build_delta_chaos, 0.0,
            "Switching characters must NEVER record -715 div false build loss"
        );

        assert_eq!(loaded[2].build_character, "DweatideBrand");
        assert!(
            (loaded[2].build_delta_chaos - 1_800.0).abs() < 0.1,
            "Switching back to Character A must compare against Character A's prior build, got {}",
            loaded[2].build_delta_chaos
        );

        // Deleting intermediate Character B snapshot (#73) keeps Character A's +1,800c build delta intact!
        db.delete_economy_snapshot(s73).unwrap();
        let after_del = db.load_economy_snapshots("Covens", 10).unwrap();
        assert_eq!(after_del.len(), 2);
        assert!((after_del[1].build_delta_chaos - 1_800.0).abs() < 0.1);
    }

    #[test]
    fn viscera_ledger_persists_upgrades_and_includes_viscera_in_build_breakdown() {
        let dir = std::env::temp_dir().join(format!(
            "poe_wealth_viscera_db_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db = WealthDb::open(&dir.join("test.db")).unwrap();

        let mk_visc = |id: &str, slot: &str, name: &str| CharacterItem {
            id: id.into(),
            name: name.into(),
            type_line: name.into(),
            base_type: name.into(),
            frame_type: 15,
            ilvl: 84,
            w: 1,
            h: 1,
            x: 0,
            y: 0,
            inventory_id: slot.into(),
            corrupted: false,
            twice_corrupted: false,
            identified: true,
            mirrored: false,
            split: false,
            fractured: false,
            synthesised: false,
            is_relic: false,
            searing: false,
            tangled: false,
            influences: Vec::new(),
            sockets: Vec::new(),
            links: 0,
            socket_index: None,
            gem_colour: String::new(),
            is_support: false,
            is_abyss_jewel: false,
            gem_level: None,
            gem_quality: None,
            icon: String::new(),
            tooltip: ItemTooltipData::default(),
            socketed_items: Vec::new(),
        };

        // 1. First sync seeds Viscera baseline with zero upgrade prompts
        let snap1 = CharacterGearSnapshot {
            character_name: "WickExile".into(),
            league: "Covens".into(),
            class: "Elementalist".into(),
            level: 98,
            fetched_at: Utc::now(),
            equipped: Vec::new(),
            passive_jewels: Vec::new(),
            viscera: vec![
                mk_visc("v_head_old", "VisceraHead", "Lesser Defaced Bust"),
                mk_visc("v_arm_1", "VisceraArm", "Greater Scorched Arm"),
            ],
            passive_global_mods: Vec::new(),
            has_third_ring_slot: false,
        };
        let (costs1, pend1, q1) = db
            .sync_character_gear_ledger("Covens", "WickExile", &snap1, 190.0)
            .unwrap();
        assert_eq!(costs1.len(), 2);
        assert!(pend1.is_empty());
        assert_eq!(q1, 0);

        // 2. Replace Head Viscera -> triggers Viscera upgrade prompt & queued event
        let mut snap2 = snap1.clone();
        snap2.viscera[0] = mk_visc("v_head_new", "VisceraHead", "Greater Shaper's Head");
        let (_costs2, pend2, q2) = db
            .sync_character_gear_ledger("Covens", "WickExile", &snap2, 190.0)
            .unwrap();
        assert_eq!(q2, 1);
        assert_eq!(pend2.len(), 1);
        assert_eq!(pend2[0].item_kind, "viscera");
        assert_eq!(pend2[0].slot_label, "Head · Viscera");
        assert_eq!(
            pend2[0].replaced_name.as_deref(),
            Some("Lesser Defaced Bust")
        );

        // 3. Persist Trade + ninja estimates and confirm compute_character_build_breakdown counts them
        db.save_character_gear_trade_estimate(
            "Covens",
            "WickExile",
            "v_head_new",
            Some(950.0),
            6,
            Some("https://www.pathofexile.com/trade/search/Covens/test"),
            "Trade 6 listed",
        )
        .unwrap();
        db.update_character_gear_ninja_baselines(
            "Covens",
            "WickExile",
            &[("v_arm_1".to_string(), Some(250.0))],
        )
        .unwrap();

        let bd = db.compute_character_build_breakdown("Covens", "WickExile");
        assert_eq!(bd.viscera_total, 2);
        assert_eq!(bd.viscera_priced, 2);
        assert!((bd.viscera_chaos - 1200.0).abs() < 0.01);
        assert!((bd.total_chaos() - 1200.0).abs() < 0.01);

        // 4. Verify manual Viscera persistence & slot replacement/removal
        let manual_saved = db
            .upsert_character_manual_viscera(
                "Covens",
                "WickExile",
                &[
                    mk_visc("manual_visc:VisceraLeg:1", "VisceraLeg", "Lesser Pocked Leg"),
                    mk_visc("manual_visc:VisceraHead:1", "VisceraHead", "Greater Shaper's Head"),
                ],
            )
            .unwrap();
        assert_eq!(manual_saved.len(), 2);
        assert_eq!(manual_saved[0].inventory_id, "VisceraHead");
        assert_eq!(manual_saved[1].inventory_id, "VisceraLeg");

        let after_rm = db
            .remove_character_manual_viscera("Covens", "WickExile", "VisceraHead")
            .unwrap();
        assert_eq!(after_rm.len(), 1);
        assert_eq!(after_rm[0].inventory_id, "VisceraLeg");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poe2_virtual_tabs_items_and_snapshots_persist_and_compute_flows() {
        let dir = std::env::temp_dir().join(format!(
            "poe-wealth-p2stash-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = WealthDb::open(&dir.join("test.db")).unwrap();

        let tab = db.create_poe2_tab("Standard", "Currency", "Currency").unwrap();
        assert_eq!(tab.name, "Currency");
        assert!(tab.included);

        db.replace_poe2_tab_items(
            &tab.id,
            "Standard",
            &[
                Poe2VirtualItem {
                    id: 0,
                    tab_id: tab.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 3,
                    icon: String::new(),
                    confidence: 0.94,
                },
                Poe2VirtualItem {
                    id: 0,
                    tab_id: tab.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 2,
                    icon: String::new(),
                    confidence: 0.91,
                },
            ],
        )
        .unwrap();
        let items = db.load_poe2_items("Standard").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].quantity, 5);

        let s1 = db
            .insert_poe2_snapshot(
                "Standard",
                6040.0,
                1208.0,
                "screenshot",
                &[Poe2SnapshotItemEntry {
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 5,
                    unit_exalted: 1208.0,
                    icon: String::new(),
                }],
            )
            .unwrap();
        let s2 = db
            .insert_poe2_snapshot(
                "Standard",
                8456.0,
                1208.0,
                "screenshot",
                &[Poe2SnapshotItemEntry {
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 7,
                    unit_exalted: 1208.0,
                    icon: String::new(),
                }],
            )
            .unwrap();
        assert!(s2 > s1);

        let snaps = db.load_poe2_snapshots("Standard").unwrap();
        assert_eq!(snaps.len(), 2);
        assert!((snaps[0].delta_exalted - 2416.0).abs() < 0.01);
        assert_eq!(snaps[0].flows.len(), 1);
        assert_eq!(snaps[0].flows[0].qty_delta, 2);

        db.delete_poe2_tab(&tab.id).unwrap();
        assert!(db.load_poe2_tabs("Standard").unwrap().is_empty());
        assert!(db.load_poe2_items("Standard").unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poe2_augment_sub_tabs_scoped_replace_merge_and_v1_migration() {
        let dir = std::env::temp_dir().join(format!(
            "poe-wealth-p2aug-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("legacy_v1.db");

        // 1. Seed a simulated pre-v2 SQLite database WITHOUT `sub_tab` and with a legacy `"Socketables"` tab
        {
            let raw = Connection::open(&db_path).unwrap();
            raw.execute_batch(
                "CREATE TABLE poe2_stash_tabs (
                    id TEXT PRIMARY KEY,
                    league TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tab_kind TEXT NOT NULL DEFAULT 'Currency',
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    included INTEGER NOT NULL DEFAULT 1,
                    last_scanned_at TEXT
                );
                CREATE TABLE poe2_stash_items (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    tab_id TEXT NOT NULL,
                    league TEXT NOT NULL,
                    name TEXT NOT NULL,
                    category TEXT NOT NULL DEFAULT 'Currency',
                    quantity INTEGER NOT NULL DEFAULT 1,
                    icon TEXT NOT NULL DEFAULT '',
                    confidence REAL NOT NULL DEFAULT 1.0
                );
                INSERT INTO poe2_stash_tabs (id, league, name, tab_kind, sort_order, included)
                    VALUES ('legacy_sock', 'Standard', 'Socketables', 'Socketables', 0, 1);
                INSERT INTO poe2_stash_items (tab_id, league, name, category, quantity) VALUES
                    ('legacy_sock', 'Standard', 'Greater Body Rune', 'Rune', 10),
                    ('legacy_sock', 'Standard', 'Warding Rune of Courage', 'Rune', 4),
                    ('legacy_sock', 'Standard', 'Ancient Rune of Blades', 'Rune', 3),
                    ('legacy_sock', 'Standard', 'Soul Core of Azcapa', 'Soul Core', 2),
                    ('legacy_sock', 'Standard', 'Bear Idol', 'Idol', 5),
                    ('legacy_sock', 'Standard', 'Amanamu''s Gaze', 'Abyss', 1);
                PRAGMA user_version = 1;",
            )
            .unwrap();
        }

        // 2. Opening with WealthDb seamlessly upgrades v1 -> v3, renames Socketables -> Augment, and backfills all 5 sub-tabs
        let db = WealthDb::open(&db_path).unwrap();
        let tabs = db.load_poe2_tabs("Standard").unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].name, "Augment");
        assert_eq!(tabs[0].tab_kind, "Augment");

        let migrated = db.load_poe2_items("Standard").unwrap();
        let by_name: HashMap<&str, (&str, u32)> = migrated
            .iter()
            .map(|it| (it.name.as_str(), (it.sub_tab.as_str(), it.quantity)))
            .collect();
        assert_eq!(by_name.get("Greater Body Rune"), Some(&("Runes", 10)));
        assert_eq!(by_name.get("Warding Rune of Courage"), Some(&("Kalguuran Runes", 4)));
        assert_eq!(by_name.get("Ancient Rune of Blades"), Some(&("Kalguuran Runes", 3)));
        assert_eq!(by_name.get("Soul Core of Azcapa"), Some(&("Soul Cores", 2)));
        assert_eq!(by_name.get("Bear Idol"), Some(&("Idols", 5)));
        assert_eq!(by_name.get("Amanamu's Gaze"), Some(&("Ancient Augments", 1)));

        // 3. Scoped replace on `Soul Cores` replaces ONLY `Soul Cores` without erasing the other 4 sub-tabs
        db.apply_poe2_tab_items(
            "legacy_sock",
            "Standard",
            "Soul Cores",
            false,
            &[Poe2VirtualItem {
                id: 0,
                tab_id: "legacy_sock".to_string(),
                league: "Standard".to_string(),
                sub_tab: "Soul Cores".to_string(),
                name: "Soul Core of Atmohua".to_string(),
                category: "Soul Core".to_string(),
                quantity: 7,
                icon: String::new(),
                confidence: 0.95,
            }],
        )
        .unwrap();
        let after_sc = db.load_poe2_items("Standard").unwrap();
        assert_eq!(after_sc.len(), 6);
        assert!(after_sc.iter().any(|it| it.name == "Greater Body Rune" && it.sub_tab == "Runes"));
        assert!(after_sc.iter().any(|it| it.name == "Ancient Rune of Blades" && it.sub_tab == "Kalguuran Runes"));
        assert!(after_sc.iter().any(|it| it.name == "Bear Idol" && it.sub_tab == "Idols"));
        assert!(after_sc.iter().any(|it| it.name == "Amanamu's Gaze" && it.sub_tab == "Ancient Augments"));
        assert!(after_sc.iter().any(|it| it.name == "Soul Core of Atmohua" && it.quantity == 7));
        assert!(!after_sc.iter().any(|it| it.name == "Soul Core of Azcapa"));

        // 4. Merge / Update mode on a single-page Currency tab updates scanned items without erasing unscanned ones
        let curr = db.create_poe2_tab("Standard", "Currency", "Currency").unwrap();
        db.apply_poe2_tab_items(
            &curr.id,
            "Standard",
            "",
            false,
            &[
                Poe2VirtualItem {
                    id: 0,
                    tab_id: curr.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Divine Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 3,
                    icon: String::new(),
                    confidence: 0.99,
                },
                Poe2VirtualItem {
                    id: 0,
                    tab_id: curr.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Exalted Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 20,
                    icon: String::new(),
                    confidence: 0.99,
                },
            ],
        )
        .unwrap();

        // Partial capture scans only Exalted Orb (now 26) + Chaos Orb (12); Divine Orb (3) must remain intact
        db.apply_poe2_tab_items(
            &curr.id,
            "Standard",
            "",
            true,
            &[
                Poe2VirtualItem {
                    id: 0,
                    tab_id: curr.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Exalted Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 26,
                    icon: String::new(),
                    confidence: 0.99,
                },
                Poe2VirtualItem {
                    id: 0,
                    tab_id: curr.id.clone(),
                    league: "Standard".to_string(),
                    sub_tab: String::new(),
                    name: "Chaos Orb".to_string(),
                    category: "Currency".to_string(),
                    quantity: 12,
                    icon: String::new(),
                    confidence: 0.98,
                },
            ],
        )
        .unwrap();

        let curr_items: HashMap<String, u32> = db
            .load_poe2_items("Standard")
            .unwrap()
            .into_iter()
            .filter(|it| it.tab_id == curr.id)
            .map(|it| (it.name, it.quantity))
            .collect();
        assert_eq!(curr_items.get("Divine Orb"), Some(&3));
        assert_eq!(curr_items.get("Exalted Orb"), Some(&26));
        assert_eq!(curr_items.get("Chaos Orb"), Some(&12));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
