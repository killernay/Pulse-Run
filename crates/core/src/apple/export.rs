//! Full Apple Health export importer (`export.zip` from Health → Export All
//! Health Data, or its unzipped folder).
//!
//! `export.xml` is streamed (it is often hundreds of MB) and reduced to
//! daily metrics, workouts and sleep nights:
//!
//! - `<Record type="HKQuantityTypeIdentifier…" startDate=… value=… unit=…/>`:
//!   quantity samples, aggregated per local day of `startDate`. Mean metrics
//!   average every sample; sum metrics (steps, energy, exercise minutes) take
//!   the largest per-source daily total, since iPhone and Watch count the same
//!   steps.
//! - `<Record type="HKCategoryTypeIdentifierSleepAnalysis" value="HKCategoryValueSleepAnalysis…"/>`:
//!   sleep segments grouped into nights.
//! - `<Workout workoutActivityType=… duration=… durationUnit=…>` with
//!   `<WorkoutStatistics type=… average=… maximum=… sum=… unit=…/>` children
//!   (and the older `totalDistance`/`totalEnergyBurned` attributes).
//!
//! `electrocardiograms/ecg_*.csv` files contribute ECG recordings: the header lines
//! (`Recorded Date`, `Classification`, `Device`, `Sample Rate`, `Lead`, `Unit`) and the voltage
//! samples (about 15,000 per 30 s recording). Name and Date of Birth are skipped.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Serialize;
use store::{Activity, Ecg, EcgWaveform, Store};

use super::{
    Agg, AppleBatch, DailyAgg, EcgRecording, SleepSegment, SleepValue, WriteCounts, activity_id,
    local_day, local_iso, normalize_unit, parse_ts, sleep_nights, utc_iso, workout_kind,
};
use crate::source::APPLE;
use crate::{Error, Result};

/// HealthKit quantity identifier (without `HKQuantityTypeIdentifier`) →
/// (metric, unit, aggregation).
pub const XML_METRICS: &[(&str, &str, &str, Agg)] = &[
    ("RestingHeartRate", "resting_hr", "bpm", Agg::Mean),
    ("HeartRateVariabilitySDNN", "hrv", "ms", Agg::Mean),
    ("WalkingHeartRateAverage", "walking_hr", "bpm", Agg::Mean),
    ("HeartRate", "heart_rate", "bpm", Agg::Mean),
    (
        "HeartRateRecoveryOneMinute",
        "hr_recovery",
        "bpm",
        Agg::Mean,
    ),
    ("VO2Max", "vo2max", "ml/kg/min", Agg::Mean),
    ("BodyMass", "weight", "kg", Agg::Mean),
    ("OxygenSaturation", "spo2", "percent", Agg::Mean),
    ("RespiratoryRate", "respiration", "breaths/min", Agg::Mean),
    ("StepCount", "steps", "count", Agg::Sum),
    ("ActiveEnergyBurned", "active_energy", "kcal", Agg::Sum),
    ("AppleExerciseTime", "exercise_minutes", "min", Agg::Sum),
    (
        "AppleSleepingWristTemperature",
        "wrist_temp",
        "degC",
        Agg::Mean,
    ),
    (
        "AtrialFibrillationBurden",
        "afib_burden",
        "fraction",
        Agg::Mean,
    ),
    (
        "AppleWalkingSteadiness",
        "walking_steadiness",
        "fraction",
        Agg::Mean,
    ),
];

const QUANTITY_PREFIX: &str = "HKQuantityTypeIdentifier";
const SLEEP_TYPE: &str = "HKCategoryTypeIdentifierSleepAnalysis";
const STAND_TYPE: &str = "HKCategoryTypeIdentifierAppleStandHour";
const STOOD: &str = "HKCategoryValueAppleStandHourStood";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ImportCounts {
    /// `<Record>` elements read.
    pub records: usize,
    #[serde(flatten)]
    pub written: WriteCounts,
}

fn attrs(e: &BytesStart<'_>) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    for a in e.attributes() {
        let a = a.map_err(quick_xml::Error::from)?;
        let key = a.key.as_ref().to_string();
        let value = a.normalized_value(XmlVersion::Implicit1_0)?.into_owned();
        out.insert(key, value);
    }
    Ok(out)
}

