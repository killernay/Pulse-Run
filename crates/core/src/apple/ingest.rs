//! Incremental Apple Health pushes from the iPhone.
//!
//! Two payload shapes are accepted:
//!
//! 1. Health Auto Export (REST API automation, JSON, Export Version 2):
//!    `{"data": {"metrics": [...], "workouts": [...], "ecg": [...]}}`
//! 2. The free iOS Shortcut:
//!    `{"source": "shortcuts", "resting_hr": "<date>|<value>\n...", "hrv": ..., "walking_hr": ...,
//!    "vo2max": ..., "steps": ..., "sleep": "<start>|<end>|<stage>\n..."}`
//!
//! Metrics are stored as daily values per local date, replacing that day's
//! value, so both senders should cover whole days.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use store::{Activity, Ecg, SleepNight, Store};

use super::{
    Agg, AppleBatch, DailyAgg, NightRecord, SleepSegment, SleepValue, activity_id, local_day,
    local_iso, normalize_unit, parse_ts, sleep_night, sleep_nights, utc_iso, workout_kind,
};
use crate::source::APPLE;
use crate::{Error, Result};

/// Health Auto Export metric name → (metric, unit, aggregation).
pub const HAE_METRICS: &[(&str, &str, &str, Agg)] = &[
    ("resting_heart_rate", "resting_hr", "bpm", Agg::Mean),
    ("heart_rate_variability", "hrv", "ms", Agg::Mean),
    ("walking_heart_rate_average", "walking_hr", "bpm", Agg::Mean),
    ("heart_rate", "heart_rate", "bpm", Agg::Mean),
    ("cardio_recovery", "hr_recovery", "bpm", Agg::Mean),
    ("vo2_max", "vo2max", "ml/kg/min", Agg::Mean),
    ("weight_body_mass", "weight", "kg", Agg::Mean),
    ("blood_oxygen_saturation", "spo2", "percent", Agg::Mean),
    ("respiratory_rate", "respiration", "breaths/min", Agg::Mean),
    ("step_count", "steps", "count", Agg::Sum),
    ("active_energy", "active_energy", "kcal", Agg::Sum),
    ("apple_exercise_time", "exercise_minutes", "min", Agg::Sum),
    (
        "apple_sleeping_wrist_temperature",
        "wrist_temp",
        "degC",
        Agg::Mean,
    ),
    (
        "atrial_fibrillation_burden",
        "afib_burden",
        "fraction",
        Agg::Mean,
    ),
];

/// Shortcut field → (metric, unit, aggregation).
pub const SHORTCUT_METRICS: &[(&str, &str, &str, Agg)] = &[
    ("resting_hr", "resting_hr", "bpm", Agg::Mean),
    ("hrv", "hrv", "ms", Agg::Mean),
    ("walking_hr", "walking_hr", "bpm", Agg::Mean),
    ("vo2max", "vo2max", "ml/kg/min", Agg::Mean),
    ("steps", "steps", "count", Agg::Sum),
];

/// Which sender produced a payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PayloadSource {
    HealthAutoExport,
    Shortcuts,
}

impl PayloadSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HealthAutoExport => "health_auto_export",
            Self::Shortcuts => "shortcuts",
        }
    }
}

/// A parsed push: rows to write plus per-type counts that do not depend on
/// the store (`sleep_nights` is filled in by [`ingest`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub source: PayloadSource,
    pub batch: AppleBatch,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IngestResult {
    pub source: PayloadSource,
    pub counts: BTreeMap<String, usize>,
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::Invalid(msg.into())
}

/// A number or a numeric string (thousands separators allowed).
fn number(v: &Value) -> Result<f64> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| invalid("bad number")),
        Value::String(s) => s
            .trim()
            .replace(',', "")
            .parse()
            .map_err(|_| invalid(format!("not a number: {s:?}"))),
        other => Err(invalid(format!("not a number: {other}"))),
    }
}

/// Python truthiness for the optional fields payloads use.
fn present(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    })
}

fn ts(v: &Value) -> Result<chrono::DateTime<chrono::FixedOffset>> {
    let s = v
        .as_str()
        .ok_or_else(|| invalid(format!("timestamp must be text: {v}")))?;
    parse_ts(s).ok_or_else(|| invalid(format!("bad timestamp {s:?}")))
}

