use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::Arc;

use crate::goals::{GoalDetailsPayload, GoalHistoryPoint, TrackedGoal};
use crate::poe_api::{CharacterSummary, ItemTooltipData, NormalizedItem, StashTabMeta, TabColour};
use crate::tracker::{
    BaselineStack, DbMaintenanceStats, EconomySnapshot, NetWorthPoint, SnapshotItemDelta,
    SnapshotPriceDelta,
};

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
            PRAGMA auto_vacuum = INCREMENTAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -8000;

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
                map_hint          TEXT,
                flask_count_hint  INTEGER,
                inventory_id      TEXT NOT NULL,
                source_tab        TEXT NOT NULL,
                icon              TEXT NOT NULL,
                tooltip_json      TEXT,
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
                map_hint          TEXT,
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

            CREATE TABLE IF NOT EXISTS economy_snapshots (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                league          TEXT NOT NULL,
                timestamp       TEXT NOT NULL,
                duration_secs   INTEGER NOT NULL DEFAULT 0,
                total_chaos     REAL NOT NULL,
                delta_chaos     REAL NOT NULL DEFAULT 0.0,
                divine_chaos    REAL NOT NULL,
                stash_chaos     REAL NOT NULL,
                backpack_chaos  REAL NOT NULL,
                item_count      INTEGER NOT NULL,
                trigger_kind    TEXT NOT NULL DEFAULT 'manual'
            );
            CREATE INDEX IF NOT EXISTS idx_econ_snap_league_ts ON economy_snapshots (league, timestamp);

            CREATE TABLE IF NOT EXISTS snapshot_deltas (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                snapshot_id     INTEGER NOT NULL REFERENCES economy_snapshots(id) ON DELETE CASCADE,
                name            TEXT NOT NULL,
                category        TEXT NOT NULL,
                quantity        INTEGER NOT NULL,
                unit_chaos      REAL NOT NULL,
                total_chaos     REAL NOT NULL,
                icon            TEXT NOT NULL DEFAULT '',
                delta_kind      TEXT NOT NULL DEFAULT 'flow',
                prev_unit_chaos REAL NOT NULL DEFAULT 0.0
            );
            CREATE INDEX IF NOT EXISTS idx_snap_deltas_snap ON snapshot_deltas (snapshot_id);

            CREATE TABLE IF NOT EXISTS snapshot_baseline_items (
                league      TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                name        TEXT NOT NULL,
                category    TEXT NOT NULL,
                quantity    INTEGER NOT NULL,
                unit_chaos  REAL NOT NULL,
                icon        TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (league, item_key)
            );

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
            "ALTER TABLE stash_items ADD COLUMN map_hint TEXT",
            "ALTER TABLE stash_items ADD COLUMN tooltip_json TEXT",
            "ALTER TABLE backpack_items ADD COLUMN map_hint TEXT",
            "ALTER TABLE snapshot_deltas ADD COLUMN delta_kind TEXT NOT NULL DEFAULT 'flow'",
            "ALTER TABLE snapshot_deltas ADD COLUMN prev_unit_chaos REAL NOT NULL DEFAULT 0.0",
        ] {
            let _ = conn.execute(ddl, []);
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
                if let Ok(mut ins) = conn.prepare(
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
            }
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
                  map_tier, map_hint, flask_count_hint, inventory_id, source_tab, icon,
                  tooltip_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
            )?;
            for (seq, it) in items.iter().enumerate() {
                let tooltip_json = if it.tooltip.is_empty() {
                    None
                } else {
                    serde_json::to_string(&it.tooltip).ok()
                };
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
                    it.map_hint.as_deref(),
                    it.flask_count_hint.map(|v| v as i64),
                    it.inventory_id,
                    it.source_tab,
                    it.icon,
                    tooltip_json.as_deref(),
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

    pub fn load_tab_item_counts(
        &self,
        league: &str,
    ) -> Result<std::collections::HashMap<String, usize>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT tab_id, COUNT(*) FROM stash_items WHERE league = ?1 GROUP BY tab_id",
        )?;
        let mut out = std::collections::HashMap::new();
        let mut rows = stmt.query(params![league])?;
        while let Some(r) = rows.next()? {
            let tab_id: String = r.get(0)?;
            let count: i64 = r.get(1)?;
            out.insert(tab_id, count.max(0) as usize);
        }
        Ok(out)
    }

    pub fn load_stash_items_for_tabs(
        &self,
        league: &str,
        allowed_tab_ids: Option<&std::collections::HashSet<String>>,
    ) -> Result<Vec<NormalizedItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT tab_id, item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                    corrupted, identified, links, gem_level, gem_quality, map_tier, map_hint,
                    flask_count_hint, inventory_id, source_tab, icon, tooltip_json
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
            let tooltip: ItemTooltipData = r
                .get::<_, Option<String>>(18)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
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
                map_hint: r.get::<_, Option<String>>(13)?,
                flask_count_hint: r.get::<_, Option<i64>>(14)?.map(|v| v.clamp(0, 255) as u8),
                inventory_id: r.get(15)?,
                source_tab: r.get(16)?,
                tab_id,
                icon: r.get(17)?,
                tooltip,
            });
        }
        Ok(out)
    }

    /// Loads the single compact rolling economy baseline map (`item_key -> BaselineStack`)
    /// used strictly to compute item-level diffs for the next snapshot (never grows with history).
    pub fn load_snapshot_baseline(
        &self,
        league: &str,
    ) -> Result<std::collections::HashMap<String, BaselineStack>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT item_key, name, category, quantity, unit_chaos, icon
             FROM snapshot_baseline_items WHERE league = ?1",
        )?;
        let mut out = std::collections::HashMap::new();
        let mut rows = stmt.query(params![league])?;
        while let Some(r) = rows.next()? {
            let key: String = r.get(0)?;
            let name: String = r.get(1)?;
            if crate::poe_api::is_ignored_scroll_name(&name) {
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

    /// Persists one economy snapshot together with ONLY its changed item deltas (capped to top 120).
    pub fn insert_economy_snapshot(
        &self,
        league: &str,
        snap: &EconomySnapshot,
    ) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO economy_snapshots
             (league, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
              stash_chaos, backpack_chaos, item_count, trigger_kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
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
        tx.commit()?;
        Ok(snap_id)
    }

    /// Deletes a snapshot (cascading its deltas) and re-links consecutive `delta_chaos`
    /// and `duration_secs` across surviving snapshots in that league so `Best Gain` and
    /// timeline deltas remain mathematically consistent immediately.
    pub fn delete_economy_snapshot(&self, snapshot_id: i64) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let league: Option<String> = tx
            .query_row(
                "SELECT league FROM economy_snapshots WHERE id = ?1",
                params![snapshot_id],
                |r| r.get(0),
            )
            .ok();
        tx.execute(
            "DELETE FROM economy_snapshots WHERE id = ?1",
            params![snapshot_id],
        )?;
        if let Some(lg) = league {
            let surviving: Vec<(i64, String, f64)> = {
                let mut st = tx.prepare(
                    "SELECT id, timestamp, total_chaos FROM economy_snapshots
                     WHERE league = ?1 ORDER BY timestamp ASC, id ASC",
                )?;
                let mut rows = st.query(params![lg])?;
                let mut acc = Vec::new();
                while let Some(r) = rows.next()? {
                    acc.push((r.get(0)?, r.get(1)?, r.get(2)?));
                }
                acc
            };
            let mut upd = tx.prepare(
                "UPDATE economy_snapshots SET duration_secs = ?2, delta_chaos = ?3 WHERE id = ?1",
            )?;
            let mut prev: Option<(DateTime<Utc>, f64)> = None;
            for (id, ts_s, total_c) in surviving {
                let ts = DateTime::parse_from_rfc3339(&ts_s)
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let (dur, delta) = match prev {
                    Some((pts, pc)) => (
                        ts.signed_duration_since(pts).num_seconds().max(0),
                        total_c - pc,
                    ),
                    None => (0, 0.0),
                };
                upd.execute(params![id, dur, delta])?;
                prev = Some((ts, total_c));
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_economy_snapshots(
        &self,
        league: &str,
        limit: usize,
    ) -> Result<Vec<EconomySnapshot>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                    stash_chaos, backpack_chaos, item_count, trigger_kind
             FROM (
                SELECT id, timestamp, duration_secs, total_chaos, delta_chaos, divine_chaos,
                       stash_chaos, backpack_chaos, item_count, trigger_kind
                FROM economy_snapshots
                WHERE league = ?1
                ORDER BY timestamp DESC, id DESC
                LIMIT ?2
             ) sub
             ORDER BY timestamp ASC, id ASC",
        )?;
        let mut delta_stmt = conn.prepare(
            "SELECT name, category, quantity, unit_chaos, total_chaos, icon, delta_kind, prev_unit_chaos
             FROM snapshot_deltas
             WHERE snapshot_id = ?1
             ORDER BY (total_chaos >= 0) DESC, ABS(total_chaos) DESC",
        )?;

        let mut out = Vec::new();
        let mut rows = stmt.query(params![league, limit as i64])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let ts_s: String = r.get(1)?;
            let timestamp = DateTime::parse_from_rfc3339(&ts_s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let mut deltas = Vec::new();
            let mut price_deltas = Vec::new();
            let mut drows = delta_stmt.query(params![id])?;
            while let Some(dr) = drows.next()? {
                let name: String = dr.get(0)?;
                let category: String = dr.get(1)?;
                let qty: i64 = dr.get(2)?;
                let unit_chaos: f64 = dr.get(3)?;
                let total_chaos: f64 = dr.get(4)?;
                let icon: String = dr.get::<_, Option<String>>(5)?.unwrap_or_default();
                let kind: String = dr
                    .get::<_, Option<String>>(6)?
                    .unwrap_or_else(|| "flow".to_string());
                let prev_unit_chaos: f64 = dr.get::<_, Option<f64>>(7)?.unwrap_or(0.0);
                if kind == "price" {
                    price_deltas.push(SnapshotPriceDelta {
                        name,
                        category,
                        quantity: qty.max(0).min(u32::MAX as i64) as u32,
                        prev_unit_chaos,
                        curr_unit_chaos: unit_chaos,
                        total_chaos,
                        icon,
                    });
                } else {
                    deltas.push(SnapshotItemDelta {
                        name,
                        category,
                        quantity: qty.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        unit_chaos,
                        total_chaos,
                        icon,
                    });
                }
            }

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
                deltas,
                price_deltas,
            });
        }
        Ok(out)
    }

    /// Tiered anti-bloat retention & SQLite compaction so the DB permanently stays < ~2 MB:
    /// - Last 48h: keep every snapshot with full item deltas.
    /// - 2d..14d: keep 1 snapshot per hour (latest in each hour bucket).
    /// - 14d..180d: keep 1 snapshot per day (latest in each day bucket).
    /// - >7d: prune per-item `snapshot_deltas` (keeping chart summary points intact).
    /// - >180d or >1000 rows per league: prune oldest snapshots.
    /// - Reclaims freed pages via `incremental_vacuum` (or full `VACUUM` + WAL truncate when requested).
    pub fn maintain_snapshots(
        &self,
        league: &str,
        now: DateTime<Utc>,
        db_path: Option<&Path>,
        full_vacuum: bool,
    ) -> Result<DbMaintenanceStats> {
        let mut pruned_snapshots = 0usize;
        let mut pruned_deltas = 0usize;

        {
            let mut conn = self.conn.lock();
            let tx = conn.transaction()?;

            // 1. Prune detailed item deltas older than 7 days
            let delta_cutoff = (now - chrono::Duration::days(7)).to_rfc3339();
            pruned_deltas += tx.execute(
                "DELETE FROM snapshot_deltas
                 WHERE snapshot_id IN (
                    SELECT id FROM economy_snapshots
                    WHERE league = ?1 AND timestamp < ?2
                 )",
                params![league, delta_cutoff],
            )?;

            // 2. Load snapshot (id, timestamp) rows to compute tiered retention deletions cleanly
            let all_rows: Vec<(i64, DateTime<Utc>)> = {
                let mut st = tx.prepare(
                    "SELECT id, timestamp FROM economy_snapshots
                     WHERE league = ?1 ORDER BY timestamp ASC, id ASC",
                )?;
                let mut collected = Vec::new();
                let mut rows = st.query(params![league])?;
                while let Some(r) = rows.next()? {
                    let id: i64 = r.get(0)?;
                    let ts_s: String = r.get(1)?;
                    let ts = DateTime::parse_from_rfc3339(&ts_s)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or(now);
                    collected.push((id, ts));
                }
                collected
            };

            let cut_48h = now - chrono::Duration::hours(48);
            let cut_14d = now - chrono::Duration::days(14);
            let cut_180d = now - chrono::Duration::days(180);

            let mut to_delete: Vec<i64> = Vec::new();
            let mut hour_latest: std::collections::HashMap<i64, i64> =
                std::collections::HashMap::new();
            let mut day_latest: std::collections::HashMap<i64, i64> =
                std::collections::HashMap::new();

            for &(id, ts) in &all_rows {
                if ts < cut_180d {
                    to_delete.push(id);
                } else if ts < cut_14d {
                    let day_bucket = ts.timestamp().div_euclid(86_400);
                    if let Some(prev_id) = day_latest.insert(day_bucket, id) {
                        to_delete.push(prev_id);
                    }
                } else if ts < cut_48h {
                    let hour_bucket = ts.timestamp().div_euclid(3_600);
                    if let Some(prev_id) = hour_latest.insert(hour_bucket, id) {
                        to_delete.push(prev_id);
                    }
                }
            }

            if !to_delete.is_empty() {
                let mut del_st =
                    tx.prepare("DELETE FROM economy_snapshots WHERE id = ?1")?;
                for id in &to_delete {
                    pruned_snapshots += del_st.execute(params![id])?;
                }
            }

            // 3. Enforce hard 1,000-row cap per league
            pruned_snapshots += tx.execute(
                "DELETE FROM economy_snapshots
                 WHERE league = ?1
                   AND id NOT IN (
                       SELECT id FROM economy_snapshots
                       WHERE league = ?1
                       ORDER BY id DESC
                       LIMIT 1000
                   )",
                params![league],
            )?;

            // Also trim legacy `net_worth_snapshots` & `runs` if user explicitly compacts DB
            if full_vacuum {
                let _ = tx.execute("DELETE FROM net_worth_snapshots", []);
                let _ = tx.execute("DELETE FROM runs", []);
            }

            tx.commit()?;

            if full_vacuum {
                let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
            } else {
                let _ = conn.execute_batch("PRAGMA incremental_vacuum(64);");
            }
        }

        let mut stats = self.db_stats(league, db_path);
        stats.pruned_snapshots = pruned_snapshots;
        stats.pruned_deltas = pruned_deltas;
        Ok(stats)
    }

    /// Wipes every persisted account table (`characters`, `stash_tabs`, `stash_items`,
    /// `economy_snapshots`, `snapshot_deltas`, `snapshot_baseline_items`, `tracked_goals`, etc.)
    /// when disconnecting an authenticated account to reset the app cleanly back to default state.
    pub fn clear_all_data(&self) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for table in [
            "snapshot_deltas",
            "economy_snapshots",
            "snapshot_baseline_items",
            "run_loot",
            "runs",
            "net_worth_snapshots",
            "backpack_items",
            "stash_items",
            "stash_tabs",
            "characters",
            "tracked_goals",
        ] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.commit()?;
        let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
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
        let total_delta_rows: usize = conn
            .query_row("SELECT COUNT(*) FROM snapshot_deltas", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0)
            .max(0) as usize;
        drop(conn);

        let db_size_bytes = db_path
            .map(|p| {
                let main_sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                let wal_p = Path::new(&format!("{}-wal", p.display())).to_path_buf();
                let wal_sz = std::fs::metadata(wal_p).map(|m| m.len()).unwrap_or(0);
                main_sz + wal_sz
            })
            .unwrap_or(0);

        DbMaintenanceStats {
            db_size_bytes,
            total_snapshots,
            total_delta_rows,
            pruned_snapshots: 0,
            pruned_deltas: 0,
        }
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

    /// One-time migration from earlier JSONL history logs into `economy_snapshots` if empty.
    pub fn migrate_legacy_jsonl(&self, league: &str, nw_jsonl: &Path) {
        let existing = self
            .load_economy_snapshots(league, 1)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !existing {
            if let Ok(raw) = std::fs::read_to_string(nw_jsonl) {
                let mut prev: Option<(DateTime<Utc>, f64)> = None;
                for line in raw.lines() {
                    if let Ok(pt) = serde_json::from_str::<NetWorthPoint>(line) {
                        let (dur, delta) = match prev {
                            Some((pts, pc)) => (
                                pt.timestamp.signed_duration_since(pts).num_seconds().max(0) as u64,
                                pt.total_chaos - pc,
                            ),
                            None => (0, 0.0),
                        };
                        let snap = EconomySnapshot {
                            id: 0,
                            timestamp: pt.timestamp,
                            duration_secs: dur,
                            total_chaos: pt.total_chaos,
                            delta_chaos: delta,
                            divine_chaos: pt.divine_chaos,
                            stash_chaos: pt.stash_chaos,
                            backpack_chaos: pt.backpack_chaos,
                            item_count: pt.item_count,
                            trigger_kind: "manual".to_string(),
                            deltas: Vec::new(),
                            price_deltas: Vec::new(),
                        };
                        let _ = self.insert_economy_snapshot(league, &snap);
                        prev = Some((pt.timestamp, pt.total_chaos));
                    }
                }
            }
        }
    }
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
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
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
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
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
                    deltas: Vec::new(),
                    price_deltas: Vec::new(),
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

        // Verify tiered anti-bloat retention (48h full, 2-14d hourly, 14-180d daily, >7d deltas pruned, >180d dropped)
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
            deltas: vec![SnapshotItemDelta {
                name: "Chaos Orb".into(),
                category: "Currency".into(),
                quantity: 10,
                unit_chaos: 1.0,
                total_chaos: 10.0,
                icon: String::new(),
            }],
            price_deltas: Vec::new(),
        };
        // 3 recent (<48h) -> keep all 3 + deltas
        for m in [30, 20, 10] {
            db.insert_economy_snapshot("RetentionTest", &make_snap(now - chrono::Duration::minutes(m), 100.0))
                .unwrap();
        }
        // 3 snapshots in the same hour 4 days ago -> downsample to 1 (still has delta since <7d)
        let h_base = now - chrono::Duration::days(4);
        let h_aligned = DateTime::from_timestamp((h_base.timestamp() / 3600) * 3600, 0).unwrap();
        for m in [5, 25, 45] {
            db.insert_economy_snapshot("RetentionTest", &make_snap(h_aligned + chrono::Duration::minutes(m), 200.0))
                .unwrap();
        }
        // 2 snapshots in the same day 20 days ago -> downsample to 1 AND deltas pruned (>7d)
        let d_base = now - chrono::Duration::days(20);
        let d_aligned = DateTime::from_timestamp((d_base.timestamp() / 86400) * 86400, 0).unwrap();
        for h in [3, 15] {
            db.insert_economy_snapshot("RetentionTest", &make_snap(d_aligned + chrono::Duration::hours(h), 300.0))
                .unwrap();
        }
        // 1 expired snapshot (>180 days ago) -> deleted completely
        db.insert_economy_snapshot("RetentionTest", &make_snap(now - chrono::Duration::days(200), 50.0))
            .unwrap();

        let stats = db
            .maintain_snapshots("RetentionTest", now, None, false)
            .unwrap();
        assert_eq!(stats.total_snapshots, 5); // 3 recent + 1 hourly + 1 daily
        assert_eq!(stats.pruned_snapshots, 4); // 2 duplicate hourly + 1 duplicate daily + 1 expired
        let kept = db.load_economy_snapshots("RetentionTest", 50).unwrap();
        assert_eq!(kept.len(), 5);
        assert!(kept[0].deltas.is_empty(), "20-day-old snapshot deltas must be pruned");
        assert!(!kept[4].deltas.is_empty(), "Recent snapshot deltas must be preserved");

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

        // Full account disconnect reset clears all persisted tables cleanly
        db.clear_all_data().unwrap();
        assert!(db.load_characters().unwrap().is_empty());
        assert!(db.load_stash_tabs("Covens").unwrap().is_empty());
        assert!(db.load_stash_items_for_tabs("Covens", None).unwrap().is_empty());
        assert!(db.load_economy_snapshots("Covens", 100).unwrap().is_empty());
        assert!(db.load_goals("Covens").unwrap().is_empty());
    }
}
