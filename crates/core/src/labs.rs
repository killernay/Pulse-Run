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

/// A test the app knows by key: the doctor report looks results up by these keys, the AI
/// extraction maps report rows onto them, and the manual form suggests them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct KnownTest {
    pub key: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    /// Other spellings, compared after [`squash`].
    #[serde(skip)]
    pub aliases: &'static [&'static str],
}

const fn test(
    key: &'static str,
    name: &'static str,
    unit: &'static str,
    aliases: &'static [&'static str],
) -> KnownTest {
    KnownTest {
        key,
        name,
        unit,
        aliases,
    }
}

pub const KNOWN_TESTS: &[KnownTest] = &[
    test("hb", "Hemoglobin", "g/dL", &["hgb", "hemoglobin", "haemoglobin", "ฮีโมโกลบิน"]),
    test("hct", "Hematocrit", "%", &["hematocrit", "haematocrit", "ฮีมาโตคริต"]),
    test("rbc", "RBC", "10^6/µL", &["redbloodcell", "redbloodcells", "เม็ดเลือดแดง"]),
    test("wbc", "WBC", "10^3/µL", &["whitebloodcell", "whitebloodcells", "เม็ดเลือดขาว"]),
    test("platelet", "Platelet count", "10^3/µL", &["plt", "platelets", "plateletcount", "เกล็ดเลือด"]),
    test("mcv", "MCV", "fL", &["meancorpuscularvolume"]),
    test("fbs", "Fasting blood sugar", "mg/dL", &["fpg", "glucose", "fastingglucose", "fastingbloodsugar", "fastingplasmaglucose", "น้ำตาลในเลือด"]),
    test("hba1c", "HbA1c", "%", &["a1c", "glycatedhemoglobin", "ฮีโมโกลบินเอวันซี"]),
    test("cholesterol", "Total cholesterol", "mg/dL", &["chol", "totalcholesterol", "คอเลสเตอรอล", "คอเลสเตอรอลรวม"]),
    test("triglyceride", "Triglyceride", "mg/dL", &["tg", "triglycerides", "ไตรกลีเซอไรด์"]),
    test("hdl", "HDL cholesterol", "mg/dL", &["hdlc", "hdlcholesterol", "เอชดีแอล"]),
    test("ldl", "LDL cholesterol", "mg/dL", &["ldlc", "ldlcholesterol", "directldl", "แอลดีแอล"]),
    test("creatinine", "Creatinine", "mg/dL", &["cr", "crea", "creat", "ครีอะตินิน"]),
    test("egfr", "eGFR", "mL/min/1.73m²", &["gfr", "estimatedgfr"]),
    test("bun", "BUN", "mg/dL", &["bloodureanitrogen", "urea"]),
    test("uric_acid", "Uric acid", "mg/dL", &["uricacid", "กรดยูริก"]),
    test("ast", "AST (SGOT)", "U/L", &["sgot", "astsgot"]),
    test("alt", "ALT (SGPT)", "U/L", &["sgpt", "altsgpt"]),
    test("alp", "ALP", "U/L", &["alkalinephosphatase"]),
    test("tsh", "TSH", "µIU/mL", &["thyroidstimulatinghormone", "ฮอร์โมนกระตุ้นต่อมไทรอยด์"]),
    test("ft4", "Free T4", "ng/dL", &["freet4", "freethyroxine"]),
    test("na", "Sodium", "mmol/L", &["sodium", "โซเดียม"]),
    test("k", "Potassium", "mmol/L", &["potassium", "โพแทสเซียม"]),
    test("mg", "Magnesium", "mg/dL", &["magnesium", "แมกนีเซียม"]),
    test("nt_probnp", "NT-proBNP", "pg/mL", &["ntprobnp", "เอ็นทีโปรบีเอ็นพี"]),
];

/// Lower-case letters and digits only (`"LDL-C"` → `"ldlc"`).
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The known test `s` (a key, name or alias, with or without punctuation) refers to.
pub fn known_test(s: &str) -> Option<&'static KnownTest> {
    let q = squash(s);
    if q.is_empty() {
        return None;
    }
    KNOWN_TESTS.iter().find(|t| {
        squash(t.key) == q || squash(t.name) == q || t.aliases.iter().any(|a| squash(a) == q)
    })
}

/// The storage key for a result: the known test's key when `key` or `name` (or the
/// parenthesised part of a name such as `"ฮีโมโกลบิน (Hemoglobin)"`) names one, otherwise a
/// `snake_case` key made from `key` (or, when empty, the name).
pub fn key_for(key: &str, name: &str) -> String {
    let paren = name
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(inner, _)| inner);
    let outer = name.split('(').next().unwrap_or(name);
    for candidate in [Some(key), Some(name), paren, Some(outer)].into_iter().flatten() {
        if let Some(t) = known_test(candidate) {
            return t.key.to_owned();
        }
    }
    let base = if key.trim().is_empty() { name } else { key };
    let mut slug = String::new();
    for c in base.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug: String = slug.trim_end_matches('_').chars().take(60).collect();
    if slug.is_empty() { "test".to_owned() } else { slug }
}

/// One row the user confirmed in the review table or typed into the manual form.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReviewedRow {
    /// Suggested key (from the AI); empty for manual rows.
    #[serde(default)]
    pub key: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    #[serde(default)]
    pub ref_low: Option<f64>,
    #[serde(default)]
    pub ref_high: Option<f64>,
}

/// Most rows one report may save.
pub const REVIEWED_MAX_ROWS: usize = 200;

/// Saves a reviewed check-up through [`import`] (same tables, so the doctor report and the
/// lab summary read it). Keys come from [`key_for`]; a key used twice in one report gets a
/// `_2`, `_3`… suffix so no row overwrites another.
pub fn import_reviewed(
    store: &Store,
    collected_on: &str,
    source: &str,
    rows: &[ReviewedRow],
) -> Result<ImportCounts> {
    let bad = |m: String| Error::Invalid(m);
    chrono::NaiveDate::parse_from_str(collected_on, "%Y-%m-%d")
        .map_err(|_| bad(format!("bad collected_on {collected_on:?}")))?;
    if rows.is_empty() || rows.len() > REVIEWED_MAX_ROWS {
        return Err(bad(format!("{} rows (1–{REVIEWED_MAX_ROWS} allowed)", rows.len())));
    }
    let source = source.trim();
    if source.is_empty() || source.chars().count() > 120 {
        return Err(bad("source must be 1–120 characters".into()));
    }
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut results = Vec::with_capacity(rows.len());
    for r in rows {
        let name = r.name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(bad(format!("test name {:?}", r.name)));
        }
        let finite = |v: Option<f64>| v.is_none_or(f64::is_finite);
        if !r.value.is_finite() || !finite(r.ref_low) || !finite(r.ref_high) {
            return Err(bad(format!("{name}: value and range must be numbers")));
        }
        let base = key_for(&r.key, name);
        let n = used.entry(base.clone()).or_insert(0);
        *n += 1;
        let key = if *n == 1 { base } else { format!("{base}_{n}") };
        results.push(ResultDoc {
            key,
            name: name.to_owned(),
            value: r.value,
            unit: r.unit.trim().to_owned(),
            ref_low: r.ref_low,
            ref_high: r.ref_high,
        });
    }
    import(
        store,
        &LabDocument {
            source: source.to_owned(),
            panels: vec![PanelDoc {
                collected_on: collected_on.to_owned(),
                notes: None,
                results,
            }],
        },
    )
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
