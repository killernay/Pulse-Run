//! Clinical lab results imported from check-up reports (JSON transcriptions
//! of the hospital PDF).
//!
//! Import format (one document may hold several collection dates):
//!
//! ```json
//! {
//!   "source": "Example Hospital check-up",
//!   "panels": [
//!     {"collected_on": "2026-11-17",
//!      "notes": ["ECG: Normal sinus rhythm"],
//!      "results": [{"key": "hb", "name": "Hemoglobin", "value": 12.0, "unit": "g/dL",
//!                   "ref_low": 13.4, "ref_high": 16.2}]}
//!   ]
//! }
//! ```
//!
//! `notes`, `ref_low` and `ref_high` are optional. `value` may also be a
//! numeric string.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use store::{LabPanel, LabResult, Store};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabDocument {
    pub source: String,
    pub panels: Vec<PanelDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelDoc {
    pub collected_on: String,
    #[serde(default)]
    pub notes: Option<Vec<Value>>,
    #[serde(default)]
    pub results: Vec<ResultDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultDoc {
    pub key: String,
    pub name: String,
    #[serde(deserialize_with = "number")]
    pub value: f64,
    pub unit: String,
    #[serde(default)]
    pub ref_low: Option<f64>,
    #[serde(default)]
    pub ref_high: Option<f64>,
}

fn number<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<f64, D::Error> {
    match Value::deserialize(d)? {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| serde::de::Error::custom("bad number")),
        Value::String(s) => s.trim().parse().map_err(serde::de::Error::custom),
        other => Err(serde::de::Error::custom(format!(
            "expected a number, got {other}"
        ))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ImportCounts {
    pub panels: usize,
    pub results: usize,
}

/// Parses an import document.
pub fn parse(json: &str) -> Result<LabDocument> {
    Ok(serde_json::from_str(json)?)
}

/// Stores every result (overwriting the same test on the same day) and the
/// panel notes. Display order within a panel is the document order.
pub fn import(store: &Store, doc: &LabDocument) -> Result<ImportCounts> {
    let mut counts = ImportCounts::default();
    for panel in &doc.panels {
        if panel.collected_on.len() != 10 {
            return Err(Error::Invalid(format!(
                "bad collected_on {:?}",
                panel.collected_on
            )));
        }
        for (ord, r) in panel.results.iter().enumerate() {
            store.upsert_lab_result(&LabResult {
                test_key: r.key.clone(),
                collected_on: panel.collected_on.clone(),
                name: r.name.clone(),
                value: r.value,
                unit: r.unit.clone(),
                ref_low: r.ref_low,
                ref_high: r.ref_high,
                source: doc.source.clone(),
                ord: ord as i64,
            })?;
            counts.results += 1;
        }
        if let Some(notes) = panel.notes.as_ref().filter(|n| !n.is_empty()) {
            store.upsert_lab_panel(&LabPanel {
                collected_on: panel.collected_on.clone(),
                source: doc.source.clone(),
                notes: Value::Array(notes.clone()),
            })?;
        }
        counts.panels += 1;
    }
    Ok(counts)
}

/// `"L"` below the reference range, `"H"` above it.
pub fn flag(value: f64, low: Option<f64>, high: Option<f64>) -> Option<&'static str> {
    if low.is_some_and(|l| value < l) {
        Some("L")
    } else if high.is_some_and(|h| value > h) {
        Some("H")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryPoint {
    pub date: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatestResult {
    pub key: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub ref_low: Option<f64>,
    pub ref_high: Option<f64>,
    pub flag: Option<&'static str>,
    pub previous: Option<HistoryPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabSummary {
    pub collected_on: String,
    pub source: String,
    pub notes: Value,
    pub results: Vec<LatestResult>,
    /// Tests measured more than once, oldest first.
    pub history: BTreeMap<String, Vec<HistoryPoint>>,
}

/// Latest check-up: every test with its flag, its previous value and the
/// per-test history. `None` when no labs are stored.
pub fn lab_summary(store: &Store) -> Result<Option<LabSummary>> {
    // Ordered by date, then the report's clinical order.
    let rows = store.lab_results_all()?;
    let Some(latest_day) = rows.iter().map(|r| r.collected_on.clone()).max() else {
        return Ok(None);
    };
    let panel = store
        .lab_panels_all()?
        .into_iter()
        .find(|p| p.collected_on == latest_day);

    let mut history: BTreeMap<String, Vec<HistoryPoint>> = BTreeMap::new();
    for r in &rows {
        history
            .entry(r.test_key.clone())
            .or_default()
            .push(HistoryPoint {
                date: r.collected_on.clone(),
                value: r.value,
            });
    }

    let results = rows
        .iter()
        .filter(|r| r.collected_on == latest_day)
        .map(|r| LatestResult {
            key: r.test_key.clone(),
            name: r.name.clone(),
            value: r.value,
            unit: r.unit.clone(),
            ref_low: r.ref_low,
            ref_high: r.ref_high,
            flag: flag(r.value, r.ref_low, r.ref_high),
            previous: history[&r.test_key]
                .iter()
                .rfind(|h| h.date < latest_day)
                .cloned(),
        })
        .collect();
    let (source, notes) = match panel {
        Some(p) => (p.source, p.notes),
        None => (rows[0].source.clone(), Value::Array(Vec::new())),
    };
    history.retain(|_, v| v.len() > 1);
    Ok(Some(LabSummary {
        collected_on: latest_day,
        source,
        notes,
        results,
        history,
    }))
}
