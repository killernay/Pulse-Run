//! Apple Health data: incremental pushes from the iPhone ([`ingest`]: Health
//! Auto Export JSON and the iOS Shortcut payload) and the full `export.zip`
//! ([`export`]). Both produce an [`AppleBatch`] of store rows; writing it
//! never replaces a stored night with a shorter one.

pub mod export;
pub mod ingest;

use std::collections::{BTreeMap, HashMap};

use chrono::{
    DateTime, Duration, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc,
};
use serde::Serialize;
use store::{Activity, ActivityKind, Ecg, EcgWaveform, MetricDaily, SleepNight, SleepStage, Store};

use crate::Result;
use crate::source::APPLE;

/// Timestamp format of export.xml and Health Auto Export.
pub const TS_FMT: &str = "%Y-%m-%d %H:%M:%S %z";
/// Sleep starting before this local hour belongs to the previous evening's night.
pub const NIGHT_CUTOFF_HOUR: u32 = 12;

/// Parses an Apple (`2026-11-22 07:00:00 +0700`) or ISO 8601 timestamp.
/// ISO timestamps without an offset are read in this machine's zone.
pub fn parse_ts(value: &str) -> Option<DateTime<FixedOffset>> {
    let v = value.trim();
    if let Ok(t) = DateTime::parse_from_str(v, TS_FMT) {
        return Some(t);
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(&v.replacen(' ', "T", 1)) {
        return Some(t);
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d",
    ] {
        let naive = NaiveDateTime::parse_from_str(v, fmt).ok().or_else(|| {
            NaiveDate::parse_from_str(v, fmt)
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
        });
        if let Some(n) = naive {
            return Local
                .from_local_datetime(&n)
                .earliest()
                .map(|t| t.fixed_offset());
        }
    }
    None
}

/// The canonical Apple timestamp string (used in activity ids).
pub fn apple_ts(t: &DateTime<FixedOffset>) -> String {
    t.format(TS_FMT).to_string()
}

/// `2026-11-22T09:27:11Z`.
pub fn utc_iso(t: &DateTime<FixedOffset>) -> String {
    t.with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// Local wall-clock `2026-11-22T16:27:11` (the store's `start_local` form).
pub fn local_iso(t: &DateTime<FixedOffset>) -> String {
    t.naive_local().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Local date `2026-11-22`.
pub fn local_day(t: &DateTime<FixedOffset>) -> String {
    t.date_naive().format("%Y-%m-%d").to_string()
}

/// Night key: the date of the evening the night starts.
pub fn sleep_night(t: &DateTime<FixedOffset>) -> NaiveDate {
    let d = t.date_naive();
    if t.hour() < NIGHT_CUTOFF_HOUR {
        d.pred_opt().unwrap_or(d)
    } else {
        d
    }
}

/// Activity kind of a HealthKit workout type (`HKWorkoutActivityTypeRunning`)
/// or a Health Auto Export name (`Outdoor Run`).
pub fn workout_kind(name: &str) -> ActivityKind {
    let n: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let n = n.strip_prefix("hkworkoutactivitytype").unwrap_or(&n);
    match n {
        "running" | "outdoorrun" | "indoorrun" | "run" => ActivityKind::Running,
        "walking" | "outdoorwalk" | "indoorwalk" | "walk" => ActivityKind::Walking,
        "hiking" | "hike" => ActivityKind::Hiking,
        "cycling" | "outdoorcycle" | "indoorcycle" | "handcycling" => ActivityKind::Cycling,
        "traditionalstrengthtraining" | "functionalstrengthtraining" | "coretraining" => {
            ActivityKind::Strength
        }
        "highintensityintervaltraining"
        | "hiit"
        | "mixedcardio"
        | "mixedmetaboliccardiotraining"
        | "elliptical"
        | "rowing"
        | "stairclimbing"
        | "stairs"
        | "stepper"
        | "jumprope"
        | "crosstraining"
        | "kickboxing"
        | "cardiodance"
        | "dance"
        | "socialdance" => ActivityKind::Cardio,
        _ => ActivityKind::Other,
    }
}

/// HealthKit sleep category values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SleepValue {
    InBed,
    AsleepUnspecified,
    Core,
    Deep,
    Rem,
    Awake,
}

impl SleepValue {
    /// From an export.xml value (`HKCategoryValueSleepAnalysisAsleepCore`).
    pub fn from_hk(v: &str) -> Option<Self> {
        Some(match v.strip_prefix("HKCategoryValueSleepAnalysis")? {
            "InBed" => Self::InBed,
            "Asleep" | "AsleepUnspecified" => Self::AsleepUnspecified,
            "AsleepCore" => Self::Core,
            "AsleepDeep" => Self::Deep,
            "AsleepREM" => Self::Rem,
            "Awake" => Self::Awake,
            _ => return None,
        })
    }

    /// From a Health Auto Export / Shortcuts stage name (`Core`, `In Bed`).
    pub fn from_name(v: &str) -> Option<Self> {
        Some(match v.trim().to_lowercase().as_str() {
            "in bed" | "inbed" => Self::InBed,
            "asleep" | "unspecified" => Self::AsleepUnspecified,
            "core" => Self::Core,
            "deep" => Self::Deep,
            "rem" => Self::Rem,
            "awake" => Self::Awake,
            _ => return None,
        })
    }

    pub fn is_asleep(self) -> bool {
        matches!(
            self,
            Self::AsleepUnspecified | Self::Core | Self::Deep | Self::Rem
        )
    }

    /// `sleep_stage.stage` text.
    pub fn stage(self) -> &'static str {
        match self {
            Self::InBed => "in_bed",
            Self::AsleepUnspecified => "asleep",
            Self::Core => "light",
            Self::Deep => "deep",
            Self::Rem => "rem",
            Self::Awake => "awake",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepSegment {
    pub value: SleepValue,
    pub start: DateTime<FixedOffset>,
    pub end: DateTime<FixedOffset>,
}

/// Total length in seconds of the union of `intervals`.
fn union_secs(mut intervals: Vec<(DateTime<FixedOffset>, DateTime<FixedOffset>)>) -> f64 {
    intervals.sort();
    let mut total = Duration::zero();
    let mut cur: Option<(DateTime<FixedOffset>, DateTime<FixedOffset>)> = None;
    for (s, e) in intervals {
        match cur {
            Some((cs, ce)) if s <= ce => cur = Some((cs, ce.max(e))),
            Some((cs, ce)) => {
                total += ce - cs;
                cur = Some((s, e));
            }
            None => cur = Some((s, e)),
        }
    }
    if let Some((cs, ce)) = cur {
        total += ce - cs;
    }
    total.num_milliseconds() as f64 / 1000.0
}

/// A night to store; `stages` replace the stored timeline when the night is written.
#[derive(Debug, Clone, PartialEq)]
pub struct NightRecord {
    pub night: SleepNight,
    pub stages: Option<Vec<SleepStage>>,
}

/// Groups sleep segments into nights. Overlapping samples (iPhone and Watch
/// both record) are merged, so durations are the union per stage. Nights
/// with no asleep time are dropped.
pub fn sleep_nights(segments: &[SleepSegment]) -> Vec<NightRecord> {
    let mut by_night: BTreeMap<NaiveDate, Vec<&SleepSegment>> = BTreeMap::new();
    for s in segments.iter().filter(|s| s.end > s.start) {
        by_night.entry(sleep_night(&s.start)).or_default().push(s);
    }
    let mut out = Vec::new();
    for (night, segs) in by_night {
        let span = |pred: &dyn Fn(SleepValue) -> bool| {
            union_secs(
                segs.iter()
                    .filter(|s| pred(s.value))
                    .map(|s| (s.start, s.end))
                    .collect(),
            )
        };
        let total = span(&|v| v.is_asleep());
        if total <= 0.0 {
            continue;
        }
        let staged = segs.iter().any(|s| {
            matches!(
                s.value,
                SleepValue::Core | SleepValue::Deep | SleepValue::Rem
            )
        });
        let stage = |v: SleepValue| staged.then(|| span(&|x| x == v));
        let bounds: Vec<&&SleepSegment> = segs
            .iter()
            .filter(|s| s.value != SleepValue::InBed)
            .collect();
        let start = bounds
            .iter()
            .map(|s| s.start)
            .min()
            .unwrap_or(segs[0].start);
        let end = bounds.iter().map(|s| s.end).max().unwrap_or(segs[0].end);
        let mut stages: Vec<SleepStage> = segs
            .iter()
            .filter(|s| s.value != SleepValue::InBed)
            .map(|s| SleepStage {
                stage: s.value.stage().into(),
                start_utc: utc_iso(&s.start),
                end_utc: utc_iso(&s.end),
            })
            .collect();
        stages.sort_by(|a, b| {
            a.start_utc
                .cmp(&b.start_utc)
                .then(a.end_utc.cmp(&b.end_utc))
        });
        stages.dedup();
        out.push(NightRecord {
            night: SleepNight {
                source: APPLE.into(),
                night: night.format("%Y-%m-%d").to_string(),
                start_utc: utc_iso(&start),
                end_utc: utc_iso(&end),
                total_s: total,
                deep_s: stage(SleepValue::Deep),
                light_s: stage(SleepValue::Core),
                rem_s: stage(SleepValue::Rem),
                awake_s: stage(SleepValue::Awake),
                score: None,
                avg_hr: None,
                avg_hrv: None,
            },
            stages: Some(stages),
        });
    }
    out
}

/// How a metric's samples combine into one daily value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agg {
    Mean,
    Sum,
}

/// Collects samples into daily metric values.
#[derive(Debug, Default)]
pub struct DailyAgg {
    /// (metric, day) → (unit, agg, sum, count)
    cells: HashMap<(&'static str, String), (&'static str, Agg, f64, usize)>,
}

impl DailyAgg {
    pub fn add(
        &mut self,
        metric: &'static str,
        unit: &'static str,
        agg: Agg,
        day: String,
        value: f64,
    ) {
        let c = self
            .cells
            .entry((metric, day))
            .or_insert((unit, agg, 0.0, 0));
        c.2 += value;
        c.3 += 1;
    }

    pub fn into_metrics(self) -> Vec<MetricDaily> {
        let mut out: Vec<MetricDaily> = self
            .cells
            .into_iter()
            .map(|((metric, day), (unit, agg, sum, n))| MetricDaily {
                source: APPLE.into(),
                metric: metric.into(),
                day,
                value: if agg == Agg::Sum { sum } else { sum / n as f64 },
                unit: unit.into(),
            })
            .collect();
        out.sort_by(|a, b| (&a.metric, &a.day).cmp(&(&b.metric, &b.day)));
        out
    }
}

/// Converts values to the units the store keeps (fractions for percentages,
/// kg, kcal).
pub fn normalize_unit(metric: &str, value: f64, units: &str, percent_is_fraction: bool) -> f64 {
    let units = units.to_lowercase();
    match metric {
        "spo2" | "afib_burden" if value > 1.0 || (units == "%" && !percent_is_fraction) => {
            value / 100.0
        }
        "weight" if units == "lb" || units == "lbs" => value * 0.453_592_37,
        "active_energy" if units == "kj" => value / 4.184,
        _ => value,
    }
}

/// Store rows parsed from one Apple payload.
/// One ECG recording: its header row and, when the source carries them, the voltage samples.
#[derive(Debug, Clone, PartialEq)]
pub struct EcgRecording {
    pub ecg: Ecg,
    pub waveform: Option<EcgWaveform>,
}

impl From<Ecg> for EcgRecording {
    fn from(ecg: Ecg) -> Self {
        Self {
            ecg,
            waveform: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppleBatch {
    pub metrics: Vec<MetricDaily>,
    pub nights: Vec<NightRecord>,
    pub activities: Vec<Activity>,
    pub ecgs: Vec<EcgRecording>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct WriteCounts {
    pub metric_days: usize,
    /// Nights written (a stored longer night is kept and not counted).
    pub sleep_nights: usize,
    pub workouts: usize,
    pub ecg: usize,
}

impl AppleBatch {
    /// Writes every row. Metrics and activities overwrite; a night only
    /// replaces a stored Apple night that is not longer.
    pub fn write(&self, store: &Store) -> Result<WriteCounts> {
        store.upsert_metrics(&self.metrics)?;
        let mut sleep_nights = 0;
        for n in &self.nights {
            if store.upsert_sleep_night(&n.night, true)? {
                if let Some(stages) = &n.stages {
                    store.replace_sleep_stages(&n.night.source, &n.night.night, stages)?;
                }
                sleep_nights += 1;
            }
        }
        for a in &self.activities {
            store.upsert_activity(a)?;
        }
        for e in &self.ecgs {
            store.upsert_ecg_recording(&e.ecg, e.waveform.as_ref())?;
        }
        Ok(WriteCounts {
            metric_days: self.metrics.len(),
            sleep_nights,
            workouts: self.activities.len(),
            ecg: self.ecgs.len(),
        })
    }
}

/// Activity id shared by every Apple import path, so they dedupe.
pub fn activity_id(start: &DateTime<FixedOffset>) -> String {
    format!("apple:{}", apple_ts(start))
}
