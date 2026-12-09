use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;

use super::storage::CharacterGearEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetWorthPoint {
    pub timestamp: DateTime<Utc>,
    pub total_chaos: f64,
    pub divine_chaos: f64,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub item_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotItemDelta {
    pub name: String,
    pub category: String,
    /// Positive = gained since previous snapshot; negative = spent/traded/consumed.
    pub quantity: i32,
    pub unit_chaos: f64,
    pub total_chaos: f64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotPriceDelta {
    pub name: String,
    pub category: String,
    /// Quantity held across the snapshot boundary (`prev.quantity`).
    pub quantity: u32,
    pub prev_unit_chaos: f64,
    pub curr_unit_chaos: f64,
    /// Signed total market shift: `(curr_unit_chaos - prev_unit_chaos) * quantity`.
    pub total_chaos: f64,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EconomySnapshot {
    pub id: i64,
    pub timestamp: DateTime<Utc>,
    /// Seconds elapsed since previous snapshot (`0` for the first baseline snapshot).
    pub duration_secs: u64,
    pub total_chaos: f64,
    pub delta_chaos: f64,
    pub divine_chaos: f64,
    pub stash_chaos: f64,
    pub backpack_chaos: f64,
    pub item_count: usize,
    /// `"auto"` or `"manual"`
    pub trigger_kind: String,
    /// Storage tier (`0` = hot `<7d` in `poe-wealth.db`, `1` = `7-30d` in `poe-wealth-7d.db`,
    /// `2` = `30-180d` in `poe-wealth-30d.db`, `3` = `>=180d` in `poe-wealth-180d.db`).
    #[serde(default)]
    pub archive_tier: u8,
    /// Total `Item Flow` row count recorded for this snapshot (known even before archived blob is decompressed).
    #[serde(default)]
    pub flow_count: usize,
    /// Total `Price Changes` row count recorded for this snapshot (known even before archived blob is decompressed).
    #[serde(default)]
    pub price_count: usize,
    /// Physical item stack quantity changes since the previous snapshot (`Item Flow`, top 120).
    pub deltas: Vec<SnapshotItemDelta>,
    /// Held-item unit price shifts since the previous snapshot (`Price Changes`, top 120).
    #[serde(default)]
    pub price_deltas: Vec<SnapshotPriceDelta>,
    /// Character whose equipped build was valued on this snapshot (prevents cross-character switches
    /// from appearing as fake build value losses or gains).
    #[serde(default)]
    pub build_character: String,
    /// Equipped build value (`gear_chaos + gems_chaos`) captured at snapshot time, strictly separate
    /// from liquid Stash `total_chaos` and `delta_chaos`.
    #[serde(default)]
    pub build_chaos: f64,
    #[serde(default)]
    pub build_delta_chaos: f64,
    #[serde(default)]
    pub gear_chaos: f64,
    #[serde(default)]
    pub gems_chaos: f64,
    /// Character gear & gem upgrade/equip/unequip events committed into this global snapshot.
    #[serde(default)]
    pub gear_events: Vec<CharacterGearEvent>,
}

impl EconomySnapshot {
    pub fn to_net_worth_point(&self) -> NetWorthPoint {
        NetWorthPoint {
            timestamp: self.timestamp,
            total_chaos: self.total_chaos,
            divine_chaos: self.divine_chaos,
            stash_chaos: self.stash_chaos,
            backpack_chaos: self.backpack_chaos,
            item_count: self.item_count,
        }
    }

    pub fn effective_flow_count(&self) -> usize {
        if !self.deltas.is_empty() || self.archive_tier == 0 {
            self.deltas.len()
        } else {
            self.flow_count
        }
    }

    pub fn effective_price_count(&self) -> usize {
        if !self.price_deltas.is_empty() || self.archive_tier == 0 {
            self.price_deltas.len()
        } else {
            self.price_count
        }
    }
}

/// Hard memory ceiling on decompressed historical snapshot payloads held simultaneously in RAM.
pub const MAX_ARCHIVED_SNAPSHOT_CACHE: usize = 32;
/// Maximum lightweight 120-byte snapshot summary headers loaded per league (`50,000` ~= 6 MB max).
pub const MAX_LOADED_SNAPSHOT_HEADERS: usize = 50_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchivedSnapshotPayload {
    pub deltas: Vec<SnapshotItemDelta>,
    pub price_deltas: Vec<SnapshotPriceDelta>,
}

/// Bounded 32-slot LRU cache for decompressed historical snapshot detail payloads (`>= 7 days` old),
/// guaranteeing decompressed snapshot memory stays under ~1 MB even when scrolling 3,000+ snapshots.
#[derive(Debug, Clone, Default)]
pub struct SnapshotArchiveLru {
    entries: VecDeque<(i64, Arc<ArchivedSnapshotPayload>)>,
}

impl SnapshotArchiveLru {
    pub fn get(&self, snapshot_id: i64) -> Option<&Arc<ArchivedSnapshotPayload>> {
        self.entries
            .iter()
            .rev()
            .find(|(id, _)| *id == snapshot_id)
            .map(|(_, p)| p)
    }

    pub fn contains(&self, snapshot_id: i64) -> bool {
        self.entries.iter().any(|(id, _)| *id == snapshot_id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn insert(&mut self, snapshot_id: i64, payload: Arc<ArchivedSnapshotPayload>) {
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == snapshot_id) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= MAX_ARCHIVED_SNAPSHOT_CACHE {
            self.entries.pop_front();
        }
        self.entries.push_back((snapshot_id, payload));
    }

    pub fn remove(&mut self, snapshot_id: i64) {
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == snapshot_id) {
            self.entries.remove(pos);
        }
    }
}

#[derive(Debug, Clone)]
pub struct BaselineStack {
    pub name: String,
    pub category: String,
    pub quantity: u32,
    pub unit_chaos: f64,
    pub icon: String,
}

#[derive(Debug, Clone, Default)]
pub struct DbMaintenanceStats {
    pub db_size_bytes: u64,
    pub hot_size_bytes: u64,
    pub archive_size_bytes: u64,
    pub total_snapshots: usize,
    pub archived_snapshots: usize,
    pub total_delta_rows: usize,
    pub promoted_snapshots: usize,
}

pub fn format_grouped_int(val: f64) -> String {
    let rounded = val.round() as i64;
    let neg = rounded < 0;
    let digits = rounded.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn format_signed_grouped_int(val: f64) -> String {
    let rounded = val.round() as i64;
    if rounded > 0 {
        format!("+{}", format_grouped_int(rounded as f64))
    } else if rounded < 0 {
        format_grouped_int(rounded as f64)
    } else {
        "0".to_string()
    }
}
