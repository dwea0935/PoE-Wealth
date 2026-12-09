use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::params;

use super::WealthDb;
use poe_core::models::goal::{GoalDetailsPayload, TrackedGoal, GOAL_TOOLTIP_REV};

impl WealthDb {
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
        let is_full_refresh = payload.tooltip_rev >= GOAL_TOOLTIP_REV;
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
        // Hydrate scalar columns into TrackedGoal inside the DB lock and defer the 6 JSON parses
        // until after releasing the mutex, without duplicating a 27-field mirror struct.
        let staged: Vec<(TrackedGoal, [String; 6])> = {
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
                    let added_s: String = r.get(9)?;
                    let added_at = DateTime::parse_from_rfc3339(&added_s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    let goal = TrackedGoal {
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
                        properties: Vec::new(),
                        enchant_mods: Vec::new(),
                        implicit_mods: Vec::new(),
                        explicit_mods: Vec::new(),
                        mutated_mods: Vec::new(),
                        sec_descr: r.get(24)?,
                        corrupted: r.get::<_, i64>(25)? != 0,
                        flavour_text: r.get(17)?,
                        description: r.get(18)?,
                        tooltip_rev: r.get::<_, i64>(26)?.max(0) as u32,
                        listing_count: r.get::<_, i64>(19)?.max(0) as u32,
                        last_unit_chaos: r.get::<_, f64>(20)?.max(0.0),
                        history: Vec::new(),
                    };
                    let jsons: [String; 6] = [
                        r.get(14)?,
                        r.get(22)?,
                        r.get(15)?,
                        r.get(16)?,
                        r.get(23)?,
                        r.get(21)?,
                    ];
                    Ok((goal, jsons))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            mapped
        };

        Ok(staged
            .into_iter()
            .map(|(mut goal, [prop, ench, imp, exp, mut_m, hist])| {
                goal.properties = serde_json::from_str(&prop).unwrap_or_default();
                goal.enchant_mods = serde_json::from_str(&ench).unwrap_or_default();
                goal.implicit_mods = serde_json::from_str(&imp).unwrap_or_default();
                goal.explicit_mods = serde_json::from_str(&exp).unwrap_or_default();
                goal.mutated_mods = serde_json::from_str(&mut_m).unwrap_or_default();
                goal.history = serde_json::from_str(&hist).unwrap_or_default();
                goal
            })
            .collect())
    }

}
