use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::Arc;

use crate::goals::{GoalDetailsPayload, GoalHistoryPoint, TrackedGoal};
use crate::poe_api::{CharacterSummary, NormalizedItem, StashTabMeta, TabColour};
use crate::tracker::{NetWorthPoint, RunLootDelta, RunRecord};

/// Persistent SQLite storage (`~/.config/poe-wealth/poe-wealth.db`, WAL mode)
/// holding synced stash items, backpack items, stash tab metadata, characters,
/// net-worth history, and per-run profit ledgers across restarts.
#[derive(Clone)]
pub struct WealthDb {
    conn: Arc<Mutex<Connection>>,
}

impl WealthDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed creating DB directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Failed opening SQLite database {}", path.display()))?;
        Self::init_conn(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn(conn)
    }

    fn init_conn(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS characters (
                league      TEXT NOT NULL,
                name        TEXT NOT NULL,
                class       TEXT NOT NULL,
                level       INTEGER NOT NULL,
                updated_at  TEXT NOT NULL,
                PRIMARY KEY (league, name)
            );

            CREATE TABLE IF NOT EXISTS stash_tabs (
                league          TEXT NOT NULL,
                tab_id          TEXT NOT NULL,
                tab_index       INTEGER NOT NULL,
                name            TEXT NOT NULL,
                tab_type        TEXT NOT NULL,
                color_r         INTEGER,
                color_g         INTEGER,
                color_b         INTEGER,
                hidden          INTEGER NOT NULL DEFAULT 0,
                last_synced_at  TEXT,
                PRIMARY KEY (league, tab_id)
            );

            CREATE TABLE IF NOT EXISTS stash_items (
                league            TEXT NOT NULL,
                tab_id            TEXT NOT NULL,
                slot_seq          INTEGER NOT NULL,
                item_uid          TEXT NOT NULL,
                display_name      TEXT NOT NULL,
                base_type         TEXT NOT NULL,
                stack_size        INTEGER NOT NULL,
                frame_type        INTEGER NOT NULL,
                ilvl              INTEGER NOT NULL,
                corrupted         INTEGER NOT NULL,
                identified        INTEGER NOT NULL,
                links             INTEGER NOT NULL,
                gem_level         INTEGER,
                gem_quality       INTEGER,
                map_tier          INTEGER,
                flask_count_hint  INTEGER,
                inventory_id      TEXT NOT NULL,
                source_tab        TEXT NOT NULL,
                icon              TEXT NOT NULL,
                updated_at        TEXT NOT NULL,
                PRIMARY KEY (league, tab_id, slot_seq)
            );
            CREATE INDEX IF NOT EXISTS idx_stash_items_league ON stash_items (league);

            CREATE TABLE IF NOT EXISTS backpack_items (
                league            TEXT NOT NULL,
                character_name    TEXT NOT NULL,
                slot_seq          INTEGER NOT NULL,
                item_uid          TEXT NOT NULL,
                display_name      TEXT NOT NULL,
                base_type         TEXT NOT NULL,
                stack_size        INTEGER NOT NULL,
                frame_type        INTEGER NOT NULL,
                ilvl              INTEGER NOT NULL,
                corrupted         INTEGER NOT NULL,
                identified        INTEGER NOT NULL,
                links             INTEGER NOT NULL,
                gem_level         INTEGER,
                gem_quality       INTEGER,
                map_tier          INTEGER,
                flask_count_hint  INTEGER,
                inventory_id      TEXT NOT NULL,
                source_tab        TEXT NOT NULL,
                icon              TEXT NOT NULL,
                updated_at        TEXT NOT NULL,
                PRIMARY KEY (league, character_name, slot_seq)
            );

            CREATE TABLE IF NOT EXISTS net_worth_snapshots (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                league          TEXT NOT NULL,
                timestamp       TEXT NOT NULL,
                total_chaos     REAL NOT NULL,
                divine_chaos    REAL NOT NULL,
                stash_chaos     REAL NOT NULL,
                backpack_chaos  REAL NOT NULL,
                item_count      INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_nw_league_ts ON net_worth_snapshots (league, timestamp);

            CREATE TABLE IF NOT EXISTS runs (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                league          TEXT NOT NULL,
                character_name  TEXT NOT NULL,
                started_at      TEXT NOT NULL,
                ended_at        TEXT NOT NULL,
                duration_secs   INTEGER NOT NULL,
                zone            TEXT NOT NULL,
                total_chaos     REAL NOT NULL,
                divine_chaos    REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_runs_league_ts ON runs (league, ended_at);

            CREATE TABLE IF NOT EXISTS run_loot (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                run_id      INTEGER NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                name        TEXT NOT NULL,
                category    TEXT NOT NULL,
                quantity    INTEGER NOT NULL,
                unit_chaos  REAL NOT NULL,
                total_chaos REAL NOT NULL,
                icon        TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_run_loot_run ON run_loot (run_id);

            CREATE TABLE IF NOT EXISTS tracked_goals (
                id                  INTEGER PRIMARY KEY AUTOINCREMENT,
                league              TEXT NOT NULL,
                name                TEXT NOT NULL,
                variant             TEXT NOT NULL DEFAULT '',
                raw_category        TEXT NOT NULL DEFAULT '',
                target_qty          INTEGER NOT NULL DEFAULT 1,
                is_active_goal      INTEGER NOT NULL DEFAULT 0,
                notify_on_reach     INTEGER NOT NULL DEFAULT 0,
                notified_reached    INTEGER NOT NULL DEFAULT 0,
                added_at            TEXT NOT NULL,
                icon                TEXT NOT NULL DEFAULT '',
                base_type           TEXT NOT NULL DEFAULT '',
                level_required      INTEGER,
                item_class          INTEGER NOT NULL DEFAULT 3,
                properties_json     TEXT NOT NULL DEFAULT '[]',
                implicit_mods_json  TEXT NOT NULL DEFAULT '[]',
                explicit_mods_json  TEXT NOT NULL DEFAULT '[]',
                flavour_text        TEXT NOT NULL DEFAULT '',
                description         TEXT NOT NULL DEFAULT '',
                listing_count       INTEGER NOT NULL DEFAULT 0,
                last_unit_chaos     REAL NOT NULL DEFAULT 0.0,
                history_json        TEXT NOT NULL DEFAULT '[]',
                UNIQUE (league, name, variant)
            );
            CREATE INDEX IF NOT EXISTS idx_goals_league ON tracked_goals (league);
            ",
        )
        .context("Failed initializing SQLite schema")?;

        // Seamless schema upgrades for existing databases
        for ddl in [
            "ALTER TABLE run_loot ADD COLUMN icon TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE tracked_goals ADD COLUMN notify_on_reach INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE tracked_goals ADD COLUMN notified_reached INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE tracked_goals ADD COLUMN properties_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE tracked_goals ADD COLUMN description TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE tracked_goals ADD COLUMN last_unit_chaos REAL NOT NULL DEFAULT 0.0",
        ] {
            let _ = conn.execute(ddl, []);
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn replace_characters(&self, chars: &[CharacterSummary]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM characters", [])?;
        let now = Utc::now().to_rfc3339();
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO characters (league, name, class, level, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for ch in chars {
                stmt.execute(params![ch.league, ch.name, ch.class, ch.level, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_characters(&self) -> Result<Vec<CharacterSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT league, name, class, level FROM characters ORDER BY level DESC, name ASC",
        )?;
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

    pub fn replace_stash_tabs(&self, league: &str, tabs: &[StashTabMeta]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        // Preserve existing last_synced_at timestamps where tab_id matches
        let mut prev_sync: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        {
            let mut q = tx.prepare(
                "SELECT tab_id, last_synced_at FROM stash_tabs WHERE league = ?1",
            )?;
            let mut rows = q.query(params![league])?;
            while let Some(r) = rows.next()? {
                prev_sync.insert(r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?);
            }
        }

        tx.execute("DELETE FROM stash_tabs WHERE league = ?1", params![league])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO stash_tabs
                 (league, tab_id, tab_index, name, tab_type, color_r, color_g, color_b, hidden, last_synced_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for t in tabs {
                let (cr, cg, cb) = match &t.colour {
                    Some(c) => (Some(c.r as i64), Some(c.g as i64), Some(c.b as i64)),
                    None => (None, None, None),
                };
                let synced = prev_sync.get(&t.id).cloned().flatten();
                stmt.execute(params![
                    league,
                    t.id,
                    t.index as i64,
                    t.name,
                    t.tab_type,
                    cr,
                    cg,
                    cb,
                    if t.hidden { 1 } else { 0 },
                    synced,
                ])?;
            }
        }
        // Prune stash_items belonging to removed tab IDs for this league
        tx.execute(
            "DELETE FROM stash_items
             WHERE league = ?1
               AND tab_id NOT IN (SELECT tab_id FROM stash_tabs WHERE league = ?1)",
            params![league],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_stash_tabs(&self, league: &str) -> Result<Vec<StashTabMeta>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT tab_id, tab_index, name, tab_type, color_r, color_g, color_b, hidden
             FROM stash_tabs WHERE league = ?1 ORDER BY tab_index ASC",
        )?;
        let rows = stmt
            .query_map(params![league], |r| {
                let cr: Option<i64> = r.get(4)?;
                let cg: Option<i64> = r.get(5)?;
                let cb: Option<i64> = r.get(6)?;
                let colour = match (cr, cg, cb) {
                    (Some(r), Some(g), Some(b)) => Some(TabColour {
                        r: r.clamp(0, 255) as u8,
                        g: g.clamp(0, 255) as u8,
                        b: b.clamp(0, 255) as u8,
                    }),
                    _ => None,
                };
                Ok(StashTabMeta {
                    id: r.get(0)?,
                    index: r.get::<_, i64>(1)?.max(0) as usize,
                    name: r.get(2)?,
                    tab_type: r.get(3)?,
                    colour,
                    hidden: r.get::<_, i64>(7)? != 0,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Atomically replaces all stored items for one single stash tab, updating its `last_synced_at`.
    pub fn upsert_tab_items(
        &self,
        league: &str,
        tab_id: &str,
        items: &[NormalizedItem],
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "DELETE FROM stash_items WHERE league = ?1 AND tab_id = ?2",
            params![league, tab_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO stash_items
                 (league, tab_id, slot_seq, item_uid, display_name, base_type, stack_size,
                  frame_type, ilvl, corrupted, identified, links, gem_level, gem_quality,
                  map_tier, flask_count_hint, inventory_id, source_tab, icon, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
            )?;
            for (seq, it) in items.iter().enumerate() {
                stmt.execute(params![
                    league,
                    tab_id,
                    seq as i64,
                    it.id,
                    it.display_name,
                    it.base_type,
                    it.stack_size as i64,
                    it.frame_type as i64,
                    it.ilvl as i64,
                    if it.corrupted { 1 } else { 0 },
                    if it.identified { 1 } else { 0 },
                    it.links as i64,
                    it.gem_level.map(|v| v as i64),
                    it.gem_quality.map(|v| v as i64),
                    it.map_tier.map(|v| v as i64),
                    it.flask_count_hint.map(|v| v as i64),
                    it.inventory_id,
                    it.source_tab,
                    it.icon,
                    now,
                ])?;
            }
        }
        tx.execute(
            "UPDATE stash_tabs SET last_synced_at = ?3 WHERE league = ?1 AND tab_id = ?2",
            params![league, tab_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_stash_items_for_tabs(
        &self,
        league: &str,
        allowed_tab_ids: Option<&std::collections::HashSet<String>>,
    ) -> Result<Vec<NormalizedItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT tab_id, item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                    corrupted, identified, links, gem_level, gem_quality, map_tier,
                    flask_count_hint, inventory_id, source_tab, icon
             FROM stash_items WHERE league = ?1
             ORDER BY tab_id ASC, slot_seq ASC",
        )?;
        let mut out = Vec::new();
        let mut rows = stmt.query(params![league])?;
        while let Some(r) = rows.next()? {
            let tab_id: String = r.get(0)?;
            if let Some(allowed) = allowed_tab_ids {
                if !allowed.contains(&tab_id) {
                    continue;
                }
            }
            out.push(NormalizedItem {
                id: r.get(1)?,
                display_name: r.get(2)?,
                base_type: r.get(3)?,
                stack_size: r.get::<_, i64>(4)?.max(1) as u32,
                frame_type: r.get::<_, i64>(5)?.clamp(0, 255) as u8,
                ilvl: r.get::<_, i64>(6)?.clamp(0, u16::MAX as i64) as u16,
                corrupted: r.get::<_, i64>(7)? != 0,
                identified: r.get::<_, i64>(8)? != 0,
                links: r.get::<_, i64>(9)?.clamp(0, 255) as u8,
                gem_level: r.get::<_, Option<i64>>(10)?.map(|v| v.clamp(0, 255) as u8),
                gem_quality: r.get::<_, Option<i64>>(11)?.map(|v| v.clamp(0, 255) as u8),
                map_tier: r.get::<_, Option<i64>>(12)?.map(|v| v.clamp(0, 255) as u8),
                flask_count_hint: r.get::<_, Option<i64>>(13)?.map(|v| v.clamp(0, 255) as u8),
                inventory_id: r.get(14)?,
                source_tab: r.get(15)?,
                tab_id,
                icon: r.get(16)?,
            });
        }
        Ok(out)
    }

    pub fn replace_backpack_items(
        &self,
        league: &str,
        character_name: &str,
        items: &[NormalizedItem],
    ) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "DELETE FROM backpack_items WHERE league = ?1 AND character_name = ?2",
            params![league, character_name],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO backpack_items
                 (league, character_name, slot_seq, item_uid, display_name, base_type, stack_size,
                  frame_type, ilvl, corrupted, identified, links, gem_level, gem_quality,
                  map_tier, flask_count_hint, inventory_id, source_tab, icon, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
            )?;
            for (seq, it) in items.iter().enumerate() {
                stmt.execute(params![
                    league,
                    character_name,
                    seq as i64,
                    it.id,
                    it.display_name,
                    it.base_type,
                    it.stack_size as i64,
                    it.frame_type as i64,
                    it.ilvl as i64,
                    if it.corrupted { 1 } else { 0 },
                    if it.identified { 1 } else { 0 },
                    it.links as i64,
                    it.gem_level.map(|v| v as i64),
                    it.gem_quality.map(|v| v as i64),
                    it.map_tier.map(|v| v as i64),
                    it.flask_count_hint.map(|v| v as i64),
                    it.inventory_id,
                    it.source_tab,
                    it.icon,
                    now,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_backpack_items(
        &self,
        league: &str,
        character_name: &str,
    ) -> Result<Vec<NormalizedItem>> {
        if character_name.trim().is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                    corrupted, identified, links, gem_level, gem_quality, map_tier,
                    flask_count_hint, inventory_id, source_tab, icon
             FROM backpack_items WHERE league = ?1 AND character_name = ?2
             ORDER BY slot_seq ASC",
        )?;
        let rows = stmt
            .query_map(params![league, character_name], row_to_normalized_item)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn insert_net_worth_snapshot(&self, league: &str, pt: &NetWorthPoint) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO net_worth_snapshots
             (league, timestamp, total_chaos, divine_chaos, stash_chaos, backpack_chaos, item_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                league,
                pt.timestamp.to_rfc3339(),
                pt.total_chaos,
                pt.divine_chaos,
                pt.stash_chaos,
                pt.backpack_chaos,
                pt.item_count as i64,
            ],
        )?;
        Ok(())
    }

    pub fn load_net_worth_snapshots(
        &self,
        league: &str,
        limit: usize,
    ) -> Result<Vec<NetWorthPoint>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT timestamp, total_chaos, divine_chaos, stash_chaos, backpack_chaos, item_count
             FROM (
                SELECT id, timestamp, total_chaos, divine_chaos, stash_chaos, backpack_chaos, item_count
                FROM net_worth_snapshots
                WHERE league = ?1
                ORDER BY id DESC
                LIMIT ?2
             ) sub
             ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map(params![league, limit as i64], |r| {
                let ts_s: String = r.get(0)?;
                let timestamp = DateTime::parse_from_rfc3339(&ts_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(NetWorthPoint {
                    timestamp,
                    total_chaos: r.get(1)?,
                    divine_chaos: r.get(2)?,
                    stash_chaos: r.get(3)?,
                    backpack_chaos: r.get(4)?,
                    item_count: r.get::<_, i64>(5)?.max(0) as usize,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn insert_run(&self, league: &str, character_name: &str, run: &RunRecord) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO runs
             (league, character_name, started_at, ended_at, duration_secs, zone, total_chaos, divine_chaos)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                league,
                character_name,
                run.started_at.to_rfc3339(),
                run.ended_at.to_rfc3339(),
                run.duration_secs as i64,
                run.zone,
                run.total_chaos,
                run.divine_chaos,
            ],
        )?;
        let run_id = tx.last_insert_rowid();
        {
            let mut stmt = tx.prepare(
                "INSERT INTO run_loot (run_id, name, category, quantity, unit_chaos, total_chaos, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for item in &run.loot {
                stmt.execute(params![
                    run_id,
                    item.name,
                    item.category,
                    item.quantity as i64,
                    item.unit_chaos,
                    item.total_chaos,
                    item.icon,
                ])?;
            }
        }
        tx.commit()?;
        Ok(run_id)
    }

    /// Updates an existing SQLite run row in-place when multiple portals share the same map seed.
    pub fn update_run(&self, run_id: i64, run: &RunRecord) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE runs
             SET ended_at = ?2, duration_secs = ?3, zone = ?4, total_chaos = ?5, divine_chaos = ?6
             WHERE id = ?1",
            params![
                run_id,
                run.ended_at.to_rfc3339(),
                run.duration_secs as i64,
                run.zone,
                run.total_chaos,
                run.divine_chaos,
            ],
        )?;
        tx.execute("DELETE FROM run_loot WHERE run_id = ?1", params![run_id])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO run_loot (run_id, name, category, quantity, unit_chaos, total_chaos, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for item in &run.loot {
                stmt.execute(params![
                    run_id,
                    item.name,
                    item.category,
                    item.quantity as i64,
                    item.unit_chaos,
                    item.total_chaos,
                    item.icon,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_run(&self, run_id: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM runs WHERE id = ?1", params![run_id])?;
        Ok(())
    }

    pub fn load_runs(&self, league: &str, limit: usize) -> Result<Vec<RunRecord>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, started_at, ended_at, duration_secs, zone, total_chaos, divine_chaos
             FROM (
                SELECT id, started_at, ended_at, duration_secs, zone, total_chaos, divine_chaos
                FROM runs
                WHERE league = ?1
                ORDER BY id DESC
                LIMIT ?2
             ) sub
             ORDER BY id ASC",
        )?;
        let mut loot_stmt = conn.prepare(
            "SELECT name, category, quantity, unit_chaos, total_chaos, icon
             FROM run_loot WHERE run_id = ?1 ORDER BY total_chaos DESC",
        )?;

        let mut runs = Vec::new();
        let mut rows = stmt.query(params![league, limit as i64])?;
        while let Some(r) = rows.next()? {
            let run_id: i64 = r.get(0)?;
            let started_s: String = r.get(1)?;
            let ended_s: String = r.get(2)?;
            let started_at = DateTime::parse_from_rfc3339(&started_s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let ended_at = DateTime::parse_from_rfc3339(&ended_s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let loot = loot_stmt
                .query_map(params![run_id], |lr| {
                    Ok(RunLootDelta {
                        name: lr.get(0)?,
                        category: lr.get(1)?,
                        quantity: lr.get::<_, i64>(2)?.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        unit_chaos: lr.get(3)?,
                        total_chaos: lr.get(4)?,
                        icon: lr.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;

            runs.push(RunRecord {
                id: Some(run_id),
                started_at,
                ended_at,
                duration_secs: r.get::<_, i64>(3)?.max(0) as u64,
                zone: r.get(4)?,
                total_chaos: r.get(5)?,
                divine_chaos: r.get(6)?,
                loot,
            });
        }
        Ok(runs)
    }

    pub fn last_stash_sync_time(&self, league: &str) -> Option<DateTime<Utc>> {
        let conn = self.conn.lock();
        let ts: Option<String> = conn
            .query_row(
                "SELECT MAX(last_synced_at) FROM stash_tabs WHERE league = ?1",
                params![league],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        ts.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|dt| dt.with_timezone(&Utc))
    }

    pub fn last_backpack_sync_time(
        &self,
        league: &str,
        character_name: &str,
    ) -> Option<DateTime<Utc>> {
        if character_name.trim().is_empty() {
            return None;
        }
        let conn = self.conn.lock();
        let ts: Option<String> = conn
            .query_row(
                "SELECT MAX(updated_at) FROM backpack_items WHERE league = ?1 AND character_name = ?2",
                params![league, character_name],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        ts.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|dt| dt.with_timezone(&Utc))
    }

    pub fn upsert_tracked_goal(
        &self,
        league: &str,
        name: &str,
        variant: &str,
        raw_category: &str,
    ) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        if let Ok(existing_id) = tx.query_row(
            "SELECT id FROM tracked_goals WHERE league = ?1 AND name = ?2 AND variant = ?3",
            params![league, name, variant],
            |r| r.get::<_, i64>(0),
        ) {
            if !raw_category.is_empty() {
                let _ = tx.execute(
                    "UPDATE tracked_goals SET raw_category = ?1 WHERE id = ?2",
                    params![raw_category, existing_id],
                );
            }
            tx.commit()?;
            return Ok(existing_id);
        }

        let has_active: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM tracked_goals WHERE league = ?1 AND is_active_goal = 1",
                params![league],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let is_active = if has_active == 0 { 1 } else { 0 };
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO tracked_goals
             (league, name, variant, raw_category, target_qty, is_active_goal, added_at)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
            params![league, name, variant, raw_category, is_active, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    pub fn update_goal_details(&self, id: i64, payload: &GoalDetailsPayload) -> Result<()> {
        let conn = self.conn.lock();
        let prop_json = serde_json::to_string(&payload.properties).unwrap_or_else(|_| "[]".into());
        let imp_json = serde_json::to_string(&payload.implicit_mods).unwrap_or_else(|_| "[]".into());
        let exp_json = serde_json::to_string(&payload.explicit_mods).unwrap_or_else(|_| "[]".into());
        let hist_json = serde_json::to_string(&payload.history).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "UPDATE tracked_goals
             SET icon = CASE WHEN ?2 <> '' THEN ?2 ELSE icon END,
                 base_type = CASE WHEN ?3 <> '' THEN ?3 ELSE base_type END,
                 level_required = COALESCE(?4, level_required),
                 item_class = ?5,
                 properties_json = CASE WHEN ?6 <> '[]' THEN ?6 ELSE properties_json END,
                 implicit_mods_json = CASE WHEN ?7 <> '[]' THEN ?7 ELSE implicit_mods_json END,
                 explicit_mods_json = CASE WHEN ?8 <> '[]' THEN ?8 ELSE explicit_mods_json END,
                 flavour_text = CASE WHEN ?9 <> '' THEN ?9 ELSE flavour_text END,
                 description = CASE WHEN ?10 <> '' THEN ?10 ELSE description END,
                 listing_count = CASE WHEN ?11 > 0 THEN ?11 ELSE listing_count END,
                 last_unit_chaos = CASE WHEN ?12 > 0.0 THEN ?12 ELSE last_unit_chaos END,
                 history_json = CASE WHEN ?13 <> '[]' THEN ?13 ELSE history_json END
             WHERE id = ?1",
            params![
                id,
                payload.icon,
                payload.base_type,
                payload.level_required.map(|v| v as i64),
                payload.item_class as i64,
                prop_json,
                imp_json,
                exp_json,
                payload.flavour_text,
                payload.description,
                payload.listing_count as i64,
                payload.last_unit_chaos,
                hist_json,
            ],
        )?;
        Ok(())
    }

    pub fn set_active_goal(&self, league: &str, id: i64) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE tracked_goals SET is_active_goal = 0 WHERE league = ?1",
            params![league],
        )?;
        tx.execute(
            "UPDATE tracked_goals SET is_active_goal = 1 WHERE id = ?1 AND league = ?2",
            params![id, league],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_goal_qty(&self, id: i64, qty: u32) -> Result<()> {
        let conn = self.conn.lock();
        let clamped = qty.clamp(1, 9999) as i64;
        conn.execute(
            "UPDATE tracked_goals SET target_qty = ?2, notified_reached = 0 WHERE id = ?1",
            params![id, clamped],
        )?;
        Ok(())
    }

    pub fn set_goal_notify(&self, id: i64, enabled: bool) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE tracked_goals SET notify_on_reach = ?2, notified_reached = 0 WHERE id = ?1",
            params![id, if enabled { 1 } else { 0 }],
        )?;
        Ok(())
    }

    pub fn set_goal_notified_reached(&self, id: i64, notified: bool) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE tracked_goals SET notified_reached = ?2 WHERE id = ?1",
            params![id, if notified { 1 } else { 0 }],
        )?;
        Ok(())
    }

    pub fn delete_goal(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM tracked_goals WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn load_goals(&self, league: &str) -> Result<Vec<TrackedGoal>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, league, name, variant, raw_category, target_qty, is_active_goal,
                    notify_on_reach, notified_reached, added_at, icon, base_type, level_required,
                    item_class, properties_json, implicit_mods_json, explicit_mods_json,
                    flavour_text, description, listing_count, last_unit_chaos, history_json
             FROM tracked_goals
             WHERE league = ?1
             ORDER BY is_active_goal DESC, id DESC",
        )?;
        let rows = stmt
            .query_map(params![league], |r| {
                let added_s: String = r.get(9)?;
                let added_at = DateTime::parse_from_rfc3339(&added_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let prop_json: String = r.get(14)?;
                let imp_json: String = r.get(15)?;
                let exp_json: String = r.get(16)?;
                let hist_json: String = r.get(21)?;
                let properties: Vec<String> = serde_json::from_str(&prop_json).unwrap_or_default();
                let implicit_mods: Vec<String> =
                    serde_json::from_str(&imp_json).unwrap_or_default();
                let explicit_mods: Vec<String> =
                    serde_json::from_str(&exp_json).unwrap_or_default();
                let history: Vec<GoalHistoryPoint> =
                    serde_json::from_str(&hist_json).unwrap_or_default();
                Ok(TrackedGoal {
                    id: r.get(0)?,
                    league: r.get(1)?,
                    name: r.get(2)?,
                    variant: r.get(3)?,
                    raw_category: r.get(4)?,
                    target_qty: r.get::<_, i64>(5)?.max(1) as u32,
                    is_active_goal: r.get::<_, i64>(6)? != 0,
                    notify_on_reach: r.get::<_, i64>(7)? != 0,
                    notified_reached: r.get::<_, i64>(8)? != 0,
                    added_at,
                    icon: r.get(10)?,
                    base_type: r.get(11)?,
                    level_required: r.get::<_, Option<i64>>(12)?.map(|v| v.max(0) as u32),
                    item_class: r.get::<_, i64>(13)?.clamp(0, 255) as u8,
                    properties,
                    implicit_mods,
                    explicit_mods,
                    flavour_text: r.get(17)?,
                    description: r.get(18)?,
                    listing_count: r.get::<_, i64>(19)?.max(0) as u32,
                    last_unit_chaos: r.get::<_, f64>(20)?.max(0.0),
                    history,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One-time migration from earlier JSONL history logs into SQLite if tables are empty.
    pub fn migrate_legacy_jsonl(
        &self,
        league: &str,
        character_name: &str,
        nw_jsonl: &Path,
        runs_jsonl: &Path,
    ) {
        let existing_nw = self
            .load_net_worth_snapshots(league, 1)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !existing_nw {
            if let Ok(raw) = std::fs::read_to_string(nw_jsonl) {
                for line in raw.lines() {
                    if let Ok(pt) = serde_json::from_str::<NetWorthPoint>(line) {
                        let _ = self.insert_net_worth_snapshot(league, &pt);
                    }
                }
            }
        }
        let existing_runs = self
            .load_runs(league, 1)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !existing_runs {
            if let Ok(raw) = std::fs::read_to_string(runs_jsonl) {
                for line in raw.lines() {
                    if let Ok(rec) = serde_json::from_str::<RunRecord>(line) {
                        let _ = self.insert_run(league, character_name, &rec);
                    }
                }
            }
        }
    }
}

fn row_to_normalized_item(r: &rusqlite::Row<'_>) -> rusqlite::Result<NormalizedItem> {
    Ok(NormalizedItem {
        id: r.get(0)?,
        display_name: r.get(1)?,
        base_type: r.get(2)?,
        stack_size: r.get::<_, i64>(3)?.max(1) as u32,
        frame_type: r.get::<_, i64>(4)?.clamp(0, 255) as u8,
        ilvl: r.get::<_, i64>(5)?.clamp(0, u16::MAX as i64) as u16,
        corrupted: r.get::<_, i64>(6)? != 0,
        identified: r.get::<_, i64>(7)? != 0,
        links: r.get::<_, i64>(8)?.clamp(0, 255) as u8,
        gem_level: r.get::<_, Option<i64>>(9)?.map(|v| v.clamp(0, 255) as u8),
        gem_quality: r.get::<_, Option<i64>>(10)?.map(|v| v.clamp(0, 255) as u8),
        map_tier: r.get::<_, Option<i64>>(11)?.map(|v| v.clamp(0, 255) as u8),
        flask_count_hint: r.get::<_, Option<i64>>(12)?.map(|v| v.clamp(0, 255) as u8),
        inventory_id: r.get(13)?,
        source_tab: r.get(14)?,
        tab_id: String::new(),
        icon: r.get(15)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_tabs_items_snapshots_and_runs_atomically() {
        let db = WealthDb::open_in_memory().expect("open memory db");
        let tabs = vec![
            StashTabMeta {
                id: "tab0".into(),
                name: "Currency".into(),
                index: 0,
                tab_type: "CurrencyStash".into(),
                colour: Some(TabColour { r: 200, g: 150, b: 80 }),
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
            flask_count_hint: None,
            inventory_id: String::new(),
            source_tab: "Currency".into(),
            tab_id: "tab0".into(),
            icon: String::new(),
        };
        db.upsert_tab_items("Covens", "tab0", &[item]).unwrap();
        let loaded = db.load_stash_items_for_tabs("Covens", None).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].display_name, "Divine Orb");
        assert_eq!(loaded[0].stack_size, 18);
        assert!(db.last_stash_sync_time("Covens").is_some());

        let now = Utc::now();
        let mut run = RunRecord {
            id: None,
            started_at: now - chrono::Duration::minutes(3),
            ended_at: now,
            duration_secs: 180,
            zone: "Azurite Mine".into(),
            total_chaos: 15766.0,
            divine_chaos: 190.0,
            loot: vec![
                RunLootDelta {
                    name: "Uzaza's Valley".into(),
                    category: "Unique".into(),
                    quantity: 1,
                    unit_chaos: 15770.0,
                    total_chaos: 15770.0,
                    icon: "https://web.poecdn.com/gen/image/test/Uzaza.png".into(),
                },
                RunLootDelta {
                    name: "Vaal Orb".into(),
                    category: "Currency".into(),
                    quantity: -2,
                    unit_chaos: 2.0,
                    total_chaos: -4.0,
                    icon: String::new(),
                },
            ],
        };
        let run_id = db.insert_run("Covens", "Dwea_Crackhead", &run).unwrap();
        run.id = Some(run_id);
        run.total_chaos = 15956.0;
        db.update_run(run_id, &run).unwrap();
        let loaded_runs = db.load_runs("Covens", 50).unwrap();
        assert_eq!(loaded_runs.len(), 1);
        assert_eq!(loaded_runs[0].id, Some(run_id));
        assert_eq!(loaded_runs[0].loot[0].name, "Uzaza's Valley");
        assert_eq!(loaded_runs[0].loot[1].quantity, -2);
        assert!((loaded_runs[0].total_chaos - 15956.0).abs() < 0.01);

        db.delete_run(run_id).unwrap();
        assert!(db.load_runs("Covens", 50).unwrap().is_empty());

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
                implicit_mods: vec!["+(25-35) to Strength".into()],
                explicit_mods: vec![
                    "+(30-50) to Dexterity".into(),
                    "Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"
                        .into(),
                ],
                flavour_text: "Rivers of power course through your veins.".into(),
                description: String::new(),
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
    }
}
