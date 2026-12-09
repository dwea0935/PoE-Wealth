use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::Arc;

use crate::goals::{GoalDetailsPayload, TrackedGoal};
use crate::poe_api::{
    CharacterGearSnapshot, CharacterSummary, ItemTooltipData, NormalizedItem, StashTabMeta,
    TabColour,
};
use crate::tracker::{
    ArchivedSnapshotPayload, BaselineStack, DbMaintenanceStats, EconomySnapshot, NetWorthPoint,
    SnapshotItemDelta, SnapshotPriceDelta,
};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;

/// Persisted user query selections for a single gear item (saved across restarts in SQLite).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearModPref {
    pub id: String,
    pub selected: bool,
    pub exact_roll: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GearQueryPrefs {
    pub include_non_corrupted: bool,
    pub match_base_type: bool,
    pub mods: Vec<GearModPref>,
}

/// User-created virtual PoE 2 stash tab populated via opt-in screenshot import or manual entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2VirtualTab {
    pub id: String,
    pub league: String,
    pub name: String,
    pub tab_kind: String,
    pub sort_order: i64,
    pub included: bool,
    pub last_scanned_at: Option<DateTime<Utc>>,
}

/// Item row persisted inside a user-created PoE 2 virtual stash tab.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2VirtualItem {
    pub id: i64,
    pub tab_id: String,
    pub league: String,
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub icon: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Poe2SnapshotItemEntry {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub unit_exalted: f64,
    pub icon: String,
}

#[derive(Debug, Clone)]
pub struct Poe2SnapshotItemFlow {
    pub name: String,
    pub category: String,
    pub icon: String,
    pub qty_delta: i64,
    pub unit_exalted: f64,
    pub value_delta_exalted: f64,
}

#[derive(Debug, Clone)]
pub struct Poe2Snapshot {
    pub id: i64,
    pub league: String,
    pub timestamp: DateTime<Utc>,
    pub total_exalted: f64,
    pub divine_exalted: f64,
    pub delta_exalted: f64,
    pub item_count: usize,
    pub trigger_kind: String,
    pub items: Vec<Poe2SnapshotItemEntry>,
    pub flows: Vec<Poe2SnapshotItemFlow>,
}

/// Persistent SQLite record tracking historic safe baseline prices and user confirmation/rejection
/// decisions for the Suspicious Price Spike Quarantine Gate.
#[derive(Debug, Clone)]
pub struct PriceSpikeGuardRow {
    pub item_key: String,
    pub item_name: String,
    pub category: String,
    pub safe_unit_chaos: f64,
    /// `"none"`, `"pending"`, `"confirmed"`, or `"rejected"`
    pub decision: String,
    pub decided_chaos: f64,
    pub updated_at: DateTime<Utc>,
}

/// Persistent cost-basis, query-preference, and Trade-estimate record for an equipped character item or gem.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearCostRecord {
    pub item_id: String,
    /// `"gear"` or `"gem"`
    #[serde(default = "default_item_kind")]
    pub item_kind: String,
    pub slot_id: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub icon: String,
    pub paid_amount: Option<f64>,
    /// `None` = pending user prompt, `"baseline"` = seeded on initial sync, `"divine"` / `"chaos"` = recorded purchase,
    /// `"self_found"` = self-found/crafted, `"dismissed"` = skipped.
    pub paid_currency: Option<String>,
    pub paid_chaos: Option<f64>,
    pub replaced_name: Option<String>,
    pub trade_chaos: Option<f64>,
    pub trade_listing_count: u32,
    pub trade_query_url: Option<String>,
    pub trade_note: Option<String>,
    pub ninja_chaos: Option<f64>,
    pub query_prefs: Option<GearQueryPrefs>,
}

fn default_item_kind() -> String {
    "gear".to_string()
}

/// Newly equipped item or gem ID detected on `Sync Char` awaiting a cost-basis answer from the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingGearUpgrade {
    pub item_id: String,
    /// `"gear"` or `"gem"`
    #[serde(default = "default_item_kind")]
    pub item_kind: String,
    pub slot_id: String,
    pub slot_label: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub icon: String,
    pub replaced_name: Option<String>,
}

/// Append-only build upgrade event (equipment or socketed skill gem) detected on `Sync Char`,
/// queued (`snapshot_id = None`) until bound to the next global `economy_snapshots` record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterGearEvent {
    pub id: i64,
    pub league: String,
    pub character_name: String,
    pub timestamp: DateTime<Utc>,
    /// `"upgraded"` | `"equipped"` | `"unequipped"`
    pub event_kind: String,
    /// `"gear"` | `"gem"` | `"viscera"`
    pub item_kind: String,
    pub slot_id: String,
    pub slot_label: String,
    pub new_item_id: String,
    pub new_name: String,
    pub new_base_type: String,
    pub new_frame_type: u8,
    pub new_icon: String,
    pub old_item_id: String,
    pub old_name: String,
    pub old_est_chaos: f64,
    pub new_est_chaos: f64,
    pub paid_chaos: Option<f64>,
    pub paid_currency: Option<String>,
    pub divine_chaos: f64,
    pub snapshot_id: Option<i64>,
}

/// Breakdown of equipped character build value across primary gear, active socketed gems, and Viscera.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct BuildApproxBreakdown {
    pub gear_chaos: f64,
    pub gear_priced: usize,
    pub gear_total: usize,
    pub gems_chaos: f64,
    pub gems_priced: usize,
    pub gems_total: usize,
    #[serde(default)]
    pub viscera_chaos: f64,
    #[serde(default)]
    pub viscera_priced: usize,
    #[serde(default)]
    pub viscera_total: usize,
}

impl BuildApproxBreakdown {
    pub fn total_chaos(self) -> f64 {
        self.gear_chaos + self.gems_chaos + self.viscera_chaos
    }

    pub fn total_priced(self) -> usize {
        self.gear_priced + self.gems_priced + self.viscera_priced
    }

    pub fn total_items(self) -> usize {
        self.gear_total + self.gems_total + self.viscera_total
    }
}

/// Persisted per-snapshot audit entry recording an anomalous or speculative API price that was
/// capped, quarantined, rejected, or reverted so `Snapshots -> Price Changes` stays transparent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SnapshotFilteredSpike {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub raw_unit_chaos: f64,
    pub safe_unit_chaos: f64,
    pub avoided_chaos: f64,
    /// `"vendor_cap"` | `"card_cap"` | `"quarantined"` | `"rejected"` | `"reverted"`
    pub action_kind: String,
    pub reason: String,
    #[serde(default)]
    pub icon: String,
}

const POE_CDN_ICON_PREFIX: &str = "https://web.poecdn.com/gen/image/";
const ARCHIVE_MAGIC_V1: &[u8; 4] = b"PWA1";

