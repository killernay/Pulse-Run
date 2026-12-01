//! Pre-exercise Screening submissions and doctor's Clearances. Rows are only
//! appended, so both tables keep the full history.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::json_col;
use crate::{Result, Store};

/// One submitted Screening. `answers` and `outcome` are interpreted by
/// `pulse_core::screening`; the store keeps them as given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Screening {
    pub id: i64,
    /// `YYYY-MM-DD` the answers were submitted.
    pub day: String,
    pub answers: Value,
    /// `none`, `before_vigorous`, `before_any` or `stop_and_see`.
    pub outcome: String,
    /// The profile's conditions when submitted (to notice later edits).
    pub profile_conditions: Value,
    /// Submitted through "report a new symptom".
    pub new_symptom: bool,
    /// ISO UTC timestamp.
    pub recorded_at: String,
}

/// A Screening to record; `id` and `recorded_at` are assigned on insert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewScreening {
    pub day: String,
    pub answers: Value,
    pub outcome: String,
    pub profile_conditions: Value,
    pub new_symptom: bool,
}

/// A doctor's OK to train.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clearance {
    pub id: i64,
    /// `YYYY-MM-DD` of the doctor's OK.
    pub day: String,
    /// Latest Screening when this Clearance was recorded (`None`: there was none).
    pub after_screening_id: Option<i64>,
    /// ISO UTC timestamp.
    pub recorded_at: String,
}

const SCREENING_COLUMNS: &str =
    "id, day, answers_json, outcome, profile_conditions_json, new_symptom, recorded_at";
const CLEARANCE_COLUMNS: &str = "id, day, after_screening_id, recorded_at";

fn screening_from_row(r: &Row<'_>) -> rusqlite::Result<Screening> {
    Ok(Screening {
        id: r.get(0)?,
        day: r.get(1)?,
        answers: json_col(r, 2)?,
        outcome: r.get(3)?,
        profile_conditions: json_col(r, 4)?,
        new_symptom: r.get(5)?,
        recorded_at: r.get(6)?,
    })
}

fn clearance_from_row(r: &Row<'_>) -> rusqlite::Result<Clearance> {
    Ok(Clearance {
        id: r.get(0)?,
        day: r.get(1)?,
        after_screening_id: r.get(2)?,
        recorded_at: r.get(3)?,
    })
}

impl Store {
    /// Appends a submitted Screening and returns its id.
    pub fn insert_screening(&self, s: &NewScreening) -> Result<i64> {
        let answers = serde_json::to_string(&s.answers)?;
        let conditions = serde_json::to_string(&s.profile_conditions)?;
        self.conn
            .prepare_cached(
                "INSERT INTO screening (day, answers_json, outcome, profile_conditions_json,
                     new_symptom, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            )?
            .execute(params![
                s.day,
                answers,
                s.outcome,
                conditions,
                s.new_symptom
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every submitted Screening, oldest first.
    pub fn screenings(&self) -> Result<Vec<Screening>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SCREENING_COLUMNS} FROM screening ORDER BY id"
        ))?;
        let rows = stmt.query_map([], screening_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The most recently submitted Screening.
    pub fn latest_screening(&self) -> Result<Option<Screening>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {SCREENING_COLUMNS} FROM screening ORDER BY id DESC LIMIT 1"
            ))?
            .query_row([], screening_from_row)
            .optional()?)
    }

    /// Appends a Clearance dated `day`, linked to the latest Screening, and returns its id.
    pub fn insert_clearance(&self, day: &str) -> Result<i64> {
        self.conn
            .prepare_cached(
                "INSERT INTO clearance (day, after_screening_id, recorded_at)
                 VALUES (?1, (SELECT MAX(id) FROM screening),
                         strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            )?
            .execute(params![day])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every recorded Clearance, oldest first.
    pub fn clearances(&self) -> Result<Vec<Clearance>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {CLEARANCE_COLUMNS} FROM clearance ORDER BY id"
        ))?;
        let rows = stmt.query_map([], clearance_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The most recently recorded Clearance.
    pub fn latest_clearance(&self) -> Result<Option<Clearance>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {CLEARANCE_COLUMNS} FROM clearance ORDER BY id DESC LIMIT 1"
            ))?
            .query_row([], clearance_from_row)
            .optional()?)
    }
}