/// `{"qty": 5.1, "units": "km"}` → (5.1, "km").
fn qty(v: Option<&Value>) -> Result<Option<(f64, String)>> {
    match v.and_then(|v| v.get("qty")).filter(|q| !q.is_null()) {
        Some(q) => Ok(Some((
            number(q)?,
            v.and_then(|v| v.get("units"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        ))),
        None => Ok(None),
    }
}

/// Parses either payload shape.
pub fn parse(payload: &Value) -> Result<Parsed> {
    if let Some(data) = payload.get("data").filter(|d| d.is_object()) {
        parse_hae(data)
    } else if payload.get("source").and_then(Value::as_str) == Some("shortcuts") {
        parse_shortcut(payload)
    } else {
        Err(invalid(
            "Unrecognized payload: expected Health Auto Export JSON or a Shortcuts payload",
        ))
    }
}

/// Parses and stores one push. Returns per-type counts of stored days/items.
pub fn ingest(store: &Store, payload: &Value) -> Result<IngestResult> {
    let mut parsed = parse(payload)?;
    let written = parsed.batch.write(store)?;
    if !parsed.batch.nights.is_empty() || parsed.counts.contains_key("sleep_nights") {
        parsed
            .counts
            .insert("sleep_nights".into(), written.sleep_nights);
    }
    Ok(IngestResult {
        source: parsed.source,
        counts: parsed.counts,
    })
}

fn daily_count(agg: &DailyAgg, metric: &str) -> usize {
    agg.cells.keys().filter(|(m, _)| *m == metric).count()
}

fn parse_hae(data: &Value) -> Result<Parsed> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut ignored: std::collections::BTreeSet<String> = Default::default();
    let mut batch = AppleBatch::default();
    let mut agg = DailyAgg::default();
    let empty = Vec::new();
    let list = |key: &str| data.get(key).and_then(Value::as_array).unwrap_or(&empty);

    for metric in list("metrics") {
        let name = metric.get("name").and_then(Value::as_str).unwrap_or("");
        let entries = metric
            .get("data")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        if name == "sleep_analysis" {
            let mut segments = Vec::new();
            for d in entries {
                match d.get("startDate") {
                    Some(start) => {
                        let value = d.get("value").and_then(Value::as_str).unwrap_or("");
                        let end = d
                            .get("endDate")
                            .ok_or_else(|| invalid("sleep entry without endDate"))?;
                        let (start, end) = (ts(start)?, ts(end)?);
                        if let Some(value) = SleepValue::from_name(value) {
                            segments.push(SleepSegment { value, start, end });
                        }
                    }
                    None => batch.nights.extend(sleep_summary(d)?),
                }
            }
            batch.nights.extend(sleep_nights(&segments));
            counts.entry("sleep_nights".into()).or_insert(0);
            continue;
        }
        let Some(&(_, metric_type, unit, how)) = HAE_METRICS.iter().find(|m| m.0 == name) else {
            ignored.insert(name.to_string());
            continue;
        };
        let units = metric.get("units").and_then(Value::as_str).unwrap_or("");
        for d in entries {
            let raw = match d.get("qty") {
                Some(q) => q,
                None => d.get("Avg").unwrap_or(&Value::Null),
            };
            let Some(date) = present(d.get("date")) else {
                continue;
            };
            if raw.is_null() {
                continue;
            }
            let day = local_day(&ts(date)?);
            agg.add(
                metric_type,
                unit,
                how,
                day,
                normalize_unit(metric_type, number(raw)?, units, false),
            );
        }
        counts.insert(metric_type.into(), daily_count(&agg, metric_type));
    }
    batch.metrics = agg.into_metrics();

    for w in list("workouts") {
        batch.activities.push(hae_workout(w)?);
    }
    if !batch.activities.is_empty() {
        counts.insert("workouts".into(), batch.activities.len());
    }
    for e in list("ecg") {
        let start = ts(e.get("start").ok_or_else(|| invalid("ecg without start"))?)?;
        batch.ecgs.push(
            Ecg {
                recorded_local: local_iso(&start),
                classification: e
                    .get("classification")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                raw_classification: None,
                avg_hr: present(e.get("averageHeartRate")).map(number).transpose()?,
                source: APPLE.into(),
                device: e.get("source").and_then(Value::as_str).map(Into::into),
            }
            .into(),
        );
    }
    if !batch.ecgs.is_empty() {
        counts.insert("ecg".into(), batch.ecgs.len());
    }
    if !ignored.is_empty() {
        counts.insert("ignored_metrics".into(), ignored.len());
    }
    Ok(Parsed {
        source: PayloadSource::HealthAutoExport,
        batch,
        counts,
    })
}

/// Health Auto Export with "Summarize Data" on: one entry per night, hours.
fn sleep_summary(entry: &Value) -> Result<Option<NightRecord>> {
    let Some(start) = present(entry.get("sleepStart")).or_else(|| present(entry.get("inBedStart")))
    else {
        return Ok(None);
    };
    let start = ts(start)?;
    let hours = |key: &str| -> Result<f64> {
        present(entry.get(key))
            .map(number)
            .transpose()
            .map(|v| v.unwrap_or(0.0) * 3600.0)
    };
    let total = match present(entry.get("asleep")).or_else(|| present(entry.get("totalSleep"))) {
        Some(v) => number(v)? * 3600.0,
        None => 0.0,
    };
    let end = match present(entry.get("sleepEnd")).or_else(|| present(entry.get("inBedEnd"))) {
        Some(v) => ts(v)?,
        None => start + chrono::Duration::milliseconds((total * 1000.0) as i64),
    };
    Ok(Some(NightRecord {
        night: SleepNight {
            source: APPLE.into(),
            night: sleep_night(&start).format("%Y-%m-%d").to_string(),
            start_utc: utc_iso(&start),
            end_utc: utc_iso(&end),
            total_s: total,
            deep_s: Some(hours("deep")?),
            light_s: Some(hours("core")?),
            rem_s: Some(hours("rem")?),
            awake_s: Some(hours("awake")?),
            score: None,
            avg_hr: None,
            avg_hrv: None,
        },
        stages: None,
    }))
}

fn hae_workout(w: &Value) -> Result<Activity> {
    let start = ts(w
        .get("start")
        .ok_or_else(|| invalid("workout without start"))?)?;
    let meters = qty(w.get("distance"))?.map(|(v, u)| match u.to_lowercase().as_str() {
        "mi" => v * 1609.344,
        "m" => v,
        "yd" => v * 0.9144,
        _ => v * 1000.0,
    });
    let energy = qty(w.get("activeEnergyBurned"))?.map(|(v, u)| {
        if u.eq_ignore_ascii_case("kj") {
            v / 4.184
        } else {
            v
        }
    });
    let hr = w.get("heartRate");
    let avg_hr = match qty(w.get("avgHeartRate"))? {
        Some(v) => Some(v),
        None => qty(hr.and_then(|h| h.get("avg")))?,
    };
    let max_hr = match qty(w.get("maxHeartRate"))? {
        Some(v) => Some(v),
        None => qty(hr.and_then(|h| h.get("max")))?,
    };
    let name = w
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Other")
        .to_string();
    Ok(Activity {
        id: activity_id(&start),
        source: APPLE.into(),
        kind: workout_kind(&name),
        sport_raw: name.clone(),
        name,
        start_local: local_iso(&start),
        start_utc: utc_iso(&start),
        duration_s: Some(
            present(w.get("duration"))
                .map(number)
                .transpose()?
                .unwrap_or(0.0),
        ),
        distance_m: meters,
        avg_hr: avg_hr.map(|v| v.0),
        max_hr: max_hr.map(|v| v.0),
        avg_cadence: qty(w.get("stepCadence"))?.map(|v| v.0),
        calories: energy,
        training_load: None,
        aerobic_te: None,
        detail_fetched_at: None,
    })
}

/// `a|b|c` lines of a Shortcut text field (or list of lines).
fn lines(v: Option<&Value>) -> Vec<Vec<String>> {
    let text = match v {
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('|').map(|p| p.trim().to_string()).collect())
        .collect()
}

fn parse_shortcut(payload: &Value) -> Result<Parsed> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut agg = DailyAgg::default();
    for &(field, metric_type, unit, how) in SHORTCUT_METRICS {
        let mut n = 0;
        for parts in lines(payload.get(field)) {
            if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                let at = parse_ts(&parts[0])
                    .ok_or_else(|| invalid(format!("bad timestamp {:?}", parts[0])))?;
                agg.add(
                    metric_type,
                    unit,
                    how,
                    local_day(&at),
                    number(&Value::String(parts[1].clone()))?,
                );
                n += 1;
            }
        }
        if n > 0 {
            counts.insert(metric_type.into(), daily_count(&agg, metric_type));
        }
    }
    let mut segments = Vec::new();
    let mut unknown = 0;
    for parts in lines(payload.get("sleep")) {
        if parts.len() < 3 {
            continue;
        }
        let Some(value) = SleepValue::from_name(&parts[2]) else {
            unknown += 1;
            continue;
        };
        let start =
            parse_ts(&parts[0]).ok_or_else(|| invalid(format!("bad timestamp {:?}", parts[0])))?;
        let end =
            parse_ts(&parts[1]).ok_or_else(|| invalid(format!("bad timestamp {:?}", parts[1])))?;
        segments.push(SleepSegment { value, start, end });
    }
    let mut batch = AppleBatch {
        metrics: agg.into_metrics(),
        ..Default::default()
    };
    if !segments.is_empty() {
        batch.nights = sleep_nights(&segments);
        counts.insert("sleep_nights".into(), 0);
    }
    if unknown > 0 {
        counts.insert("unknown_sleep_stages".into(), unknown);
    }
    Ok(Parsed {
        source: PayloadSource::Shortcuts,
        batch,
        counts,
    })
}