/// Computes the companion SQLite archive database path for a given age tier:
/// - Tier 1 (`7..30d`): `poe-wealth-7d.db`
/// - Tier 2 (`30..180d`): `poe-wealth-30d.db`
/// - Tier 3 (`>=180d`): `poe-wealth-180d.db`
pub fn archive_db_path_for_tier(base_db_path: &Path, tier: u8) -> PathBuf {
    let suffix = match tier {
        1 => "7d",
        2 => "30d",
        _ => "180d",
    };
    let parent = base_db_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("poe-wealth");
    let ext = base_db_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("db");
    parent.join(format!("{stem}-{suffix}.{ext}"))
}

fn target_archive_tier_for_age(now: DateTime<Utc>, ts: DateTime<Utc>) -> u8 {
    let age_secs = now.signed_duration_since(ts).num_seconds();
    if age_secs >= 180 * 86_400 {
        3
    } else if age_secs >= 30 * 86_400 {
        2
    } else if age_secs >= 7 * 86_400 {
        1
    } else {
        0
    }
}

fn compression_for_tier(tier: u8) -> Compression {
    match tier {
        1 => Compression::new(3), // 7-30d: fast warm compression
        2 => Compression::new(6), // 30-180d: balanced cold compression
        _ => Compression::best(), // >=180d: maximum level-9 compression
    }
}

/// Encodes `deltas` + `price_deltas` into a compact `PWA1` string-interned binary frame
/// (deduplicating repeated item names, categories, and GGG CDN icon URL prefixes) and compresses
/// it with pure-Rust DEFLATE at the tier's level. Returns `(compressed_blob, raw_frame_bytes)`.
pub fn encode_archived_payload(
    deltas: &[SnapshotItemDelta],
    price_deltas: &[SnapshotPriceDelta],
    tier: u8,
) -> Result<(Vec<u8>, usize)> {
    let mut string_to_idx: HashMap<String, u32> = HashMap::new();
    let mut strings: Vec<String> = Vec::new();
    let mut intern = |s: &str, is_icon: bool| -> u32 {
        let normalized = if is_icon {
            if let Some(rest) = s.strip_prefix(POE_CDN_ICON_PREFIX) {
                format!("\x01{rest}")
            } else {
                s.to_string()
            }
        } else {
            s.to_string()
        };
        if let Some(&idx) = string_to_idx.get(&normalized) {
            idx
        } else {
            let idx = strings.len() as u32;
            strings.push(normalized.clone());
            string_to_idx.insert(normalized, idx);
            idx
        }
    };

    let mut flow_rows: Vec<(u32, u32, u32, i32, f64, f64)> = Vec::with_capacity(deltas.len());
    for d in deltas {
        let ni = intern(&d.name, false);
        let ci = intern(&d.category, false);
        let ii = intern(&d.icon, true);
        flow_rows.push((ni, ci, ii, d.quantity, d.unit_chaos, d.total_chaos));
    }

    let mut price_rows: Vec<(u32, u32, u32, u32, f64, f64, f64)> =
        Vec::with_capacity(price_deltas.len());
    for pd in price_deltas {
        let ni = intern(&pd.name, false);
        let ci = intern(&pd.category, false);
        let ii = intern(&pd.icon, true);
        price_rows.push((
            ni,
            ci,
            ii,
            pd.quantity,
            pd.prev_unit_chaos,
            pd.curr_unit_chaos,
            pd.total_chaos,
        ));
    }

    let mut raw =
        Vec::with_capacity(32 + strings.len() * 24 + flow_rows.len() * 32 + price_rows.len() * 40);
    raw.extend_from_slice(ARCHIVE_MAGIC_V1);
    raw.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    for s in &strings {
        raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
        raw.extend_from_slice(s.as_bytes());
    }
    raw.extend_from_slice(&(flow_rows.len() as u32).to_le_bytes());
    for &(ni, ci, ii, qty, unit_c, total_c) in &flow_rows {
        raw.extend_from_slice(&ni.to_le_bytes());
        raw.extend_from_slice(&ci.to_le_bytes());
        raw.extend_from_slice(&ii.to_le_bytes());
        raw.extend_from_slice(&qty.to_le_bytes());
        raw.extend_from_slice(&unit_c.to_le_bytes());
        raw.extend_from_slice(&total_c.to_le_bytes());
    }
    raw.extend_from_slice(&(price_rows.len() as u32).to_le_bytes());
    for &(ni, ci, ii, qty, prev_c, curr_c, total_c) in &price_rows {
        raw.extend_from_slice(&ni.to_le_bytes());
        raw.extend_from_slice(&ci.to_le_bytes());
        raw.extend_from_slice(&ii.to_le_bytes());
        raw.extend_from_slice(&qty.to_le_bytes());
        raw.extend_from_slice(&prev_c.to_le_bytes());
        raw.extend_from_slice(&curr_c.to_le_bytes());
        raw.extend_from_slice(&total_c.to_le_bytes());
    }

    let raw_len = raw.len();
    let mut encoder = ZlibEncoder::new(Vec::new(), compression_for_tier(tier));
    encoder
        .write_all(&raw)
        .context("Failed compressing archived snapshot payload")?;
    let compressed = encoder
        .finish()
        .context("Failed finalizing compressed snapshot payload")?;
    Ok((compressed, raw_len))
}

