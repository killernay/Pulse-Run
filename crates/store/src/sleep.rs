use rusqlite::{OptionalExtension, Row, params};

use crate::{Result, SleepNight, SleepStage, Store};

const COLUMNS: &str = "source, night, start_utc, end_utc, total_s, deep_s, light_s, rem_s,
     awake_s, score, avg_hr, avg_hrv";

fn from_row(r: &Row<'_>) -> rusqlite::Result<SleepNight> {
    Ok(SleepNight {
        source: r.get(0)?,
        night: r.get(1)?,
        start_utc: r.get(2)?,
        end_utc: r.get(3)?,
        total_s: r.get(4)?,
        deep_s: r.get(5)?,
        light_s: r.get(6)?,
        rem_s: r.get(7)?,
        awake_s: r.get(8)?,
        score: r.get(9)?,
        avg_hr: r.get(10)?,
        avg_hrv: r.get(11)?,
    })
}

impl Store {
    /// Inserts or overwrites the `(source, night)` summary.
    ///
    /// With `keep_longer`, a stored night whose `total_s` is greater than the
    /// incoming one is left untouched (partial pushes mid-night must not
    /// clobber a complete record). Returns whether the row was written.
    pub fn upsert_sleep_night(&self, n: &SleepNight, keep_longer: bool) -> Result<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "INSERT INTO sleep_night (source, night, start_utc, end_utc, total_s, deep_s,
                     light_s, rem_s, awake_s, score, avg_hr, avg_hrv)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT (source, night) DO UPDATE SET
                     start_utc = excluded.start_utc, end_utc = excluded.end_utc,
                     total_s = excluded.total_s, deep_s = excluded.deep_s,
                     light_s = excluded.light_s, rem_s = excluded.rem_s,
                     awake_s = excluded.awake_s, score = excluded.score,
                     avg_hr = excluded.avg_hr, avg_hrv = excluded.avg_hrv
                 WHERE NOT ?13 OR excluded.total_s >= sleep_night.total_s",
            )?
            .execute(params![
                n.source,
                n.night,
                n.start_utc,
                n.end_utc,
                n.total_s,
                n.deep_s,
                n.light_s,
                n.rem_s,
                n.awake_s,
                n.score,
                n.avg_hr,
                n.avg_hrv,
                keep_longer,
            ])?;
        Ok(changed > 0)
    }

    /// Atomically replaces the stage timeline of one night.
    pub fn replace_sleep_stages(
        &self,
        source: &str,
        night: &str,
        stages: &[SleepStage],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM sleep_stage WHERE source = ?1 AND night = ?2",
            params![source, night],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO sleep_stage (source, night, stage, start_utc, end_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in stages {
                stmt.execute(params![source, night, s.stage, s.start_utc, s.end_utc])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Stages of one night in time order.
    pub fn sleep_stages_for(&self, source: &str, night: &str) -> Result<Vec<SleepStage>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT stage, start_utc, end_utc FROM sleep_stage
             WHERE source = ?1 AND night = ?2 ORDER BY start_utc",
        )?;
        let rows = stmt.query_map(params![source, night], |r| {
            Ok(SleepStage {
                stage: r.get(0)?,
                start_utc: r.get(1)?,
                end_utc: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Most recent night with `night <= on_or_before`, across sources; when
    /// several sources recorded that night, the longest one wins.
    pub fn latest_sleep(&self, on_or_before: &str) -> Result<Option<SleepNight>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM sleep_night WHERE night <= ?1
                 ORDER BY night DESC, total_s DESC, source LIMIT 1"
            ))?
            .query_row(params![on_or_before], from_row)
            .optional()?)
    }

    /// Nights with `from <= night <= to`, ordered by night then source.
    pub fn sleep_nights_range(&self, from: &str, to: &str) -> Result<Vec<SleepNight>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM sleep_night WHERE night >= ?1 AND night <= ?2
             ORDER BY night, source"
        ))?;
        let rows = stmt.query_map(params![from, to], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