fn num(attrs: &HashMap<String, String>, key: &str) -> Option<f64> {
    attrs.get(key).and_then(|v| v.trim().parse().ok())
}

/// Sum metrics: per (metric, day, source) totals, reduced to the max source.
#[derive(Default)]
struct SourceSums {
    cells: HashMap<(&'static str, &'static str, String, String), f64>,
}

impl SourceSums {
    fn reduce_into(self, agg: &mut DailyAgg) {
        let mut best: HashMap<(&'static str, &'static str, String), f64> = HashMap::new();
        for ((metric, unit, day, _source), v) in self.cells {
            let e = best.entry((metric, unit, day)).or_insert(f64::MIN);
            *e = e.max(v);
        }
        for ((metric, unit, day), v) in best {
            agg.add(metric, unit, Agg::Sum, day, v);
        }
    }
}

struct WorkoutBuilder {
    attrs: HashMap<String, String>,
    stats: Vec<HashMap<String, String>>,
}

fn distance_m(value: f64, unit: &str) -> f64 {
    match unit {
        "km" => value * 1000.0,
        "mi" => value * 1609.344,
        "yd" => value * 0.9144,
        "ft" => value * 0.3048,
        _ => value,
    }
}

impl WorkoutBuilder {
    fn stat(&self, suffix: &str) -> Option<&HashMap<String, String>> {
        self.stats
            .iter()
            .find(|s| s.get("type").is_some_and(|t| t.ends_with(suffix)))
    }

    fn build(&self) -> Option<Activity> {
        let a = &self.attrs;
        let start = parse_ts(a.get("startDate")?)?;
        let raw_type = a.get("workoutActivityType").cloned().unwrap_or_default();
        let duration_s =
            num(a, "duration").map(|d| match a.get("durationUnit").map(String::as_str) {
                Some("s" | "sec") => d,
                Some("hr" | "h") => d * 3600.0,
                _ => d * 60.0,
            });
        let distance = num(a, "totalDistance")
            .map(|v| distance_m(v, a.get("totalDistanceUnit").map_or("km", String::as_str)))
            .or_else(|| {
                self.stats
                    .iter()
                    .find(|s| s.get("type").is_some_and(|t| t.contains("Distance")))
                    .and_then(|s| {
                        Some(distance_m(
                            num(s, "sum")?,
                            s.get("unit").map_or("km", String::as_str),
                        ))
                    })
            });
        let energy_kcal = |v: f64, unit: Option<&String>| {
            if unit.is_some_and(|u| u.eq_ignore_ascii_case("kJ")) {
                v / 4.184
            } else {
                v
            }
        };
        let calories = num(a, "totalEnergyBurned")
            .map(|v| energy_kcal(v, a.get("totalEnergyBurnedUnit")))
            .or_else(|| {
                let s = self.stat("ActiveEnergyBurned")?;
                Some(energy_kcal(num(s, "sum")?, s.get("unit")))
            });
        let hr = self.stat("IdentifierHeartRate");
        let steps = self.stat("StepCount").and_then(|s| num(s, "sum"));
        let avg_cadence = match (steps, duration_s) {
            (Some(st), Some(d)) if d > 0.0 => Some(st / (d / 60.0)),
            _ => None,
        };
        let short = raw_type
            .strip_prefix("HKWorkoutActivityType")
            .unwrap_or(&raw_type);
        Some(Activity {
            id: activity_id(&start),
            source: APPLE.into(),
            name: camel_words(short),
            kind: workout_kind(&raw_type),
            sport_raw: raw_type.clone(),
            start_local: local_iso(&start),
            start_utc: utc_iso(&start),
            duration_s,
            distance_m: distance,
            avg_hr: hr.and_then(|s| num(s, "average")),
            max_hr: hr.and_then(|s| num(s, "maximum")),
            avg_cadence,
            calories,
            training_load: None,
            aerobic_te: None,
            detail_fetched_at: None,
        })
    }
}

/// `TraditionalStrengthTraining` → `Traditional Strength Training`.
fn camel_words(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let boundary = i > 0
            && c.is_uppercase()
            && (chars[i - 1].is_lowercase()
                || chars.get(i + 1).is_some_and(|n| n.is_lowercase())
                    && chars[i - 1].is_uppercase());
        if boundary {
            out.push(' ');
        }
        out.push(*c);
    }
    if out.is_empty() { "Other".into() } else { out }
}

