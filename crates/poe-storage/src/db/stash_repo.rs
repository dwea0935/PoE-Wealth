use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

use super::WealthDb;
use poe_core::models::poe_item::{ItemTooltipData, NormalizedItem, StashTabMeta, TabColour};

impl WealthDb {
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

}
