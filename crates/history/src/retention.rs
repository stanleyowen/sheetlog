//! Thins out old versions: all for 30 days, then one a day for a year, then one a month.
use crate::store::History;
use crate::Result;
use chrono::{Local, TimeZone};
use std::collections::HashSet;

const DAY: i64 = 86_400_000;

impl History {
    /// Returns how many versions were removed. Named and latest versions always stay.
    pub fn clean_up(&mut self, now: i64) -> Result<usize> {
        let all: Vec<(i64, i64, i64, bool)> = self
            .db
            .prepare("SELECT id, file_id, saved_at, label IS NOT NULL FROM versions ORDER BY file_id, id DESC")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut kept = HashSet::new();
        let mut latest = None;
        let mut drop = Vec::new();
        for (id, file, saved, named) in all {
            let is_latest = latest.replace(file) != Some(file);
            let age = now - saved;
            if age <= 30 * DAY {
                continue;
            }
            let format = if age <= 365 * DAY { "%Y-%m-%d" } else { "%Y-%m" };
            let period = Local.timestamp_millis_opt(saved).earliest().map(|t| t.format(format).to_string());
            // Going from newest to oldest, the first one in each period is the one to keep.
            let first = kept.insert((file, period));
            if !(first || is_latest || named) {
                drop.push(id);
            }
        }
        if drop.is_empty() {
            return Ok(0);
        }
        let tx = self.db.transaction()?;
        for id in &drop {
            // Checked again in case it was named in the meantime.
            tx.execute("DELETE FROM versions WHERE id = ?1 AND label IS NULL", [id])?;
        }
        tx.commit()?;
        self.sweep()?;
        Ok(drop.len())
    }
}