/// Decodes a `PWA1` compressed snapshot payload with strict bounds checking and an 8 MiB
/// decompression cap so corrupted bytes can never panic or over-allocate.
pub fn decode_archived_payload(compressed: &[u8]) -> Result<ArchivedSnapshotPayload> {
    let mut raw = Vec::new();
    ZlibDecoder::new(compressed)
        .take(8 * 1024 * 1024)
        .read_to_end(&mut raw)
        .context("Failed decompressing archived snapshot payload")?;

    if raw.len() < 16 || &raw[..4] != ARCHIVE_MAGIC_V1 {
        anyhow::bail!("Unrecognized archived snapshot payload header");
    }
    let mut pos = 4usize;
    let read_u32 = |buf: &[u8], p: &mut usize| -> Result<u32> {
        let end = p
            .checked_add(4)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| anyhow::anyhow!("Truncated u32 in archived snapshot"))?;
        let val = u32::from_le_bytes(buf[*p..end].try_into()?);
        *p = end;
        Ok(val)
    };
    let read_i32 = |buf: &[u8], p: &mut usize| -> Result<i32> {
        let end = p
            .checked_add(4)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| anyhow::anyhow!("Truncated i32 in archived snapshot"))?;
        let val = i32::from_le_bytes(buf[*p..end].try_into()?);
        *p = end;
        Ok(val)
    };
    let read_f64 = |buf: &[u8], p: &mut usize| -> Result<f64> {
        let end = p
            .checked_add(8)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| anyhow::anyhow!("Truncated f64 in archived snapshot"))?;
        let val = f64::from_le_bytes(buf[*p..end].try_into()?);
        *p = end;
        Ok(val)
    };

    let str_count = read_u32(&raw, &mut pos)? as usize;
    if str_count > 16_384 {
        anyhow::bail!("Excessive string table in archived snapshot ({str_count})");
    }
    let mut strings: Vec<String> = Vec::with_capacity(str_count);
    for _ in 0..str_count {
        let slen = read_u32(&raw, &mut pos)? as usize;
        let end = pos
            .checked_add(slen)
            .filter(|&e| e <= raw.len())
            .ok_or_else(|| anyhow::anyhow!("Truncated string entry in archived snapshot"))?;
        let s = std::str::from_utf8(&raw[pos..end])
            .context("Invalid UTF-8 in archived snapshot string table")?
            .to_string();
        pos = end;
        strings.push(s);
    }

    let resolve_str = |idx: u32, is_icon: bool| -> Result<String> {
        let s = strings
            .get(idx as usize)
            .ok_or_else(|| anyhow::anyhow!("String table index {idx} out of bounds"))?;
        if is_icon {
            if let Some(rest) = s.strip_prefix('\x01') {
                return Ok(format!("{POE_CDN_ICON_PREFIX}{rest}"));
            }
        }
        Ok(s.clone())
    };

    let flow_count = read_u32(&raw, &mut pos)? as usize;
    if flow_count > 4_096 {
        anyhow::bail!("Excessive flow rows in archived snapshot ({flow_count})");
    }
    let mut deltas = Vec::with_capacity(flow_count);
    for _ in 0..flow_count {
        let ni = read_u32(&raw, &mut pos)?;
        let ci = read_u32(&raw, &mut pos)?;
        let ii = read_u32(&raw, &mut pos)?;
        let quantity = read_i32(&raw, &mut pos)?;
        let unit_chaos = read_f64(&raw, &mut pos)?;
        let total_chaos = read_f64(&raw, &mut pos)?;
        deltas.push(SnapshotItemDelta {
            name: resolve_str(ni, false)?,
            category: resolve_str(ci, false)?,
            quantity,
            unit_chaos,
            total_chaos,
            icon: resolve_str(ii, true)?,
        });
    }

    let price_count = read_u32(&raw, &mut pos)? as usize;
    if price_count > 4_096 {
        anyhow::bail!("Excessive price rows in archived snapshot ({price_count})");
    }
    let mut price_deltas = Vec::with_capacity(price_count);
    for _ in 0..price_count {
        let ni = read_u32(&raw, &mut pos)?;
        let ci = read_u32(&raw, &mut pos)?;
        let ii = read_u32(&raw, &mut pos)?;
        let quantity = read_u32(&raw, &mut pos)?;
        let prev_unit_chaos = read_f64(&raw, &mut pos)?;
        let curr_unit_chaos = read_f64(&raw, &mut pos)?;
        let total_chaos = read_f64(&raw, &mut pos)?;
        price_deltas.push(SnapshotPriceDelta {
            name: resolve_str(ni, false)?,
            category: resolve_str(ci, false)?,
            quantity,
            prev_unit_chaos,
            curr_unit_chaos,
            total_chaos,
            icon: resolve_str(ii, true)?,
        });
    }

    Ok(ArchivedSnapshotPayload {
        deltas,
        price_deltas,
    })
}

struct ArchiveConns {
    base_db_path: Option<PathBuf>,
    tiers: [Option<Connection>; 3],
}

impl ArchiveConns {
    fn new(base_db_path: Option<PathBuf>) -> Self {
        Self {
            base_db_path,
            tiers: [None, None, None],
        }
    }

    fn init_archive_schema(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA auto_vacuum = INCREMENTAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -2000;

            CREATE TABLE IF NOT EXISTS archived_snapshot_payloads (
                snapshot_id     INTEGER PRIMARY KEY,
                league          TEXT NOT NULL,
                timestamp       TEXT NOT NULL,
                flow_count      INTEGER NOT NULL,
                price_count     INTEGER NOT NULL,
                raw_bytes       INTEGER NOT NULL,
                compressed_blob BLOB NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_arch_snap_league
                ON archived_snapshot_payloads (league);
            ",
        )
        .context("Failed initializing archive SQLite schema")?;
        Ok(())
    }

    fn open_for_write(&mut self, tier: u8) -> Result<&mut Connection> {
        let slot = (tier.clamp(1, 3) - 1) as usize;
        if self.tiers[slot].is_none() {
            let conn = match &self.base_db_path {
                Some(base) => {
                    let p = archive_db_path_for_tier(base, tier);
                    Connection::open(&p).with_context(|| {
                        format!("Failed opening archive SQLite database {}", p.display())
                    })?
                }
                None => Connection::open_in_memory()?,
            };
            Self::init_archive_schema(&conn)?;
            self.tiers[slot] = Some(conn);
        }
        Ok(self.tiers[slot].as_mut().unwrap())
    }

    fn open_for_read(&mut self, tier: u8) -> Result<Option<&mut Connection>> {
        let slot = (tier.clamp(1, 3) - 1) as usize;
        if self.tiers[slot].is_none() {
            match &self.base_db_path {
                Some(base) => {
                    let p = archive_db_path_for_tier(base, tier);
                    if !p.exists() {
                        return Ok(None);
                    }
                    let conn = Connection::open(&p).with_context(|| {
                        format!("Failed opening archive SQLite database {}", p.display())
                    })?;
                    Self::init_archive_schema(&conn)?;
                    self.tiers[slot] = Some(conn);
                }
                None => return Ok(None),
            }
        }
        Ok(self.tiers[slot].as_mut())
    }

    fn clear_and_remove_all(&mut self) {
        for slot in 0..3 {
            if let Some(conn) = self.tiers[slot].take() {
                if self.base_db_path.is_none() {
                    let _ = conn.execute("DELETE FROM archived_snapshot_payloads", []);
                    self.tiers[slot] = Some(conn);
                } else {
                    drop(conn);
                }
            }
        }
        if let Some(ref base) = self.base_db_path {
            for tier in 1..=3 {
                let p = archive_db_path_for_tier(base, tier);
                let _ = std::fs::remove_file(&p);
                let _ = std::fs::remove_file(format!("{}-wal", p.display()));
                let _ = std::fs::remove_file(format!("{}-shm", p.display()));
            }
        }
    }
}

