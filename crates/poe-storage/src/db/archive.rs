use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use rusqlite::Connection;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use poe_core::models::snapshot::{
    ArchivedSnapshotPayload, SnapshotItemDelta, SnapshotPriceDelta,
};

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

pub(super) fn target_archive_tier_for_age(now: DateTime<Utc>, ts: DateTime<Utc>) -> u8 {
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

struct BinWriter {
    buf: Vec<u8>,
}

impl BinWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }
    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn str_entry(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
}

struct BinCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BinCursor<'a> {
    fn new(buf: &'a [u8], start: usize) -> Self {
        Self { buf, pos: start }
    }

    fn take(&mut self, n: usize, label: &str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.buf.len())
            .ok_or_else(|| anyhow::anyhow!("Truncated {label} in archived snapshot"))?;
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4, "u32")?.try_into()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4, "i32")?.try_into()?))
    }

    fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.take(8, "f64")?.try_into()?))
    }

    fn string(&mut self) -> Result<String> {
        let len = self.u32()? as usize;
        let raw = self.take(len, "string entry")?;
        Ok(std::str::from_utf8(raw)
            .context("Invalid UTF-8 in archived snapshot string table")?
            .to_string())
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
            s.strip_prefix(POE_CDN_ICON_PREFIX)
                .map(|rest| format!("\x01{rest}"))
                .unwrap_or_else(|| s.to_string())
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

    let flow_rows: Vec<(u32, u32, u32, i32, f64, f64)> = deltas
        .iter()
        .map(|d| {
            (
                intern(&d.name, false),
                intern(&d.category, false),
                intern(&d.icon, true),
                d.quantity,
                d.unit_chaos,
                d.total_chaos,
            )
        })
        .collect();

    let price_rows: Vec<(u32, u32, u32, u32, f64, f64, f64)> = price_deltas
        .iter()
        .map(|pd| {
            (
                intern(&pd.name, false),
                intern(&pd.category, false),
                intern(&pd.icon, true),
                pd.quantity,
                pd.prev_unit_chaos,
                pd.curr_unit_chaos,
                pd.total_chaos,
            )
        })
        .collect();

    let mut w = BinWriter::with_capacity(
        32 + strings.len() * 24 + flow_rows.len() * 32 + price_rows.len() * 40,
    );
    w.bytes(ARCHIVE_MAGIC_V1);
    w.u32(strings.len() as u32);
    for s in &strings {
        w.str_entry(s);
    }
    w.u32(flow_rows.len() as u32);
    for &(ni, ci, ii, qty, unit_c, total_c) in &flow_rows {
        w.u32(ni);
        w.u32(ci);
        w.u32(ii);
        w.i32(qty);
        w.f64(unit_c);
        w.f64(total_c);
    }
    w.u32(price_rows.len() as u32);
    for &(ni, ci, ii, qty, prev_c, curr_c, total_c) in &price_rows {
        w.u32(ni);
        w.u32(ci);
        w.u32(ii);
        w.u32(qty);
        w.f64(prev_c);
        w.f64(curr_c);
        w.f64(total_c);
    }

    let raw_len = w.buf.len();
    let mut encoder = ZlibEncoder::new(Vec::new(), compression_for_tier(tier));
    encoder
        .write_all(&w.buf)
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
    let mut cur = BinCursor::new(&raw, 4);

    let str_count = cur.u32()? as usize;
    if str_count > 16_384 {
        anyhow::bail!("Excessive string table in archived snapshot ({str_count})");
    }
    let mut strings = Vec::with_capacity(str_count);
    for _ in 0..str_count {
        strings.push(cur.string()?);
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

    let flow_count = cur.u32()? as usize;
    if flow_count > 4_096 {
        anyhow::bail!("Excessive flow rows in archived snapshot ({flow_count})");
    }
    let mut deltas = Vec::with_capacity(flow_count);
    for _ in 0..flow_count {
        let (ni, ci, ii) = (cur.u32()?, cur.u32()?, cur.u32()?);
        deltas.push(SnapshotItemDelta {
            name: resolve_str(ni, false)?,
            category: resolve_str(ci, false)?,
            quantity: cur.i32()?,
            unit_chaos: cur.f64()?,
            total_chaos: cur.f64()?,
            icon: resolve_str(ii, true)?,
        });
    }

    let price_count = cur.u32()? as usize;
    if price_count > 4_096 {
        anyhow::bail!("Excessive price rows in archived snapshot ({price_count})");
    }
    let mut price_deltas = Vec::with_capacity(price_count);
    for _ in 0..price_count {
        let (ni, ci, ii) = (cur.u32()?, cur.u32()?, cur.u32()?);
        price_deltas.push(SnapshotPriceDelta {
            name: resolve_str(ni, false)?,
            category: resolve_str(ci, false)?,
            quantity: cur.u32()?,
            prev_unit_chaos: cur.f64()?,
            curr_unit_chaos: cur.f64()?,
            total_chaos: cur.f64()?,
            icon: resolve_str(ii, true)?,
        });
    }

    Ok(ArchivedSnapshotPayload {
        deltas,
        price_deltas,
    })
}

pub(super) struct ArchiveConns {
    base_db_path: Option<PathBuf>,
    tiers: [Option<Connection>; 3],
}

impl ArchiveConns {
    pub(super) fn new(base_db_path: Option<PathBuf>) -> Self {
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

    pub(super) fn open_for_write(&mut self, tier: u8) -> Result<&mut Connection> {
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

    pub(super) fn open_for_read(&mut self, tier: u8) -> Result<Option<&mut Connection>> {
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

    pub(super) fn clear_and_remove_all(&mut self) {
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
