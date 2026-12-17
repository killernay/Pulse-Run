//! ECG recordings and lab results.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::types::json_col;
use crate::{Ecg, EcgListItem, EcgWaveform, LabPanel, LabResult, PREFIX_END, Result, Store};

fn ecg_from_row(r: &Row<'_>) -> rusqlite::Result<Ecg> {
    Ok(Ecg {
        source: r.get(0)?,
        recorded_local: r.get(1)?,
        classification: r.get(2)?,
        raw_classification: r.get(3)?,
        avg_hr: r.get(4)?,
        device: r.get(5)?,
    })
}

fn put_ecg(conn: &Connection, e: &Ecg) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO ecg (source, recorded_local, classification, raw_classification, avg_hr, device)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (source, recorded_local) DO UPDATE SET
             classification = excluded.classification,
             raw_classification = excluded.raw_classification,
             avg_hr = excluded.avg_hr, device = excluded.device",
    )?
    .execute(params![
        e.source,
        e.recorded_local,
        e.classification,
        e.raw_classification,
        e.avg_hr,
        e.device
    ])?;
    Ok(())
}

fn put_waveform(conn: &Connection, w: &EcgWaveform) -> Result<()> {
    let mut blob = Vec::with_capacity(w.samples.len() * 4);
    for v in &w.samples {
        blob.extend_from_slice(&v.to_le_bytes());
    }
    conn.prepare_cached(
        "INSERT INTO ecg_waveform (source, recorded_local, lead, sample_rate_hz, unit, samples)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (source, recorded_local) DO UPDATE SET
             lead = excluded.lead, sample_rate_hz = excluded.sample_rate_hz,
             unit = excluded.unit, samples = excluded.samples",
    )?
    .execute(params![
        w.source,
        w.recorded_local,
        w.lead,
        w.sample_rate_hz,
        w.unit,
        blob
    ])?;
    Ok(())
}

impl Store {
    /// Inserts or overwrites the recording at `(source, recorded_local)`. A stored waveform is kept.
    pub fn upsert_ecg(&self, e: &Ecg) -> Result<()> {
        put_ecg(&self.conn, e)
    }

    /// Inserts or overwrites the recording and, when given, replaces its waveform, in one
    /// transaction. `None` keeps a waveform stored earlier.
    pub fn upsert_ecg_recording(&self, e: &Ecg, w: Option<&EcgWaveform>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        put_ecg(&tx, e)?;
        if let Some(w) = w {
            put_waveform(&tx, w)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Inserts or replaces the waveform of an already stored recording.
    pub fn upsert_ecg_waveform(&self, w: &EcgWaveform) -> Result<()> {
        put_waveform(&self.conn, w)
    }

    /// The waveform of the `source` recording at `recorded_local`, if one is stored.
    pub fn ecg_waveform(&self, source: &str, recorded_local: &str) -> Result<Option<EcgWaveform>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT source, recorded_local, lead, sample_rate_hz, unit, samples FROM ecg_waveform
                 WHERE source = ?1 AND recorded_local = ?2",
            )?
            .query_row([source, recorded_local], |r| {
                let blob: Vec<u8> = r.get(5)?;
                if !blob.len().is_multiple_of(4) {
                    return Err(rusqlite::Error::FromSqlConversionFailure(
                        5,
                        Type::Blob,
                        "ecg samples are not a whole number of f32".into(),
                    ));
                }
                Ok(EcgWaveform {
                    source: r.get(0)?,
                    recorded_local: r.get(1)?,
                    lead: r.get(2)?,
                    sample_rate_hz: r.get(3)?,
                    unit: r.get(4)?,
                    samples: blob
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b))
                        .collect(),
                })
            })
            .optional()?)
    }

    /// Whether the `source` recording at `recorded_local` already has samples stored.
    pub fn has_ecg_waveform(&self, source: &str, recorded_local: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM ecg_waveform WHERE source = ?1 AND recorded_local = ?2)",
            )?
            .query_row([source, recorded_local], |r| r.get(0))?)
    }

    /// The newest `limit` recordings, newest first, with whether a waveform is stored.
    pub fn ecg_list(&self, limit: usize) -> Result<Vec<EcgListItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.source, e.recorded_local, e.classification, e.device,
                    EXISTS (SELECT 1 FROM ecg_waveform w
                            WHERE w.source = e.source AND w.recorded_local = e.recorded_local)
             FROM ecg e ORDER BY e.recorded_local DESC, e.source LIMIT ?1",
        )?;
        let rows = stmt.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
            Ok(EcgListItem {
                source: r.get(0)?,
                recorded_local: r.get(1)?,
                classification: r.get(2)?,
                device: r.get(3)?,
                has_waveform: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The most recent ECG recording.
    pub fn latest_ecg(&self) -> Result<Option<Ecg>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT source, recorded_local, classification, raw_classification, avg_hr, device FROM ecg
                 ORDER BY recorded_local DESC, source LIMIT 1",
            )?
            .query_row([], ecg_from_row)
            .optional()?)
    }

    /// The `source` recording at exactly `recorded_local`.
    pub fn ecg(&self, source: &str, recorded_local: &str) -> Result<Option<Ecg>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT source, recorded_local, classification, raw_classification, avg_hr, device FROM ecg
                 WHERE source = ?1 AND recorded_local = ?2",
            )?
            .query_row([source, recorded_local], ecg_from_row)
            .optional()?)
    }

    /// Recordings with `from <= recorded_local <= to` (`to` matched as a
    /// prefix), oldest first.
    pub fn ecg_range(&self, from: &str, to: &str) -> Result<Vec<Ecg>> {
        let to = format!("{to}{PREFIX_END}");
        let mut stmt = self.conn.prepare_cached(
            "SELECT source, recorded_local, classification, raw_classification, avg_hr, device FROM ecg
             WHERE recorded_local >= ?1 AND recorded_local <= ?2 ORDER BY recorded_local, source",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_is_deleted_with_its_recording() {
        let s = Store::open_in_memory().unwrap();
        let e = Ecg {
            recorded_local: "2026-11-12T08:00:00".into(),
            classification: "sinusRhythm".into(),
            raw_classification: None,
            avg_hr: None,
            source: "apple".into(),
            device: None,
        };
        let w = EcgWaveform {
            source: e.source.clone(),
            recorded_local: e.recorded_local.clone(),
            lead: "Lead I".into(),
            sample_rate_hz: 512.0,
            unit: "µV".into(),
            samples: vec![1.0, 2.0, 3.0],
        };
        s.upsert_ecg_recording(&e, Some(&w)).unwrap();
        s.conn.execute("DELETE FROM ecg", []).unwrap();
        assert!(
            s.ecg_waveform("apple", &e.recorded_local)
                .unwrap()
                .is_none()
        );
        let n: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM ecg_waveform", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }
}