/// Persistent SQLite storage (`~/.config/poe-wealth/poe-wealth.db`, WAL mode) paired with
/// lazy-opened age-tiered compressed archive databases (`poe-wealth-7d.db`, `poe-wealth-30d.db`,
/// and `poe-wealth-180d.db`) so 100% of historical snapshot details remain preserved forever.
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

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn(conn)
    }

    #[cfg(test)]
    fn init_conn(conn: Connection) -> Result<Self> {
        Self::init_conn_with_path(conn, None)
    }

    fn init_conn_with_path(mut conn: Connection, base_db_path: Option<PathBuf>) -> Result<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            PRAGMA auto_vacuum = INCREMENTAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -8000;
            PRAGMA mmap_size = 67108864;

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
            DROP INDEX IF EXISTS idx_stash_items_league;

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
                trigger_kind      TEXT NOT NULL DEFAULT 'manual',
                build_chaos       REAL NOT NULL DEFAULT 0.0,
                build_delta_chaos REAL NOT NULL DEFAULT 0.0,
                gear_chaos        REAL NOT NULL DEFAULT 0.0,
                gems_chaos        REAL NOT NULL DEFAULT 0.0,
                archive_tier      INTEGER NOT NULL DEFAULT 0,
                flow_count        INTEGER NOT NULL DEFAULT 0,
                price_count       INTEGER NOT NULL DEFAULT 0,
                build_character   TEXT NOT NULL DEFAULT ''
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

            CREATE TABLE IF NOT EXISTS price_spike_guards (
                league          TEXT NOT NULL,
                item_key        TEXT NOT NULL,
                item_name       TEXT NOT NULL DEFAULT '',
                category        TEXT NOT NULL DEFAULT '',
                safe_unit_chaos REAL NOT NULL DEFAULT 0.0,
                decision        TEXT NOT NULL DEFAULT 'none',
                decided_chaos   REAL NOT NULL DEFAULT 0.0,
                updated_at      TEXT NOT NULL DEFAULT '',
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
                enchant_mods_json   TEXT NOT NULL DEFAULT '[]',
                implicit_mods_json  TEXT NOT NULL DEFAULT '[]',
                explicit_mods_json  TEXT NOT NULL DEFAULT '[]',
                mutated_mods_json   TEXT NOT NULL DEFAULT '[]',
                sec_descr           TEXT NOT NULL DEFAULT '',
                corrupted           INTEGER NOT NULL DEFAULT 0,
                flavour_text        TEXT NOT NULL DEFAULT '',
                description         TEXT NOT NULL DEFAULT '',
                tooltip_rev         INTEGER NOT NULL DEFAULT 0,
                listing_count       INTEGER NOT NULL DEFAULT 0,
                last_unit_chaos     REAL NOT NULL DEFAULT 0.0,
                history_json        TEXT NOT NULL DEFAULT '[]',
                UNIQUE (league, name, variant)
            );
            DROP INDEX IF EXISTS idx_goals_league;

            CREATE TABLE IF NOT EXISTS character_gear_items (
                league              TEXT NOT NULL,
                character_name      TEXT NOT NULL,
                item_id             TEXT NOT NULL,
                item_kind           TEXT NOT NULL DEFAULT 'gear',
                slot_id             TEXT NOT NULL,
                name                TEXT NOT NULL,
                base_type           TEXT NOT NULL,
                frame_type          INTEGER NOT NULL DEFAULT 0,
                icon                TEXT NOT NULL DEFAULT '',
                currently_equipped  INTEGER NOT NULL DEFAULT 1,
                first_seen_at       TEXT NOT NULL,
                last_seen_at        TEXT NOT NULL,
                paid_amount         REAL,
                paid_currency       TEXT,
                paid_chaos          REAL,
                replaced_name       TEXT,
                trade_chaos         REAL,
                trade_listing_count INTEGER NOT NULL DEFAULT 0,
                trade_query_url     TEXT,
                trade_note          TEXT,
                trade_checked_at    TEXT,
                ninja_chaos         REAL,
                query_prefs_json    TEXT,
                PRIMARY KEY (league, character_name, item_id)
            );
            CREATE INDEX IF NOT EXISTS idx_char_gear_lookup
                ON character_gear_items (league, character_name, currently_equipped);

            CREATE TABLE IF NOT EXISTS character_gear_events (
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
                snapshot_id     INTEGER REFERENCES economy_snapshots(id) ON DELETE SET NULL,
                queued          INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_char_gear_events_lookup
                ON character_gear_events (league, character_name, timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_char_gear_events_league_ts
                ON character_gear_events (league, timestamp DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_char_gear_events_new_item
                ON character_gear_events (league, character_name, new_item_id);
            CREATE INDEX IF NOT EXISTS idx_char_gear_events_snap
                ON character_gear_events (snapshot_id);

            CREATE TABLE IF NOT EXISTS character_equipment_cache (
                league          TEXT NOT NULL,
                character_name  TEXT NOT NULL,
                snapshot_json   TEXT NOT NULL,
                synced_at       TEXT NOT NULL,
                PRIMARY KEY (league, character_name)
            );

            CREATE TABLE IF NOT EXISTS character_manual_viscera (
                league          TEXT NOT NULL,
                character_name  TEXT NOT NULL,
                slot_id         TEXT NOT NULL,
                item_json       TEXT NOT NULL,
                updated_at      TEXT NOT NULL,
                PRIMARY KEY (league, character_name, slot_id)
            );

            CREATE TABLE IF NOT EXISTS poe2_characters (
                league      TEXT NOT NULL,
                name        TEXT NOT NULL,
                class       TEXT NOT NULL,
                level       INTEGER NOT NULL,
                updated_at  TEXT NOT NULL,
                PRIMARY KEY (league, name)
            );

            CREATE TABLE IF NOT EXISTS poe2_stash_tabs (
                id              TEXT PRIMARY KEY,
                league          TEXT NOT NULL,
                name            TEXT NOT NULL,
                tab_kind        TEXT NOT NULL DEFAULT 'Currency',
                sort_order      INTEGER NOT NULL DEFAULT 0,
                included        INTEGER NOT NULL DEFAULT 1,
                last_scanned_at TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_poe2_tabs_league
                ON poe2_stash_tabs (league, sort_order);

            CREATE TABLE IF NOT EXISTS poe2_stash_items (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                tab_id      TEXT NOT NULL REFERENCES poe2_stash_tabs(id) ON DELETE CASCADE,
                league      TEXT NOT NULL,
                name        TEXT NOT NULL,
                category    TEXT NOT NULL DEFAULT 'Currency',
                quantity    INTEGER NOT NULL DEFAULT 1,
                icon        TEXT NOT NULL DEFAULT '',
                confidence  REAL NOT NULL DEFAULT 1.0
            );
            CREATE INDEX IF NOT EXISTS idx_poe2_items_league_tab
                ON poe2_stash_items (league, tab_id);

            CREATE TABLE IF NOT EXISTS poe2_snapshots (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                league          TEXT NOT NULL,
                timestamp       TEXT NOT NULL,
                total_exalted   REAL NOT NULL,
                divine_exalted  REAL NOT NULL,
                delta_exalted   REAL NOT NULL DEFAULT 0.0,
                item_count      INTEGER NOT NULL DEFAULT 0,
                trigger_kind    TEXT NOT NULL DEFAULT 'manual',
                items_json      TEXT NOT NULL DEFAULT '[]'
            );
            CREATE INDEX IF NOT EXISTS idx_poe2_snapshots_league
                ON poe2_snapshots (league, id DESC);

            CREATE TABLE IF NOT EXISTS snapshot_filtered_spikes (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                snapshot_id     INTEGER NOT NULL REFERENCES economy_snapshots(id) ON DELETE CASCADE,
                name            TEXT NOT NULL,
                category        TEXT NOT NULL DEFAULT '',
                quantity        INTEGER NOT NULL DEFAULT 1,
                raw_unit_chaos  REAL NOT NULL,
                safe_unit_chaos REAL NOT NULL,
                avoided_chaos   REAL NOT NULL,
                action_kind     TEXT NOT NULL DEFAULT 'clamped',
                reason          TEXT NOT NULL DEFAULT '',
                icon            TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_snap_filtered_spikes_sid
                ON snapshot_filtered_spikes (snapshot_id);
            ",
        )
        .context("Failed initializing SQLite schema")?;

        const CURRENT_DB_SCHEMA_VERSION: i32 = 1;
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
                 CREATE INDEX IF NOT EXISTS idx_stash_items_league_frame
                    ON stash_items (league, frame_type);",
            )
            .context("Failed creating SQLite indexes")?;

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

    pub fn replace_poe2_characters(&self, chars: &[CharacterSummary]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM poe2_characters", [])?;
        let now = Utc::now().to_rfc3339();
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO poe2_characters (league, name, class, level, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for ch in chars {
                stmt.execute(params![ch.league, ch.name, ch.class, ch.level, now])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_poe2_characters(&self) -> Result<Vec<CharacterSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT league, name, class, level FROM poe2_characters ORDER BY level DESC, name ASC",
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
            tab_kind.trim()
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
        conn.execute(
            "UPDATE poe2_stash_tabs SET name = ?1, tab_kind = ?2 WHERE id = ?3",
            params![name.trim(), tab_kind.trim(), tab_id],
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
            "SELECT id, tab_id, league, name, category, quantity, icon, confidence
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
                    name: r.get(3)?,
                    category: r.get(4)?,
                    quantity: r.get::<_, i64>(5)?.max(0) as u32,
                    icon: r.get(6)?,
                    confidence: r.get::<_, f64>(7)? as f32,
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
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM poe2_stash_items WHERE tab_id = ?1", params![tab_id])?;

        // Merge duplicate item names cleanly inside the same tab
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

        {
            let mut stmt = tx.prepare(
                "INSERT INTO poe2_stash_items (tab_id, league, name, category, quantity, icon, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (name, cat, qty, icon, conf) in &merged {
                stmt.execute(params![
                    tab_id,
                    league,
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

    pub fn upsert_poe2_tab_item(
        &self,
        tab_id: &str,
        league: &str,
        name: &str,
        category: &str,
        quantity: u32,
        icon: &str,
    ) -> Result<()> {
        let clean = name.trim();
        if clean.is_empty() || quantity == 0 {
            return Ok(());
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT id, quantity FROM poe2_stash_items
                 WHERE tab_id = ?1 AND lower(name) = lower(?2) LIMIT 1",
                params![tab_id, clean],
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
                "INSERT INTO poe2_stash_items (tab_id, league, name, category, quantity, icon, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1.0)",
                params![tab_id, league, clean, category, quantity as i64, icon],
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

    pub fn replace_stash_tabs(&self, league: &str, tabs: &[StashTabMeta]) -> Result<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        // Preserve existing last_synced_at timestamps where tab_id matches
        let mut prev_sync: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        {
            let mut q =
                tx.prepare("SELECT tab_id, last_synced_at FROM stash_tabs WHERE league = ?1")?;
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
            let mut stmt = tx.prepare_cached(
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
        let mut stmt = conn.prepare_cached(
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
        if let Some(allowed) = allowed_tab_ids {
            if allowed.is_empty() {
                return Ok(Vec::new());
            }
        }
        let map_row =
            |r: &rusqlite::Row<'_>| -> rusqlite::Result<(NormalizedItem, Option<String>)> {
                let tab_id: String = r.get(0)?;
                let tooltip_raw: Option<String> = r.get(18)?;
                Ok((
                    NormalizedItem {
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
                        tooltip: ItemTooltipData::default(),
                    },
                    tooltip_raw,
                ))
            };

        let raw_items: Vec<(NormalizedItem, Option<String>)> = {
            let conn = self.conn.lock();
            let mut buf = Vec::new();
            if let Some(allowed) = allowed_tab_ids {
                // Seek directly via `PRIMARY KEY (league, tab_id, slot_seq)` per checked tab so
                // unchecked tabs (and their overflow `tooltip_json` pages) are never touched!
                let mut sorted_tabs: Vec<&str> = allowed.iter().map(String::as_str).collect();
                sorted_tabs.sort_unstable();
                let mut stmt = conn.prepare_cached(
                    "SELECT tab_id, item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                            corrupted, identified, links, gem_level, gem_quality, map_tier, map_hint,
                            flask_count_hint, inventory_id, source_tab, icon, tooltip_json
                       FROM stash_items
                      WHERE league = ?1 AND tab_id = ?2
                      ORDER BY slot_seq ASC",
                )?;
                for tid in sorted_tabs {
                    let mut rows = stmt.query(params![league, tid])?;
                    while let Some(r) = rows.next()? {
                        buf.push(map_row(r)?);
                    }
                }
            } else {
                let mut stmt = conn.prepare_cached(
                    "SELECT tab_id, item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                            corrupted, identified, links, gem_level, gem_quality, map_tier, map_hint,
                            flask_count_hint, inventory_id, source_tab, icon, tooltip_json
                       FROM stash_items
                      WHERE league = ?1
                      ORDER BY tab_id ASC, slot_seq ASC",
                )?;
                let mut rows = stmt.query(params![league])?;
                while let Some(r) = rows.next()? {
                    buf.push(map_row(r)?);
                }
            }
            buf
        };

        // Deserialize tooltip JSON strictly outside `self.conn.lock()`
        let out = raw_items
            .into_iter()
            .map(|(mut item, tip_raw)| {
                if let Some(s) = tip_raw {
                    if let Ok(t) = serde_json::from_str::<ItemTooltipData>(&s) {
                        item.tooltip = t;
                    }
                }
                item
            })
            .collect();
        Ok(out)
    }

    /// Loads one sample `NormalizedItem` per distinct Divination Card (`frame_type = 6`) in `league`
    /// without touching or JSON-decoding non-card items across unchecked stash tabs.
    pub fn load_divination_card_samples(
        &self,
        league: &str,
    ) -> Result<std::collections::HashMap<String, NormalizedItem>> {
        let raw_cards: Vec<(NormalizedItem, Option<String>)> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare_cached(
                "SELECT tab_id, item_uid, display_name, base_type, stack_size, frame_type, ilvl,
                        corrupted, identified, links, gem_level, gem_quality, map_tier, map_hint,
                        flask_count_hint, inventory_id, source_tab, icon, tooltip_json
                   FROM stash_items
                  WHERE league = ?1 AND frame_type = 6
                  GROUP BY lower(display_name)",
            )?;
            let mut rows = stmt.query(params![league])?;
            let mut buf = Vec::new();
            while let Some(r) = rows.next()? {
                let tab_id: String = r.get(0)?;
                let tooltip_raw: Option<String> = r.get(18)?;
                buf.push((
                    NormalizedItem {
                        id: r.get(1)?,
                        display_name: r.get(2)?,
                        base_type: r.get(3)?,
                        stack_size: r.get::<_, i64>(4)?.max(1) as u32,
                        frame_type: 6,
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
                        tooltip: ItemTooltipData::default(),
                    },
                    tooltip_raw,
                ));
            }
            buf
        };
        let mut out = std::collections::HashMap::with_capacity(raw_cards.len());
        for (mut item, tip_raw) in raw_cards {
            if let Some(s) = tip_raw {
                if let Ok(t) = serde_json::from_str::<ItemTooltipData>(&s) {
                    item.tooltip = t;
                }
            }
            out.entry(item.display_name.trim().to_ascii_lowercase())
                .or_insert(item);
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
        let mut stmt = conn.prepare_cached(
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

        // 4. Walk chronological excursion across `tail_snaps`
        let mut active_qty = init_qty;
        let mut active_spiked_unit = spiked_unit;
        let mut excursion_open = true;

        let mut hot_deletes: Vec<i64> = Vec::new();
        let mut hot_updates: Vec<(i64, f64, f64, f64)> = Vec::new(); // (row_id, prev_u, curr_u, total_c)
        let mut snap_updates: Vec<(i64, f64, f64, usize, usize)> = Vec::new();
        let mut archive_rewrites: Vec<(u8, i64, usize, usize, usize, Vec<u8>)> = Vec::new();

        for (idx, snap) in tail_snaps.iter().enumerate() {
            if !excursion_open {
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
                            active_qty = (active_qty + r.qty).max(0);
                        }
                        if r.curr_unit > normal_threshold {
                            let fixed_total = (r.qty as f64) * anchor_unit;
                            hot_updates.push((r.row_id, 0.0, anchor_unit, fixed_total));
                        }
                    }
                }
                if is_start {
                    for r in rows.iter().filter(|r| r.kind == "price") {
                        hot_deletes.push(r.row_id);
                        new_price_cnt = new_price_cnt.saturating_sub(1);
                    }
                    let excess =
                        (active_qty.max(0) as f64) * (active_spiked_unit - anchor_unit).max(0.0);
                    new_total = (new_total - excess).max(0.0);
                    new_stash = (new_stash - excess).max(0.0);
                } else if let Some(pr) = rows.iter().find(|r| r.kind == "price") {
                    if pr.curr_unit <= normal_threshold {
                        let net_shift = (pr.qty as f64) * (pr.curr_unit - anchor_unit);
                        if net_shift.abs() < 0.5 {
                            hot_deletes.push(pr.row_id);
                            new_price_cnt = new_price_cnt.saturating_sub(1);
                        } else {
                            hot_updates.push((pr.row_id, anchor_unit, pr.curr_unit, net_shift));
                        }
                        excursion_open = false;
                    } else {
                        active_qty = pr.qty.max(0);
                        active_spiked_unit = pr.curr_unit;
                        hot_deletes.push(pr.row_id);
                        new_price_cnt = new_price_cnt.saturating_sub(1);
                        let excess = (active_qty.max(0) as f64)
                            * (active_spiked_unit - anchor_unit).max(0.0);
                        new_total = (new_total - excess).max(0.0);
                        new_stash = (new_stash - excess).max(0.0);
                    }
                } else if active_qty <= 0 {
                    excursion_open = false;
                } else {
                    let excess = (active_qty as f64) * (active_spiked_unit - anchor_unit).max(0.0);
                    new_total = (new_total - excess).max(0.0);
                    new_stash = (new_stash - excess).max(0.0);
                }
                snap_updates.push((snap.id, new_total, new_stash, new_flow_cnt, new_price_cnt));
            } else if let Some(mut payload) = arch_by_snap.remove(&snap.id) {
                let mut payload_dirty = false;
                for fd in &mut payload.deltas {
                    if fd.name.trim().eq_ignore_ascii_case(&target_lc) {
                        if !is_start {
                            active_qty = (active_qty + fd.quantity as i64).max(0);
                        }
                        if fd.unit_chaos > normal_threshold {
                            fd.unit_chaos = anchor_unit;
                            fd.total_chaos = (fd.quantity as f64) * anchor_unit;
                            payload_dirty = true;
                        }
                    }
                }
                if is_start {
                    let before = payload.price_deltas.len();
                    payload
                        .price_deltas
                        .retain(|d| !d.name.trim().eq_ignore_ascii_case(&target_lc));
                    if payload.price_deltas.len() != before {
                        payload_dirty = true;
                    }
                    let excess =
                        (active_qty.max(0) as f64) * (active_spiked_unit - anchor_unit).max(0.0);
                    new_total = (new_total - excess).max(0.0);
                    new_stash = (new_stash - excess).max(0.0);
                } else if let Some(pos) = payload
                    .price_deltas
                    .iter()
                    .position(|d| d.name.trim().eq_ignore_ascii_case(&target_lc))
                {
                    let curr_u = payload.price_deltas[pos].curr_unit_chaos;
                    let qty = payload.price_deltas[pos].quantity;
                    if curr_u <= normal_threshold {
                        let net_shift = (qty as f64) * (curr_u - anchor_unit);
                        if net_shift.abs() < 0.5 {
                            payload.price_deltas.remove(pos);
                        } else {
                            payload.price_deltas[pos].prev_unit_chaos = anchor_unit;
                            payload.price_deltas[pos].total_chaos = net_shift;
                        }
                        payload_dirty = true;
                        excursion_open = false;
                    } else {
                        active_qty = qty as i64;
                        active_spiked_unit = curr_u;
                        payload.price_deltas.remove(pos);
                        payload_dirty = true;
                        let excess = (active_qty.max(0) as f64)
                            * (active_spiked_unit - anchor_unit).max(0.0);
                        new_total = (new_total - excess).max(0.0);
                        new_stash = (new_stash - excess).max(0.0);
                    }
                } else if active_qty <= 0 {
                    excursion_open = false;
                } else {
                    let excess = (active_qty as f64) * (active_spiked_unit - anchor_unit).max(0.0);
                    new_total = (new_total - excess).max(0.0);
                    new_stash = (new_stash - excess).max(0.0);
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
            } else {
                // Archived header without payload on disk: subtract open excess safely
                if active_qty > 0 {
                    let excess = (active_qty as f64) * (active_spiked_unit - anchor_unit).max(0.0);
                    new_total = (new_total - excess).max(0.0);
                    new_stash = (new_stash - excess).max(0.0);
                    snap_updates.push((snap.id, new_total, new_stash, new_flow_cnt, new_price_cnt));
                }
            }
        }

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
        let prop_json = serde_json::to_string(&payload.properties).unwrap_or_else(|_| "[]".into());
        let ench_json =
            serde_json::to_string(&payload.enchant_mods).unwrap_or_else(|_| "[]".into());
        let imp_json =
            serde_json::to_string(&payload.implicit_mods).unwrap_or_else(|_| "[]".into());
        let exp_json =
            serde_json::to_string(&payload.explicit_mods).unwrap_or_else(|_| "[]".into());
        let mut_json =
            serde_json::to_string(&payload.mutated_mods).unwrap_or_else(|_| "[]".into());
        let hist_json = serde_json::to_string(&payload.history).unwrap_or_else(|_| "[]".into());
        let is_full_refresh = payload.tooltip_rev >= crate::goals::GOAL_TOOLTIP_REV;
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE tracked_goals
             SET icon = CASE WHEN ?2 <> '' THEN ?2 ELSE icon END,
                 base_type = CASE WHEN ?18 <> 0 OR ?3 <> '' THEN ?3 ELSE base_type END,
                 level_required = CASE WHEN ?18 <> 0 THEN ?4 ELSE COALESCE(?4, level_required) END,
                 item_class = ?5,
                 properties_json = CASE WHEN ?18 <> 0 OR ?6 <> '[]' THEN ?6 ELSE properties_json END,
                 enchant_mods_json = CASE WHEN ?18 <> 0 OR ?14 <> '[]' THEN ?14 ELSE enchant_mods_json END,
                 implicit_mods_json = CASE WHEN ?18 <> 0 OR ?7 <> '[]' THEN ?7 ELSE implicit_mods_json END,
                 explicit_mods_json = CASE WHEN ?18 <> 0 OR ?8 <> '[]' THEN ?8 ELSE explicit_mods_json END,
                 mutated_mods_json = CASE WHEN ?18 <> 0 OR ?15 <> '[]' THEN ?15 ELSE mutated_mods_json END,
                 sec_descr = CASE WHEN ?18 <> 0 OR ?16 <> '' THEN ?16 ELSE sec_descr END,
                 corrupted = CASE WHEN ?18 <> 0 THEN ?17 ELSE MAX(corrupted, ?17) END,
                 flavour_text = CASE WHEN ?18 <> 0 OR ?9 <> '' THEN ?9 ELSE flavour_text END,
                 description = CASE WHEN ?18 <> 0 OR ?10 <> '' THEN ?10 ELSE description END,
                 tooltip_rev = MAX(tooltip_rev, ?19),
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
                ench_json,
                mut_json,
                payload.sec_descr,
                if payload.corrupted { 1i64 } else { 0i64 },
                if is_full_refresh { 1i64 } else { 0i64 },
                payload.tooltip_rev as i64,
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

    /// Updates a tracked goal's variant (for example, PoE 2 Mageblood's selected `Mage's Legacy`
    /// affixes). If another goal row already tracks the exact `(league, name, variant)` tuple,
    /// returns that existing goal's ID cleanly instead of violating `UNIQUE(league, name, variant)`.
    pub fn set_goal_variant(&self, id: i64, variant: &str) -> Result<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let Some((league, name)) = tx
            .query_row(
                "SELECT league, name FROM tracked_goals WHERE id = ?1",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .ok()
        else {
            tx.commit()?;
            return Ok(id);
        };
        let clean_var = variant.trim();
        if let Ok(existing_id) = tx.query_row(
            "SELECT id FROM tracked_goals WHERE league = ?1 AND name = ?2 AND variant = ?3 AND id <> ?4",
            params![league, name, clean_var, id],
            |r| r.get::<_, i64>(0),
        ) {
            tx.commit()?;
            return Ok(existing_id);
        }
        tx.execute(
            "UPDATE tracked_goals
             SET variant = ?2, last_unit_chaos = 0.0, listing_count = 0, notified_reached = 0
             WHERE id = ?1",
            params![id, clean_var],
        )?;
        tx.commit()?;
        Ok(id)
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
        struct RawGoalRow {
            id: i64,
            league: String,
            name: String,
            variant: String,
            raw_category: String,
            target_qty: u32,
            is_active_goal: bool,
            notify_on_reach: bool,
            notified_reached: bool,
            added_s: String,
            icon: String,
            base_type: String,
            level_required: Option<u32>,
            item_class: u8,
            prop_json: String,
            imp_json: String,
            exp_json: String,
            flavour_text: String,
            description: String,
            listing_count: u32,
            last_unit_chaos: f64,
            hist_json: String,
            ench_json: String,
            mut_json: String,
            sec_descr: String,
            corrupted: bool,
            tooltip_rev: u32,
        }
        let raw_rows: Vec<RawGoalRow> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare_cached(
                "SELECT id, league, name, variant, raw_category, target_qty, is_active_goal,
                        notify_on_reach, notified_reached, added_at, icon, base_type, level_required,
                        item_class, properties_json, implicit_mods_json, explicit_mods_json,
                        flavour_text, description, listing_count, last_unit_chaos, history_json,
                        enchant_mods_json, mutated_mods_json, sec_descr, corrupted, tooltip_rev
                 FROM tracked_goals
                 WHERE league = ?1
                 ORDER BY is_active_goal DESC, id DESC",
            )?;
            let mapped = stmt
                .query_map(params![league], |r| {
                    Ok(RawGoalRow {
                        id: r.get(0)?,
                        league: r.get(1)?,
                        name: r.get(2)?,
                        variant: r.get(3)?,
                        raw_category: r.get(4)?,
                        target_qty: r.get::<_, i64>(5)?.max(1) as u32,
                        is_active_goal: r.get::<_, i64>(6)? != 0,
                        notify_on_reach: r.get::<_, i64>(7)? != 0,
                        notified_reached: r.get::<_, i64>(8)? != 0,
                        added_s: r.get(9)?,
                        icon: r.get(10)?,
                        base_type: r.get(11)?,
                        level_required: r.get::<_, Option<i64>>(12)?.map(|v| v.max(0) as u32),
                        item_class: r.get::<_, i64>(13)?.clamp(0, 255) as u8,
                        prop_json: r.get(14)?,
                        imp_json: r.get(15)?,
                        exp_json: r.get(16)?,
                        flavour_text: r.get(17)?,
                        description: r.get(18)?,
                        listing_count: r.get::<_, i64>(19)?.max(0) as u32,
                        last_unit_chaos: r.get::<_, f64>(20)?.max(0.0),
                        hist_json: r.get(21)?,
                        ench_json: r.get(22)?,
                        mut_json: r.get(23)?,
                        sec_descr: r.get(24)?,
                        corrupted: r.get::<_, i64>(25)? != 0,
                        tooltip_rev: r.get::<_, i64>(26)?.max(0) as u32,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            mapped
        };

        // Deserialize goal JSON payloads outside `self.conn.lock()`
        Ok(raw_rows
            .into_iter()
            .map(|r| {
                let added_at = DateTime::parse_from_rfc3339(&r.added_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                TrackedGoal {
                    id: r.id,
                    league: r.league,
                    name: r.name,
                    variant: r.variant,
                    raw_category: r.raw_category,
                    target_qty: r.target_qty,
                    is_active_goal: r.is_active_goal,
                    notify_on_reach: r.notify_on_reach,
                    notified_reached: r.notified_reached,
                    added_at,
                    icon: r.icon,
                    base_type: r.base_type,
                    level_required: r.level_required,
                    item_class: r.item_class,
                    properties: serde_json::from_str(&r.prop_json).unwrap_or_default(),
                    enchant_mods: serde_json::from_str(&r.ench_json).unwrap_or_default(),
                    implicit_mods: serde_json::from_str(&r.imp_json).unwrap_or_default(),
                    explicit_mods: serde_json::from_str(&r.exp_json).unwrap_or_default(),
                    mutated_mods: serde_json::from_str(&r.mut_json).unwrap_or_default(),
                    sec_descr: r.sec_descr,
                    corrupted: r.corrupted,
                    flavour_text: r.flavour_text,
                    description: r.description,
                    tooltip_rev: r.tooltip_rev,
                    listing_count: r.listing_count,
                    last_unit_chaos: r.last_unit_chaos,
                    history: serde_json::from_str(&r.hist_json).unwrap_or_default(),
                }
            })
            .collect())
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
            item: &'a crate::poe_api::CharacterItem,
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
                    tx.execute(
                        "INSERT INTO character_gear_events (
                            league, character_name, timestamp, event_kind, item_kind, slot_id,
                            new_item_id, new_name, new_base_type, new_frame_type, new_icon,
                            old_item_id, old_name, old_est_chaos, new_est_chaos,
                            paid_chaos, paid_currency, divine_chaos, snapshot_id, queued
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, NULL, NULL, ?16, NULL, 1)",
                        params![
                            league,
                            character_name,
                            now,
                            ev_kind,
                            entry.item_kind,
                            entry.slot_id,
                            item.id,
                            item.name,
                            item.base_type,
                            item.frame_type as i64,
                            item.icon,
                            old_id,
                            old_name,
                            old_est,
                            old_meta.est_chaos,
                            div_rate,
                        ],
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
                    tx.execute(
                        "INSERT INTO character_gear_events (
                            league, character_name, timestamp, event_kind, item_kind, slot_id,
                            new_item_id, new_name, new_base_type, new_frame_type, new_icon,
                            old_item_id, old_name, old_est_chaos, new_est_chaos,
                            paid_chaos, paid_currency, divine_chaos, snapshot_id, queued
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0.0, NULL, NULL, ?15, NULL, 1)",
                        params![
                            league,
                            character_name,
                            now,
                            ev_kind,
                            entry.item_kind,
                            entry.slot_id,
                            item.id,
                            item.name,
                            item.base_type,
                            item.frame_type as i64,
                            item.icon,
                            old_id,
                            old_name,
                            old_est,
                            div_rate,
                        ],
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
                tx.execute(
                    "INSERT INTO character_gear_events (
                        league, character_name, timestamp, event_kind, item_kind, slot_id,
                        new_item_id, new_name, new_base_type, new_frame_type, new_icon,
                        old_item_id, old_name, old_est_chaos, new_est_chaos,
                        paid_chaos, paid_currency, divine_chaos, snapshot_id, queued
                     ) VALUES (?1, ?2, ?3, 'unequipped', ?4, ?5, '', '', '', 0, '', ?6, ?7, ?8, 0.0, NULL, NULL, ?9, NULL, 1)",
                    params![
                        league,
                        character_name,
                        now,
                        item_kind,
                        slot_id,
                        old_id,
                        old_name,
                        old_est,
                        div_rate,
                    ],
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
                            crate::trade_pricing::friendly_slot_label(&rec.slot_id)
                        )
                    } else if rec.item_kind == "viscera" {
                        format!(
                            "{} · Viscera",
                            crate::trade_pricing::friendly_slot_label(&rec.slot_id)
                        )
                    } else {
                        crate::trade_pricing::friendly_slot_label(&rec.slot_id).to_string()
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
        snap: &crate::poe_api::CharacterGearSnapshot,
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
    ) -> Option<crate::poe_api::CharacterGearSnapshot> {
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
        items: &[crate::poe_api::CharacterItem],
    ) -> Result<Vec<crate::poe_api::CharacterItem>> {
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
    ) -> Result<Vec<crate::poe_api::CharacterItem>> {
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
    ) -> Vec<crate::poe_api::CharacterItem> {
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
        let mut out: Vec<crate::poe_api::CharacterItem> = rows
            .flatten()
            .filter_map(|raw| serde_json::from_str::<crate::poe_api::CharacterItem>(&raw).ok())
            .collect();
        out.sort_by(|a, b| {
            crate::poe_api::viscera_slot_order(&a.inventory_id)
                .cmp(&crate::poe_api::viscera_slot_order(&b.inventory_id))
                .then_with(|| a.name.cmp(&b.name))
        });
        out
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

fn relink_league_snapshots(tx: &rusqlite::Transaction<'_>, league: &str) -> Result<()> {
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

fn row_to_gear_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<CharacterGearEvent> {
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
            crate::trade_pricing::friendly_slot_label(&slot_id)
        )
    } else if item_kind == "viscera" {
        format!(
            "{} · Viscera",
            crate::trade_pricing::friendly_slot_label(&slot_id)
        )
    } else {
        crate::trade_pricing::friendly_slot_label(&slot_id).to_string()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::GoalHistoryPoint;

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
                tooltip_rev: crate::goals::GOAL_TOOLTIP_REV,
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
        use crate::poe_api::CharacterItem;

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

        let db = WealthDb::init_conn(conn).expect("v1.2.3 schema should upgrade cleanly to v1.2.4");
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
        let mut lru = crate::tracker::SnapshotArchiveLru::default();
        for id in 1..=3_000_i64 {
            lru.insert(id, Arc::new(ArchivedSnapshotPayload::default()));
            assert!(lru.len() <= crate::tracker::MAX_ARCHIVED_SNAPSHOT_CACHE);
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
        let char_a_json = r#"{
            "character": {"name": "DweatideBrand", "league": "Covens", "class": "Elementalist", "level": 97},
            "items": [
                {
                    "id": "mb_a",
                    "name": "Mageblood",
                    "typeLine": "Heavy Belt",
                    "baseType": "Heavy Belt",
                    "frameType": 3,
                    "ilvl": 85,
                    "w": 2,
                    "h": 1,
                    "inventoryId": "Belt"
                }
            ]
        }"#;
        let char_b_json = r#"{
            "character": {"name": "TurboblastingRainer", "league": "Covens", "class": "Deadeye", "level": 89},
            "items": [
                {
                    "id": "bow_b",
                    "name": "Storm Scratch",
                    "typeLine": "Spine Bow",
                    "baseType": "Spine Bow",
                    "frameType": 2,
                    "ilvl": 82,
                    "w": 2,
                    "h": 4,
                    "inventoryId": "Weapon"
                }
            ]
        }"#;
        let snap_a =
            crate::poe_api::parse_character_items_response(char_a_json, "DweatideBrand").unwrap();
        let snap_b =
            crate::poe_api::parse_character_items_response(char_b_json, "TurboblastingRainer")
                .unwrap();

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

        let mk_visc = |id: &str, slot: &str, name: &str| crate::poe_api::CharacterItem {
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
            tooltip: crate::poe_api::ItemTooltipData::default(),
            socketed_items: Vec::new(),
        };

        // 1. First sync seeds Viscera baseline with zero upgrade prompts
        let snap1 = crate::poe_api::CharacterGearSnapshot {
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
}
