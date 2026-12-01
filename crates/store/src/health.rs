//! ECG recordings and lab results.

use rusqlite::{OptionalExtension, Row, params};

use crate::types::json_col;
use crate::{Ecg, LabPanel, LabResult, PREFIX_END, Result, Store};

fn ecg_from_row(r: &Row<'_>) -> rusqlite::Result<Ecg> {
    Ok(Ecg {
        recorded_local: r.get(0)?,
        classification: r.get(1)?,
        avg_hr: r.get(2)?,
        source: r.get(3)?,
        device: r.get(4)?,
    })
}

impl Store {
    /// Inserts or overwrites the recording at `recorded_local`.
    pub fn upsert_ecg(&self, e: &Ecg) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO ecg (recorded_local, classification, avg_hr, source, device)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (recorded_local) DO UPDATE SET
                     classification = excluded.classification, avg_hr = excluded.avg_hr,
                     source = excluded.source, device = excluded.device",
            )?
            .execute(params![
                e.recorded_local,
                e.classification,
                e.avg_hr,
                e.source,
                e.device
            ])?;
        Ok(())
    }

    /// The most recent ECG recording.
    pub fn latest_ecg(&self) -> Result<Option<Ecg>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT recorded_local, classification, avg_hr, source, device FROM ecg
                 ORDER BY recorded_local DESC LIMIT 1",
            )?
            .query_row([], ecg_from_row)
            .optional()?)
    }

    /// Recordings with `from <= recorded_local <= to` (`to` matched as a
    /// prefix), oldest first.
    pub fn ecg_range(&self, from: &str, to: &str) -> Result<Vec<Ecg>> {
        let to = format!("{to}{PREFIX_END}");
        let mut stmt = self.conn.prepare_cached(
            "SELECT recorded_local, classification, avg_hr, source, device FROM ecg
             WHERE recorded_local >= ?1 AND recorded_local <= ?2 ORDER BY recorded_local",
        )?;
        let rows = stmt.query_map(params![from, to], ecg_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Inserts or overwrites the `(test_key, collected_on)` result.
    pub fn upsert_lab_result(&self, l: &LabResult) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO lab_result (test_key, collected_on, name, value, unit, ref_low,
                     ref_high, source, ord)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (test_key, collected_on) DO UPDATE SET
                     name = excluded.name, value = excluded.value, unit = excluded.unit,
                     ref_low = excluded.ref_low, ref_high = excluded.ref_high,
                     source = excluded.source, ord = excluded.ord",
            )?
            .execute(params![
                l.test_key,
                l.collected_on,
                l.name,
                l.value,
                l.unit,
                l.ref_low,
                l.ref_high,
                l.source,
                l.ord,
            ])?;
        Ok(())
    }

    /// Inserts or overwrites the panel collected on `collected_on`.
    pub fn upsert_lab_panel(&self, p: &LabPanel) -> Result<()> {
        let notes = serde_json::to_string(&p.notes)?;
        self.conn
            .prepare_cached(
                "INSERT INTO lab_panel (collected_on, source, notes_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT (collected_on) DO UPDATE SET
                     source = excluded.source, notes_json = excluded.notes_json",
            )?
            .execute(params![p.collected_on, p.source, notes])?;
        Ok(())
    }

    /// Every lab result ordered by collection date, then `ord`, then key.
    pub fn lab_results_all(&self) -> Result<Vec<LabResult>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT test_key, collected_on, name, value, unit, ref_low, ref_high, source, ord
             FROM lab_result ORDER BY collected_on, ord, test_key",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LabResult {
                test_key: r.get(0)?,
                collected_on: r.get(1)?,
                name: r.get(2)?,
                value: r.get(3)?,
                unit: r.get(4)?,
                ref_low: r.get(5)?,
                ref_high: r.get(6)?,
                source: r.get(7)?,
                ord: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every lab panel ordered by collection date.
    pub fn lab_panels_all(&self) -> Result<Vec<LabPanel>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT collected_on, source, notes_json FROM lab_panel ORDER BY collected_on",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LabPanel {
                collected_on: r.get(0)?,
                source: r.get(1)?,
                notes: json_col(r, 2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