/// Streams `export.xml` into store rows.
pub fn parse_export_xml<R: BufRead>(xml: R) -> Result<(AppleBatch, usize)> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::with_capacity(4096);
    let mut agg = DailyAgg::default();
    let mut sums = SourceSums::default();
    let mut sleep: Vec<SleepSegment> = Vec::new();
    let mut activities: Vec<Activity> = Vec::new();
    let mut workout: Option<WorkoutBuilder> = None;
    let mut records = 0usize;

    loop {
        let (e, is_start) = match reader.read_event_into(&mut buf)? {
            Event::Eof => break,
            Event::Start(e) => (e, true),
            Event::Empty(e) => (e, false),
            Event::End(e) => {
                if e.name().as_ref() == "Workout"
                    && let Some(w) = workout.take()
                {
                    activities.extend(w.build());
                }
                buf.clear();
                continue;
            }
            _ => {
                buf.clear();
                continue;
            }
        };
        match e.name().as_ref() {
            "Record" => {
                records += 1;
                let a = attrs(&e)?;
                record(&a, &mut agg, &mut sums, &mut sleep);
            }
            "Workout" => {
                let w = WorkoutBuilder {
                    attrs: attrs(&e)?,
                    stats: Vec::new(),
                };
                if is_start {
                    workout = Some(w);
                } else {
                    activities.extend(w.build());
                }
            }
            "WorkoutStatistics" => {
                if let Some(w) = workout.as_mut() {
                    w.stats.push(attrs(&e)?);
                }
            }
            _ => {}
        }
        buf.clear();
    }
    sums.reduce_into(&mut agg);
    let batch = AppleBatch {
        metrics: agg.into_metrics(),
        nights: sleep_nights(&sleep),
        activities,
        ecgs: Vec::new(),
    };
    Ok((batch, records))
}

fn record(
    a: &HashMap<String, String>,
    agg: &mut DailyAgg,
    sums: &mut SourceSums,
    sleep: &mut Vec<SleepSegment>,
) {
    let Some(kind) = a.get("type") else { return };
    let Some(start) = a.get("startDate").and_then(|s| parse_ts(s)) else {
        return;
    };
    if kind == SLEEP_TYPE {
        let end = a.get("endDate").and_then(|s| parse_ts(s));
        if let (Some(value), Some(end)) = (a.get("value").and_then(|v| SleepValue::from_hk(v)), end)
        {
            sleep.push(SleepSegment { value, start, end });
        }
        return;
    }
    let source = a.get("sourceName").cloned().unwrap_or_default();
    if kind == STAND_TYPE {
        if a.get("value").is_some_and(|v| v == STOOD) {
            *sums
                .cells
                .entry(("stand_hours", "count", local_day(&start), source))
                .or_insert(0.0) += 1.0;
        }
        return;
    }
    let Some(id) = kind.strip_prefix(QUANTITY_PREFIX) else {
        return;
    };
    let Some(&(_, metric, unit, how)) = XML_METRICS.iter().find(|m| m.0 == id) else {
        return;
    };
    let Some(raw) = num(a, "value") else { return };
    let value = normalize_unit(metric, raw, a.get("unit").map_or("", String::as_str), true);
    match how {
        Agg::Mean => agg.add(metric, unit, Agg::Mean, local_day(&start), value),
        Agg::Sum => {
            *sums
                .cells
                .entry((metric, unit, local_day(&start), source))
                .or_insert(0.0) += value;
        }
    }
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    s.strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(s)
}

