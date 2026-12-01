//! Workout templates and the day-by-day training plan.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::types::json_col;
use crate::{PlanDay, Result, Store, WorkoutTemplate};

const TEMPLATE_COLUMNS: &str =
    "key, name, description, steps_json, garmin_workout_id, garmin_description, sport";

fn template_from_row(r: &Row<'_>) -> rusqlite::Result<WorkoutTemplate> {
    Ok(WorkoutTemplate {
        key: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        steps: json_col(r, 3)?,
        garmin_workout_id: r.get(4)?,
        garmin_description: r.get(5)?,
        sport: r.get(6)?,
    })
}

fn plan_day_from_row(r: &Row<'_>) -> rusqlite::Result<PlanDay> {
    Ok(PlanDay {
        day: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        detail: r.get(3)?,
        workout_key: r.get(4)?,
    })
}

fn upsert_day(conn: &Connection, d: &PlanDay) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO plan_day (day, kind, title, detail, workout_key) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (day) DO UPDATE SET
             kind = excluded.kind, title = excluded.title, detail = excluded.detail,
             workout_key = excluded.workout_key",
    )?
    .execute(params![d.day, d.kind, d.title, d.detail, d.workout_key])?;
    Ok(())
}

impl Store {
    /// Inserts or overwrites the template with `key`.
    pub fn upsert_workout_template(&self, t: &WorkoutTemplate) -> Result<()> {
        let steps = serde_json::to_string(&t.steps)?;
        self.conn
            .prepare_cached(
                "INSERT INTO workout_template (key, name, description, steps_json,
                     garmin_workout_id, garmin_description, sport)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (key) DO UPDATE SET
                     name = excluded.name, description = excluded.description,
                     steps_json = excluded.steps_json,
                     garmin_workout_id = excluded.garmin_workout_id,
                     garmin_description = excluded.garmin_description,
                     sport = excluded.sport",
            )?
            .execute(params![
                t.key,
                t.name,
                t.description,
                steps,
                t.garmin_workout_id,
                t.garmin_description,
                t.sport,
            ])?;
        Ok(())
    }

    /// Records the Garmin Connect workout created from template `key`.
    /// Returns `false` when no such template exists.
    pub fn set_garmin_workout(
        &self,
        key: &str,
        garmin_workout_id: Option<i64>,
        garmin_description: Option<&str>,
    ) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE workout_template SET garmin_workout_id = ?2, garmin_description = ?3
             WHERE key = ?1",
            params![key, garmin_workout_id, garmin_description],
        )?;
        Ok(n > 0)
    }

    pub fn workout_template(&self, key: &str) -> Result<Option<WorkoutTemplate>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {TEMPLATE_COLUMNS} FROM workout_template WHERE key = ?1"
            ))?
            .query_row(params![key], template_from_row)
            .optional()?)
    }

    /// All templates ordered by key.
    pub fn workout_templates(&self) -> Result<Vec<WorkoutTemplate>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM workout_template ORDER BY key"
        ))?;
        let rows = stmt.query_map([], template_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Deletes a template. Fails with a foreign-key error while a plan day
    /// still references it. Returns whether a row was deleted.
    pub fn delete_workout_template(&self, key: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM workout_template WHERE key = ?1", params![key])?;
        Ok(n > 0)
    }

    /// Inserts or overwrites one plan day.
    pub fn upsert_plan_day(&self, d: &PlanDay) -> Result<()> {
        upsert_day(&self.conn, d)
    }

    pub fn plan_day(&self, day: &str) -> Result<Option<PlanDay>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT day, kind, title, detail, workout_key FROM plan_day WHERE day = ?1",
            )?
            .query_row(params![day], plan_day_from_row)
            .optional()?)
    }

    /// Plan days with `from <= day <= to`, in date order.
    pub fn plan_range(&self, from: &str, to: &str) -> Result<Vec<PlanDay>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT day, kind, title, detail, workout_key FROM plan_day
             WHERE day >= ?1 AND day <= ?2 ORDER BY day",
        )?;
        let rows = stmt.query_map(params![from, to], plan_day_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_plan_day(&self, day: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM plan_day WHERE day = ?1", params![day])?;
        Ok(n > 0)
    }

    /// Replaces the whole plan with `days` in one transaction; on error
    /// (e.g. an unknown `workout_key`) the previous plan is kept.
    pub fn replace_plan(&self, days: &[PlanDay]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM plan_day", [])?;
        for d in days {
            upsert_day(&tx, d)?;
        }
        tx.commit()?;
        Ok(())
    }
}
