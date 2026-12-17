//! Row types for every table. Dates are `YYYY-MM-DD`, timestamps ISO-8601.

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Implements string-backed SQL + serde conversions for a unit-only enum.
macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(s: &str) -> Option<Self> {
                match s { $($text => Some($name::$variant),)+ _ => None }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(ToSqlOutput::from(self.as_str()))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let s = value.as_str()?;
                $name::parse(s).ok_or_else(|| {
                    FromSqlError::Other(format!("invalid {}: {s:?}", stringify!($name)).into())
                })
            }
        }
    };
}

text_enum!(ActivityKind {
    Running => "running",
    Walking => "walking",
    Hiking => "hiking",
    Strength => "strength",
    Cardio => "cardio",
    Cycling => "cycling",
    Other => "other",
});

text_enum!(PlanKind {
    Rest => "rest",
    Walk => "walk",
    Strength => "strength",
    Run => "run",
    Long => "long",
    Test => "test",
    Ride => "ride",
    LongRide => "long_ride",
    RideTest => "ride_test",
});

impl PlanKind {
    /// The Sport of a training day; `None` for rest, walk and strength days.
    pub fn sport(self) -> Option<Sport> {
        match self {
            PlanKind::Run | PlanKind::Long | PlanKind::Test => Some(Sport::Run),
            PlanKind::Ride | PlanKind::LongRide | PlanKind::RideTest => Some(Sport::Ride),
            PlanKind::Rest | PlanKind::Walk | PlanKind::Strength => None,
        }
    }
}

text_enum!(Sport {
    Run => "run",
    Ride => "ride",
});

text_enum!(AiMessageKind {
    User => "user",
    Answer => "answer",
    Proposal => "proposal",
});

// `text_enum!` cannot carry `#[default]`.
#[allow(clippy::derivable_impls)]
impl Default for Sport {
    fn default() -> Self {
        Sport::Run
    }
}

/// One daily value of one metric from one source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricDaily {
    pub source: String,
    pub metric: String,
    pub day: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    /// `garmin:<id>` or `apple:<id>`.
    pub id: String,
    pub source: String,
    pub name: String,
    pub kind: ActivityKind,
    pub sport_raw: String,
    pub start_local: String,
    pub start_utc: String,
    pub duration_s: Option<f64>,
    pub distance_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_cadence: Option<f64>,
    pub calories: Option<f64>,
    pub training_load: Option<f64>,
    pub aerobic_te: Option<f64>,
    /// Set by [`crate::Store::replace_laps`] / [`crate::Store::replace_hr_zones`].
    /// On upsert, `None` keeps the stored value.
    pub detail_fetched_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ActivityLap {
    pub idx: i64,
    pub intensity: Option<String>,
    pub seconds: Option<f64>,
    pub meters: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub cadence: Option<f64>,
    pub stride_cm: Option<f64>,
    pub gct_ms: Option<f64>,
    pub vo_cm: Option<f64>,
    pub vr_pct: Option<f64>,
    pub balance_left: Option<f64>,
    pub power_w: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HrZone {
    pub zone: i64,
    pub low_bpm: Option<f64>,
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SleepNight {
    pub source: String,
    /// Date of the evening the night starts.
    pub night: String,
    pub start_utc: String,
    pub end_utc: String,
    pub total_s: f64,
    pub deep_s: Option<f64>,
    pub light_s: Option<f64>,
    pub rem_s: Option<f64>,
    pub awake_s: Option<f64>,
    pub score: Option<f64>,
    pub avg_hr: Option<f64>,
    pub avg_hrv: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SleepStage {
    /// e.g. `deep`, `light`, `rem`, `awake`.
    pub stage: String,
    pub start_utc: String,
    pub end_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ecg {
    pub recorded_local: String,
    /// The device's own label for Apple recordings; the app's label for Garmin ones (see
    /// `raw_classification`).
    pub classification: String,
    /// The label as the device reported it, when `classification` was mapped from it.
    pub raw_classification: Option<String>,
    pub avg_hr: Option<f64>,
    pub source: String,
    pub device: Option<String>,
}

/// The voltage trace of one [`Ecg`] recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcgWaveform {
    /// The `Ecg::source` and `Ecg::recorded_local` it belongs to.
    pub source: String,
    pub recorded_local: String,
    /// e.g. `Lead I`.
    pub lead: String,
    pub sample_rate_hz: f64,
    /// Unit of `samples`, e.g. `µV`.
    pub unit: String,
    pub samples: Vec<f32>,
}

/// One row of the recordings list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcgListItem {
    pub source: String,
    pub recorded_local: String,
    pub classification: String,
    pub device: Option<String>,
    pub has_waveform: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabResult {
    pub test_key: String,
    pub collected_on: String,
    pub name: String,
    pub value: f64,
    pub unit: String,
    pub ref_low: Option<f64>,
    pub ref_high: Option<f64>,
    pub source: String,
    /// Display order within a panel.
    pub ord: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabPanel {
    pub collected_on: String,
    pub source: String,
    pub notes: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkoutTemplate {
    pub key: String,
    pub name: String,
    pub description: String,
    pub steps: Value,
    #[serde(default)]
    pub sport: Sport,
    pub garmin_workout_id: Option<i64>,
    pub garmin_description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanDay {
    pub day: String,
    pub kind: PlanKind,
    pub title: String,
    pub detail: String,
    pub workout_key: Option<String>,
}

/// A sync attempt to record; `id` is assigned on insert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewSyncLog {
    pub at: String,
    pub source: String,
    pub ok: bool,
    pub message: String,
    pub counts: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncLog {
    pub id: i64,
    pub at: String,
    pub source: String,
    pub ok: bool,
    pub message: String,
    pub counts: Value,
}

/// Reads a JSON text column into a [`Value`].
pub(crate) fn json_col(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<Value> {
    let text: String = row.get(idx)?;
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(idx, rusqlite::types::Type::Text, Box::new(e))
    })
}