/// Reads one `electrocardiograms/ecg_*.csv`: the header lines (`Recorded Date`,
/// `Classification`, `Device`, `Sample Rate`, `Lead`, `Unit`) and the voltage samples that
/// follow, one number per line. Name and Date of Birth are never read. Without a readable
/// `Sample Rate` or any sample the recording is kept as a header only.
pub fn parse_ecg_csv(text: &str) -> Option<EcgRecording> {
    let (mut recorded, mut classification, mut device) = (None, None, None);
    let (mut rate, mut lead, mut unit) = (None, None, None);
    let mut samples: Vec<f32> = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((key, value)) = line.split_once(',') else {
            // A bare number is a voltage sample; anything else (blank lines) is skipped.
            if let Ok(v) = unquote(line).parse::<f32>()
                && v.is_finite()
            {
                samples.push(v);
            }
            continue;
        };
        let value = unquote(value);
        match unquote(key) {
            "Recorded Date" => recorded = parse_ts(value),
            "Classification" => classification = Some(value.to_string()),
            "Device" => device = Some(value.to_string()).filter(|d| !d.is_empty()),
            // `512 hertz`
            "Sample Rate" => {
                rate = value
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<f64>().ok())
                    .filter(|r| r.is_finite() && *r > 0.0);
            }
            "Lead" => lead = Some(value.to_string()).filter(|l| !l.is_empty()),
            "Unit" => unit = Some(value.to_string()).filter(|u| !u.is_empty()),
            _ => {}
        }
    }
    let recorded_local = local_iso(&recorded?);
    let waveform = rate
        .filter(|_| !samples.is_empty())
        .map(|sample_rate_hz| EcgWaveform {
            source: APPLE.into(),
            recorded_local: recorded_local.clone(),
            // Apple Watch records Lead I in microvolts.
            lead: lead.unwrap_or_else(|| "Lead I".into()),
            sample_rate_hz,
            unit: unit.unwrap_or_else(|| "µV".into()),
            samples,
        });
    Some(EcgRecording {
        ecg: Ecg {
            recorded_local,
            classification: classification.unwrap_or_default(),
            raw_classification: None,
            avg_hr: None,
            source: APPLE.into(),
            device,
        },
        waveform,
    })
}

fn is_ecg_csv(name: &str) -> bool {
    name.contains("electrocardiograms/") && name.ends_with(".csv")
}

fn read_zip<R: Read + Seek>(reader: R) -> Result<(AppleBatch, usize)> {
    let mut zip = zip::ZipArchive::new(reader)?;
    let names: Vec<String> = zip
        .file_names()
        .map(|n| n.map(|n| n.into_owned()))
        .collect::<Result<_, _>>()?;
    let xml = names
        .iter()
        .find(|n| n.rsplit('/').next() == Some("export.xml"))
        .ok_or_else(|| Error::Invalid("export.zip has no export.xml".into()))?;
    let (mut batch, records) = {
        let entry = zip.by_name(xml)?;
        parse_export_xml(BufReader::with_capacity(1 << 20, entry))?
    };
    for name in names.iter().filter(|n| is_ecg_csv(n)) {
        let mut text = String::new();
        zip.by_name(name)?.read_to_string(&mut text)?;
        batch.ecgs.extend(parse_ecg_csv(&text));
    }
    Ok((batch, records))
}

fn read_folder(dir: &Path) -> Result<(AppleBatch, usize)> {
    let root = [dir.to_path_buf(), dir.join("apple_health_export")]
        .into_iter()
        .find(|d| d.join("export.xml").is_file())
        .ok_or_else(|| Error::Invalid(format!("no export.xml in {}", dir.display())))?;
    read_xml_file(&root.join("export.xml"))
}

fn read_xml_file(path: &Path) -> Result<(AppleBatch, usize)> {
    let (mut batch, records) =
        parse_export_xml(BufReader::with_capacity(1 << 20, File::open(path)?))?;
    let ecg_dir: PathBuf = path.with_file_name("electrocardiograms");
    if ecg_dir.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&ecg_dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "csv"))
            .collect();
        files.sort();
        for f in files {
            batch
                .ecgs
                .extend(parse_ecg_csv(&std::fs::read_to_string(f)?));
        }
    }
    Ok((batch, records))
}

/// Parses an `export.zip`, an unzipped export folder, or an `export.xml` path.
pub fn read_export(path: &Path) -> Result<(AppleBatch, usize)> {
    if path.is_dir() {
        return read_folder(path);
    }
    let mut f = File::open(path)?;
    let mut magic = [0u8; 4];
    let n = f.read(&mut magic)?;
    if n == 4 && magic == *b"PK\x03\x04" {
        f.rewind()?;
        read_zip(BufReader::new(f))
    } else {
        read_xml_file(path)
    }
}

/// Imports a full export into the store.
pub fn import(store: &Store, path: &Path) -> Result<ImportCounts> {
    let (batch, records) = read_export(path)?;
    Ok(ImportCounts {
        records,
        written: batch.write(store)?,
    })
}
