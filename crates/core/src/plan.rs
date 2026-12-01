//! Training plan: workout templates, the AF Base library and plan, the
//! Garmin Connect workout JSON builder and the Garmin calendar sync diff.
//!
//! HR targets come from the athlete's own talk test, not age formulas:
//! easy = can speak full sentences (115–128), talk breaks around 135.
//! Garmin workout steps carry a wider alert range (up to 133) so the watch
//! only buzzes on a real overshoot; the training target stays an average of
//! <= 128 per lap.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{Datelike, Days, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{PlanDay, PlanKind, Sport, Store, WorkoutTemplate};

use crate::sport::{SportZones, garmin_sport_type};
use crate::{Error, Result};

/// Target lap-average HR range (talk test: full sentences).
pub const EASY_HR: (u32, u32) = (115, 128);
pub const TEST_HR: (u32, u32) = (120, 128);
/// Watch alert ceiling for running steps.
pub const ALERT_HIGH: u32 = 133;
pub const EASY_ALERT: HrRange = HrRange {
    low: EASY_HR.0,
    high: ALERT_HIGH,
};
pub const TEST_ALERT: HrRange = HrRange {
    low: TEST_HR.0,
    high: ALERT_HIGH,
};
/// Prefix of every Garmin workout name this app owns.
pub const NAME_PREFIX: &str = "AF Base";

/// Inclusive HR target range in bpm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HrRange {
    pub low: u32,
    pub high: u32,
}

/// A step that ends after a fixed time, optionally with an HR target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timed {
    pub seconds: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hr: Option<HrRange>,
}

/// One workout step. Timed steps end on time; `repeat` ends after
/// `iterations` rounds of its child steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Step {
    Warmup(Timed),
    Cooldown(Timed),
    Interval(Timed),
    Recovery(Timed),
    Repeat { iterations: u32, steps: Vec<Step> },
}

impl Step {
    pub fn warmup(seconds: u32) -> Self {
        Step::Warmup(Timed { seconds, hr: None })
    }
    pub fn cooldown(seconds: u32) -> Self {
        Step::Cooldown(Timed { seconds, hr: None })
    }
    pub fn interval(seconds: u32, hr: Option<HrRange>) -> Self {
        Step::Interval(Timed { seconds, hr })
    }
    pub fn recovery(seconds: u32) -> Self {
        Step::Recovery(Timed { seconds, hr: None })
    }
    pub fn repeat(iterations: u32, steps: Vec<Step>) -> Self {
        Step::Repeat { iterations, steps }
    }

    /// Garmin `stepTypeId` / `stepTypeKey` (connect.garmin.com workout-service).
    fn garmin_type(&self) -> (u32, &'static str) {
        match self {
            Step::Warmup(_) => (1, "warmup"),
            Step::Cooldown(_) => (2, "cooldown"),
            Step::Interval(_) => (3, "interval"),
            Step::Recovery(_) => (4, "recovery"),
            Step::Repeat { .. } => (6, "repeat"),
        }
    }

    fn timed(&self) -> Option<&Timed> {
        match self {
            Step::Warmup(t) | Step::Cooldown(t) | Step::Interval(t) | Step::Recovery(t) => Some(t),
            Step::Repeat { .. } => None,
        }
    }
}

fn duration(steps: &[Step]) -> u64 {
    steps
        .iter()
        .map(|s| match s {
            Step::Repeat { iterations, steps } => u64::from(*iterations) * duration(steps),
            other => other.timed().map_or(0, |t| u64::from(t.seconds)),
        })
        .sum()
}

fn hr_ranges(steps: &[Step], out: &mut BTreeSet<HrRange>) {
    for s in steps {
        match s {
            Step::Repeat { steps, .. } => hr_ranges(steps, out),
            other => out.extend(other.timed().and_then(|t| t.hr)),
        }
    }
}

fn build_steps(steps: &[Step], order: &mut u32) -> Vec<Value> {
    let mut out = Vec::with_capacity(steps.len());
    for s in steps {
        *order += 1;
        let (type_id, type_key) = s.garmin_type();
        let step_type =
            json!({"stepTypeId": type_id, "stepTypeKey": type_key, "displayOrder": type_id});
        match s {
            Step::Repeat { iterations, steps } => {
                let mut group = json!({
                    "type": "RepeatGroupDTO", "stepOrder": *order, "stepType": step_type,
                    "numberOfIterations": iterations, "smartRepeat": false,
                    "endCondition": {"conditionTypeId": 7, "conditionTypeKey": "iterations",
                                     "displayOrder": 7, "displayable": false},
                    "endConditionValue": f64::from(*iterations),
                });
                group["workoutSteps"] = Value::Array(build_steps(steps, order));
                out.push(group);
            }
            other => {
                let t = other.timed().expect("non-repeat steps are timed");
                let target = if t.hr.is_some() {
                    json!({"workoutTargetTypeId": 4, "workoutTargetTypeKey": "heart.rate.zone",
                           "displayOrder": 4})
                } else {
                    json!({"workoutTargetTypeId": 1, "workoutTargetTypeKey": "no.target",
                           "displayOrder": 1})
                };
                let mut step = json!({
                    "type": "ExecutableStepDTO", "stepOrder": *order, "stepType": step_type,
                    "endCondition": {"conditionTypeId": 2, "conditionTypeKey": "time",
                                     "displayOrder": 2, "displayable": true},
                    "endConditionValue": f64::from(t.seconds),
                    "targetType": target,
                });
                if let Some(hr) = t.hr {
                    step["targetValueOne"] = json!(f64::from(hr.low));
                    step["targetValueTwo"] = json!(f64::from(hr.high));
                }
                out.push(step);
            }
        }
    }
    out
}

/// A workout template: library entry and `workout_template` row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkoutDef {
    pub key: String,
    /// Name without [`NAME_PREFIX`].
    pub name: String,
    pub description: String,
    pub steps: Vec<Step>,
    /// Garmin `sportType` of the upload; running unless stated.
    #[serde(default)]
    pub sport: Sport,
}

impl WorkoutDef {
    /// A running workout.
    pub fn new(key: &str, name: &str, description: &str, steps: Vec<Step>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            description: description.into(),
            steps,
            sport: Sport::Run,
        }
    }

    /// A cycling workout.
    pub fn ride(key: &str, name: &str, description: &str, steps: Vec<Step>) -> Self {
        Self {
            sport: Sport::Ride,
            ..Self::new(key, name, description, steps)
        }
    }

    pub fn duration_secs(&self) -> u64 {
        duration(&self.steps)
    }

    /// Distinct HR alert ranges used by any step, sorted.
    pub fn hr_ranges(&self) -> BTreeSet<HrRange> {
        let mut out = BTreeSet::new();
        hr_ranges(&self.steps, &mut out);
        out
    }

    /// Name of the workout in Garmin Connect. Ride workouts always carry "Ride", so they
    /// never share a name with a run workout ([`plan_sync_diff`] matches by name).
    pub fn garmin_name(&self) -> String {
        match self.sport {
            Sport::Ride if !self.name.contains("Ride") => {
                format!("{NAME_PREFIX} · Ride {}", self.name)
            }
            _ => format!("{NAME_PREFIX} · {}", self.name),
        }
    }

    /// Description uploaded to Garmin. The alert range is part of it, so a
    /// stored workout whose description differs is known to be outdated. Ride
    /// descriptions state their own lap cap (it comes from the ride zones).
    pub fn garmin_description(&self) -> String {
        let alerts: Vec<String> = self
            .hr_ranges()
            .iter()
            .map(|r| format!("{}-{}", r.low, r.high))
            .collect();
        if alerts.is_empty() {
            self.description.clone()
        } else if self.sport == Sport::Ride {
            format!("{} Watch HR alert {}.", self.description, alerts.join(", "))
        } else {
            format!(
                "{} Watch HR alert {}; keep lap average <= {}.",
                self.description,
                alerts.join(", "),
                EASY_HR.1
            )
        }
    }

    /// The Garmin Connect workout JSON (workout-service upload body); `sportType` at
    /// workout and segment level comes from the Sport.
    pub fn payload(&self) -> Value {
        json!({
            "workoutName": self.garmin_name(),
            "description": self.garmin_description(),
            "sportType": garmin_sport_type(self.sport),
            "estimatedDurationInSecs": self.duration_secs(),
            "workoutSegments": [{
                "segmentOrder": 1,
                "sportType": garmin_sport_type(self.sport),
                "workoutSteps": build_steps(&self.steps, &mut 0),
            }],
        })
    }

    /// Row for the `workout_template` table (no Garmin id yet).
    pub fn to_template(&self) -> Result<WorkoutTemplate> {
        Ok(WorkoutTemplate {
            key: self.key.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            steps: serde_json::to_value(&self.steps)?,
            sport: self.sport,
            garmin_workout_id: None,
            garmin_description: None,
        })
    }

    pub fn from_template(t: &WorkoutTemplate) -> Result<Self> {
        Ok(Self {
            key: t.key.clone(),
            name: t.name.clone(),
            description: t.description.clone(),
            steps: serde_json::from_value(t.steps.clone())?,
            sport: t.sport,
        })
    }
}

fn rw(run_min: u32, walk_min: u32, reps: u32) -> Vec<Step> {
    vec![
        Step::warmup(300),
        Step::repeat(
            reps,
            vec![
                Step::interval(run_min * 60, Some(EASY_ALERT)),
                Step::recovery(walk_min * 60),
            ],
        ),
        Step::cooldown(300),
    ]
}

/// Run-walk reps for a long run of `km`: this athlete's run-walk averages
/// ~5.8 km/h and warm-up + cool-down take 10 minutes.
pub fn long_reps(km: f64, run_min: u32) -> u32 {
    let reps = crate::num::round_int((km / 5.8 * 60.0 - 10.0) / f64::from(run_min + 1));
    reps.max(1) as u32
}

/// The AF Base workout library, in display order.
pub fn library() -> Vec<WorkoutDef> {
    vec![
        WorkoutDef::new(
            "rw3x10",
            "RW 3/1 x10",
            "Run 3' easy / walk 1'. Easy = full sentences. Over 150 bpm: stop and walk, check ECG.",
            rw(3, 1, 10),
        ),
        WorkoutDef::new("rw4x9", "RW 4/1 x9", "Run 4' easy / walk 1'.", rw(4, 1, 9)),
        WorkoutDef::new("rw5x8", "RW 5/1 x8", "Run 5' easy / walk 1'.", rw(5, 1, 8)),
        WorkoutDef::new(
            "rw5x5",
            "RW 5/1 x5",
            "Deload week: run 5' easy / walk 1'.",
            rw(5, 1, 5),
        ),
        WorkoutDef::new(
            "rw5x6_strides",
            "RW 5/1 x6 + Strides",
            "Run 5'/walk 1' x6, then 4 x 15s relaxed strides with full 90s walk. Skip strides without cardiologist OK.",
            vec![
                Step::warmup(300),
                Step::repeat(
                    6,
                    vec![Step::interval(300, Some(EASY_ALERT)), Step::recovery(60)],
                ),
                Step::repeat(4, vec![Step::interval(15, None), Step::recovery(90)]),
                Step::cooldown(300),
            ],
        ),
        WorkoutDef::new(
            "test20",
            "Test 20' @125",
            "Continuous 20' at HR 120-128. Record average speed.",
            vec![
                Step::warmup(600),
                Step::interval(1200, Some(TEST_ALERT)),
                Step::cooldown(300),
            ],
        ),
        WorkoutDef::new(
            "long7_3",
            "Long 7k RW 3/1",
            "Stop when 7 km reached.",
            rw(3, 1, long_reps(7.0, 3)),
        ),
        WorkoutDef::new(
            "long8_3",
            "Long 8k RW 3/1",
            "Stop when 8 km reached.",
            rw(3, 1, long_reps(8.0, 3)),
        ),
        WorkoutDef::new(
            "long9_4",
            "Long 9k RW 4/1",
            "Stop when 9 km reached.",
            rw(4, 1, long_reps(9.0, 4)),
        ),
        WorkoutDef::new(
            "long10_5",
            "Long 10k RW 5/1",
            "Stop when 10 km reached.",
            rw(5, 1, long_reps(10.0, 5)),
        ),
        WorkoutDef::new(
            "long7_5",
            "Long 7k RW 5/1",
            "Deload long run. Stop when 7 km reached.",
            rw(5, 1, long_reps(7.0, 5)),
        ),
        WorkoutDef::new(
            "rw3x7",
            "RW 3/1 x7",
            "Short first run-walk the day after an AF episode. Stop early if HR jumps without effort.",
            rw(3, 1, 7),
        ),
    ]
}

/// `rw5x6_strides` without the strides: used instead of it until strides are allowed
/// ([`crate::screening`]). Not part of [`library`].
pub fn rw5x6() -> WorkoutDef {
    WorkoutDef::new(
        "rw5x6",
        "RW 5/1 x6",
        "Run 5' easy / walk 1' x6. No strides until a doctor's OK.",
        rw(5, 1, 6),
    )
}

pub const STRENGTH_A: &str =
    "Strength A: chair squat 3x10, glute bridge 3x12, calf raise 3x15, dead bug 3x8/side";
/// Full-body strength day between runs.
pub const GYM_TITLE: &str = "เวท full body · ไม่วิ่ง";
pub const GYM_DETAIL: &str = "ท่าขาไม่เกิน ~3 เซ็ต · ไม่มีท่าขาหนักภายใน 48 ชม. ก่อน Long";

/// The AF Base 30-day base-building plan: (day offset, kind, title, detail, workout key).
/// Offset 0 is meant to be a Saturday so long runs fall on Sundays ([`Plan::af_base_start`]).
#[rustfmt::skip]
pub const AF_BASE_PLAN: &[(u64, PlanKind, &str, &str, Option<&str>)] = &[
    (0, PlanKind::Strength, "Strength A ในบ้าน (ถ้าไม่ล้า)", "Strength A: chair squat 3x10, glute bridge 3x12, calf raise 3x15, dead bug 3x8/side", None),
    (1, PlanKind::Rest, "พัก", "เลี่ยงแอลกอฮอล์ (กระตุ้น AF ได้)", None),
    (2, PlanKind::Walk, "เดินเบา ๆ", "ECG เช้าก่อน · HR < 115", None),
    (3, PlanKind::Rest, "พัก", "", None),
    (4, PlanKind::Run, "Easy วิ่ง/เดิน 3/1 × 7 (วิ่งครั้งแรก)", "~38′ · HR 115–128 · ECG เช้าก่อน", Some("rw3x7")),
    (5, PlanKind::Walk, "เดินเบา ๆ 20′", "HR < 115 · ถ้ายังปวดกล้ามเนื้อ งด Strength", None),
    (6, PlanKind::Rest, "พัก", "", None),
    (7, PlanKind::Run, "Easy วิ่ง/เดิน 3/1 × 7", "~38′ · HR 115–128", Some("rw3x7")),
    (8, PlanKind::Run, "Easy วิ่ง/เดิน 3/1 × 5 (สั้น)", "~30′ · HR ≤ 128 · ใช้ RW 3/1 x7 แล้วหยุดที่รอบ 5", Some("rw3x7")),
    (9, PlanKind::Rest, "พัก", "", None),
    (10, PlanKind::Test, "ทดสอบ 20′ @ HR 125", "จดเพซเฉลี่ยไว้เทียบกับการทดสอบซ้ำ", Some("test20")),
    (11, PlanKind::Walk, "พัก / เดินเบา 20′", "HR < 115 · ฟื้นจาก Test", None),
    (12, PlanKind::Run, "Easy วิ่ง/เดิน 4/1 × 9", "45′ · HR เฉลี่ย ≤ 128 · ขาหนัก → RW 3/1 × 7", Some("rw4x9")),
    (13, PlanKind::Walk, "เดิน 30′ หรือพัก", "HR < 115", None),
    (14, PlanKind::Walk, "เดิน 30′ หรือพัก", "HR < 115", None),
    (15, PlanKind::Long, "Long 8 กม. วิ่ง/เดิน 3/1", "HR เฉลี่ย ≤ 128", Some("long8_3")),
    (16, PlanKind::Rest, "พัก", "", None),
    (17, PlanKind::Strength, GYM_TITLE, GYM_DETAIL, None),
    (18, PlanKind::Run, "Easy วิ่ง/เดิน 5/1 × 8", "48′ · HR เฉลี่ย ≤ 128", Some("rw5x8")),
    (19, PlanKind::Strength, GYM_TITLE, GYM_DETAIL, None),
    (20, PlanKind::Run, "Easy 5/1 × 6 + Strides 4 × 15″", "Strides เฉพาะเมื่อหมออนุญาต", Some("rw5x6_strides")),
    (21, PlanKind::Walk, "เดิน 30′ หรือพัก", "HR < 115", None),
    (22, PlanKind::Long, "Long 10 กม. วิ่ง/เดิน 5/1", "HR เฉลี่ย ≤ 128", Some("long10_5")),
    (23, PlanKind::Rest, "พัก", "", None),
    (24, PlanKind::Strength, "เวท full body — deload", "ลดน้ำหนักท่าขา ~30%", None),
    (25, PlanKind::Run, "Deload วิ่ง/เดิน 5/1 × 5", "30′ · HR เฉลี่ย ≤ 128", Some("rw5x5")),
    (26, PlanKind::Test, "ทดสอบซ้ำ 20′ @ HR 125", "เงื่อนไขเดียวกับการทดสอบครั้งแรก → เทียบเพซ", Some("test20")),
    (27, PlanKind::Rest, "พัก", "", None),
    (28, PlanKind::Walk, "เดิน 30′", "HR < 115", None),
    (29, PlanKind::Long, "Long 7 กม. วิ่ง/เดิน 5/1", "HR เฉลี่ย ≤ 128 สบาย ๆ", Some("long7_5")),
];

// ------------------------------------------------------------------ Ride base
//
// CLINICAL REVIEW NEEDED: the Ride durations below (Easy 30 → 55 min, Long Ride 45 → 90 min,
// Ride Test 20 min) are starting values from issue #7. A clinician must review them before
// release. HR targets always come from the user's own ride zones, never from these numbers.

/// Minutes of every Ride day of the Ride base plan (offset, kind, minutes). Same offsets as
/// the Run days of [`AF_BASE_PLAN`]; every other day (strength, walk, rest) is copied as is.
/// Easy rides grow 5–10 min a week (30 → 55), Long Rides 45 → 90; no intervals.
#[rustfmt::skip]
pub const RIDE_BASE_PLAN: &[(u64, PlanKind, u32)] = &[
    (4, PlanKind::Ride, 30),
    (7, PlanKind::Ride, 30),
    (8, PlanKind::Ride, 30),
    (10, PlanKind::RideTest, RIDE_TEST_MIN),
    (12, PlanKind::Ride, 40),
    (15, PlanKind::LongRide, 45),
    (18, PlanKind::Ride, 45),
    (20, PlanKind::Ride, 50),
    (22, PlanKind::LongRide, 70),
    (25, PlanKind::Ride, 55),
    (26, PlanKind::RideTest, RIDE_TEST_MIN),
    (29, PlanKind::LongRide, 90),
];
/// Steady part of the Ride Test.
pub const RIDE_TEST_MIN: u32 = 20;

fn ride_key(kind: PlanKind, minutes: u32) -> String {
    match kind {
        PlanKind::LongRide => format!("long_ride{minutes}"),
        PlanKind::RideTest => format!("ride_test{minutes}"),
        _ => format!("ride{minutes}"),
    }
}

/// Ride Test target: the upper half of the easy range, alert at the watch ceiling.
pub fn ride_test_range(z: &SportZones) -> HrRange {
    HrRange {
        low: (z.easy_low + z.easy_high).div_ceil(2),
        high: z.alert_high,
    }
}

/// One Ride workout of `minutes` for `kind`, with HR targets from the ride zones `z`.
/// Easy and Long Rides: 5′ warm-up, steady ride at the easy alert range, 5′ cool-down.
/// Ride Test: 10′ warm-up, 20′ steady at [`ride_test_range`], 5′ cool-down.
pub fn ride_workout(kind: PlanKind, minutes: u32, z: &SportZones) -> WorkoutDef {
    let key = ride_key(kind, minutes);
    let stop = format!("Over {} bpm: stop pedalling, check ECG.", z.stop);
    match kind {
        PlanKind::RideTest => {
            let t = ride_test_range(z);
            WorkoutDef::ride(
                &key,
                &format!("Ride Test {minutes}' @HR"),
                &format!(
                    "Continuous {minutes}' steady at HR {}-{}. Record average speed or power. {stop}",
                    t.low, z.easy_high
                ),
                vec![
                    Step::warmup(600),
                    Step::interval(minutes * 60, Some(t)),
                    Step::cooldown(300),
                ],
            )
        }
        _ => {
            let name = if kind == PlanKind::LongRide {
                format!("Long Ride {minutes}' @HR")
            } else {
                format!("Ride {minutes}' @HR")
            };
            WorkoutDef::ride(
                &key,
                &name,
                &format!(
                    "Steady easy ride {minutes}', no intervals. HR {}-{}; keep lap average <= {}. {stop}",
                    z.easy_low, z.easy_high, z.easy_high
                ),
                vec![
                    Step::warmup(300),
                    Step::interval(minutes.saturating_sub(10).max(1) * 60, Some(z.easy_alert())),
                    Step::cooldown(300),
                ],
            )
        }
    }
}

/// Every workout the Ride base plan uses, for the ride zones `z`, in plan order.
pub fn ride_library(z: &SportZones) -> Vec<WorkoutDef> {
    let mut out: Vec<WorkoutDef> = Vec::new();
    for (_, kind, minutes) in RIDE_BASE_PLAN {
        let w = ride_workout(*kind, *minutes, z);
        if !out.iter().any(|x| x.key == w.key) {
            out.push(w);
        }
    }
    out
}

fn ride_day_text(offset: u64, kind: PlanKind, minutes: u32, z: &SportZones) -> (String, String) {
    match kind {
        PlanKind::RideTest => {
            let t = ride_test_range(z);
            (
                format!("ทดสอบปั่น {minutes}′ คุม HR"),
                format!("ปั่นคงที่ HR {}–{} · จดความเร็วเฉลี่ยหรือวัตต์ไว้เทียบ", t.low, z.easy_high),
            )
        }
        PlanKind::LongRide => (
            format!("Long Ride {minutes}′"),
            format!("HR เฉลี่ย ≤ {}", z.easy_high),
        ),
        _ if offset == RIDE_BASE_PLAN[0].0 => (
            format!("ปั่น Easy {minutes}′ (ปั่นครั้งแรก)"),
            format!("HR {}–{} · ECG เช้าก่อน", z.easy_low, z.easy_high),
        ),
        _ => (
            format!("ปั่น Easy {minutes}′"),
            format!("HR เฉลี่ย ≤ {}", z.easy_high),
        ),
    }
}

/// One plan row as the plan view renders it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanDayView {
    pub date: String,
    pub weekday: String,
    pub kind: PlanKind,
    pub title: String,
    pub detail: String,
    pub workout_key: Option<String>,
    pub est_min: Option<i64>,
}

/// Workouts plus the day-by-day schedule that references them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub workouts: Vec<WorkoutDef>,
    /// Sorted by day.
    pub days: Vec<PlanDay>,
}

impl Plan {
    /// The built-in AF Base library and plan, with day 0 on `start`.
    pub fn af_base(start: NaiveDate) -> Self {
        let days = AF_BASE_PLAN
            .iter()
            .map(|(offset, kind, title, detail, key)| PlanDay {
                day: (start + Days::new(*offset)).format("%Y-%m-%d").to_string(),
                kind: *kind,
                title: (*title).into(),
                detail: (*detail).into(),
                workout_key: key.map(Into::into),
            })
            .collect();
        Self {
            workouts: library(),
            days,
        }
    }

    /// The Ride base plan with day 0 on `start`: the [`AF_BASE_PLAN`] structure with every
    /// Run day replaced by the Ride day of [`RIDE_BASE_PLAN`], HR targets from `zones`.
    pub fn ride_base(start: NaiveDate, zones: &SportZones) -> Self {
        let days = AF_BASE_PLAN
            .iter()
            .map(|(offset, kind, title, detail, _)| {
                let day = (start + Days::new(*offset)).format("%Y-%m-%d").to_string();
                match RIDE_BASE_PLAN.iter().find(|(o, _, _)| o == offset) {
                    Some((_, ride, minutes)) => {
                        let (title, detail) = ride_day_text(*offset, *ride, *minutes, zones);
                        PlanDay {
                            day,
                            kind: *ride,
                            title,
                            detail,
                            workout_key: Some(ride_key(*ride, *minutes)),
                        }
                    }
                    None => PlanDay {
                        day,
                        kind: *kind,
                        title: (*title).into(),
                        detail: (*detail).into(),
                        workout_key: None,
                    },
                }
            })
            .collect();
        Self {
            workouts: ride_library(zones),
            days,
        }
    }

    /// The base plan of `sport` with day 0 on `start`, HR targets from the `profile` JSON.
    /// A Ride plan needs ride zones: without them it fails with [`Error::NoRideZones`].
    pub fn base(sport: Sport, start: NaiveDate, profile: &Value) -> Result<Self> {
        match sport {
            Sport::Run => Ok(Self::af_base(start)),
            Sport::Ride => crate::sport::ride_zones(profile)
                .map(|z| Self::ride_base(start, &z))
                .ok_or(Error::NoRideZones),
        }
    }

    /// First Saturday on or after `today`: where [`Plan::af_base`] starts for a new user.
    pub fn af_base_start(today: NaiveDate) -> NaiveDate {
        let ahead =
            (7 + Weekday::Sat.num_days_from_monday() - today.weekday().num_days_from_monday()) % 7;
        today + Days::new(u64::from(ahead))
    }

    /// Every stored template and plan day.
    pub fn load(store: &Store) -> Result<Self> {
        let workouts = store
            .workout_templates()?
            .iter()
            .map(WorkoutDef::from_template)
            .collect::<Result<_>>()?;
        let days = store.plan_range("0000-01-01", "9999-12-31")?;
        Ok(Self { workouts, days })
    }

    /// Upserts every template (keeping recorded Garmin ids) and replaces the
    /// stored plan with `days`.
    pub fn save(&self, store: &Store) -> Result<()> {
        for w in &self.workouts {
            let mut t = w.to_template()?;
            if let Some(old) = store.workout_template(&w.key)? {
                t.garmin_workout_id = old.garmin_workout_id;
                t.garmin_description = old.garmin_description;
            }
            store.upsert_workout_template(&t)?;
        }
        store.replace_plan(&self.days)?;
        Ok(())
    }

    pub fn workout(&self, key: &str) -> Option<&WorkoutDef> {
        self.workouts.iter().find(|w| w.key == key)
    }

    /// Calendar months `(year, month)` the plan touches, sorted.
    pub fn months(&self) -> Vec<(i32, u32)> {
        let set: BTreeSet<(i32, u32)> = self
            .days
            .iter()
            .filter_map(|d| {
                Some((
                    d.day.get(..4)?.parse().ok()?,
                    d.day.get(5..7)?.parse().ok()?,
                ))
            })
            .collect();
        set.into_iter().collect()
    }

    /// First and last plan day.
    pub fn window(&self) -> Option<(&str, &str)> {
        let first = self.days.iter().map(|d| d.day.as_str()).min()?;
        let last = self.days.iter().map(|d| d.day.as_str()).max()?;
        Some((first, last))
    }

    pub fn day_views(&self) -> Vec<PlanDayView> {
        self.days
            .iter()
            .map(|d| PlanDayView {
                date: d.day.clone(),
                weekday: NaiveDate::parse_from_str(&d.day, "%Y-%m-%d")
                    .map(|x| x.format("%a").to_string())
                    .unwrap_or_default(),
                kind: d.kind,
                title: d.title.clone(),
                detail: d.detail.clone(),
                workout_key: d.workout_key.clone(),
                est_min: d
                    .workout_key
                    .as_deref()
                    .and_then(|k| self.workout(k))
                    .map(|w| crate::num::round_int(w.duration_secs() as f64 / 60.0)),
            })
            .collect()
    }
}

/// Keeps every stored plan day up to and including `today` and replaces the later ones
/// with `sport`'s base plan, starting on the first Saturday after today. Past days are never
/// touched. Fails (changing nothing) with [`Error::NoRideZones`] for a Ride plan without
/// ride zones.
pub fn replace_remaining(
    store: &Store,
    sport: Sport,
    profile: &Value,
    today: NaiveDate,
) -> Result<()> {
    let start = Plan::af_base_start(today + Days::new(1));
    let base = Plan::base(sport, start, profile)?;
    let mut plan = Plan::load(store)?;
    let today_s = today.format("%Y-%m-%d").to_string();
    plan.days.retain(|d| d.day <= today_s);
    plan.days.extend(base.days);
    for w in base.workouts {
        match plan.workouts.iter_mut().find(|x| x.key == w.key) {
            Some(x) => *x = w,
            None => plan.workouts.push(w),
        }
    }
    plan.save(store)
}

/// Rewrites the stored Ride workouts with HR targets from the profile's current ride zones
/// (after a profile edit). Does nothing without ride zones. Garmin ids are kept; the next
/// push replaces workouts whose description changed.
pub fn refresh_ride_workouts(store: &Store, profile: &Value) -> Result<()> {
    let Some(z) = crate::sport::ride_zones(profile) else {
        return Ok(());
    };
    for w in ride_library(&z) {
        let Some(old) = store.workout_template(&w.key)? else {
            continue;
        };
        let mut t = w.to_template()?;
        t.garmin_workout_id = old.garmin_workout_id;
        t.garmin_description = old.garmin_description;
        store.upsert_workout_template(&t)?;
    }
    Ok(())
}

/// A workout as listed by Garmin Connect (`/workout-service/workouts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarminWorkout {
    pub workout_id: i64,
    pub workout_name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A Garmin calendar entry (`calendarItems[]` of the month view).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarItem {
    pub id: i64,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub workout_id: Option<i64>,
    #[serde(default)]
    pub title: Option<String>,
}

/// Which Garmin workout a schedule action refers to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkoutRef {
    /// An existing Garmin workout id (reused).
    Existing(i64),
    /// The workout uploaded (or re-uploaded) for this template key in this sync.
    Uploaded(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkoutUpload {
    pub key: String,
    pub payload: Value,
}

/// Delete `delete_workout_id` (which also drops its calendar entries), then
/// upload `payload`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkoutReplace {
    pub key: String,
    pub delete_workout_id: i64,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkoutReuse {
    pub key: String,
    pub workout_id: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScheduleAction {
    pub date: String,
    pub workout: WorkoutRef,
}

/// What it takes to make the Garmin calendar match the plan. Execute in
/// order: `replace` + `upload` (collect new ids per key), `unschedule`
/// (calendar item ids), then `schedule`.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct SyncActions {
    pub upload: Vec<WorkoutUpload>,
    pub replace: Vec<WorkoutReplace>,
    pub reuse: Vec<WorkoutReuse>,
    pub schedule: Vec<ScheduleAction>,
    pub unschedule: Vec<i64>,
    pub already_scheduled: usize,
}

/// Plans the Garmin sync: upload each plan workout once (reusing a
/// same-named workout whose description still matches, replacing outdated
/// ones), schedule missing entries, and unschedule plan-owned entries (title
/// starts with [`NAME_PREFIX`], date inside the plan window) that the plan no
/// longer wants. `scheduled` should cover every month in [`Plan::months`].
pub fn plan_sync_diff(
    existing: &[GarminWorkout],
    scheduled: &[CalendarItem],
    plan: &Plan,
) -> Result<SyncActions> {
    let by_name: HashMap<&str, &GarminWorkout> = existing
        .iter()
        .map(|w| (w.workout_name.as_str(), w))
        .collect();
    let keys: BTreeSet<&str> = plan
        .days
        .iter()
        .filter_map(|d| d.workout_key.as_deref())
        .collect();

    let mut actions = SyncActions::default();
    let mut refs: BTreeMap<&str, WorkoutRef> = BTreeMap::new();
    let mut deleted: HashSet<i64> = HashSet::new();
    for key in keys {
        let def = plan
            .workout(key)
            .ok_or_else(|| Error::Invalid(format!("plan references unknown workout {key:?}")))?;
        let payload = def.payload();
        let description = def.garmin_description();
        let old = by_name.get(def.garmin_name().as_str()).copied();
        match old {
            Some(old) if old.description.as_deref().unwrap_or("") == description => {
                refs.insert(key, WorkoutRef::Existing(old.workout_id));
                actions.reuse.push(WorkoutReuse {
                    key: key.into(),
                    workout_id: old.workout_id,
                });
            }
            Some(old) => {
                deleted.insert(old.workout_id);
                refs.insert(key, WorkoutRef::Uploaded(key.into()));
                actions.replace.push(WorkoutReplace {
                    key: key.into(),
                    delete_workout_id: old.workout_id,
                    payload,
                });
            }
            None => {
                refs.insert(key, WorkoutRef::Uploaded(key.into()));
                actions.upload.push(WorkoutUpload {
                    key: key.into(),
                    payload,
                });
            }
        }
    }

    let wanted: BTreeSet<(&str, &WorkoutRef)> = plan
        .days
        .iter()
        .filter_map(|d| Some((d.day.as_str(), &refs[d.workout_key.as_deref()?])))
        .collect();
    let (plan_start, plan_end) = plan.window().unwrap_or(("", ""));

    let mut already: HashSet<(&str, i64)> = HashSet::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for item in scheduled {
        let Some(workout_id) = item.workout_id.filter(|id| *id != 0) else {
            continue;
        };
        // Month views overlap at the edges; handle each entry once. Entries of
        // a replaced workout vanish with its deletion.
        if !seen.insert(item.id) || deleted.contains(&workout_id) {
            continue;
        }
        let date = item.date.as_deref().unwrap_or("");
        let ours = item.title.as_deref().unwrap_or("").starts_with(NAME_PREFIX)
            && item.date.is_some()
            && plan_start <= date
            && date <= plan_end;
        let is_wanted = wanted.contains(&(date, &WorkoutRef::Existing(workout_id)));
        if ours && !is_wanted {
            actions.unschedule.push(item.id);
        } else {
            already.insert((date, workout_id));
        }
    }

    for (date, workout) in wanted {
        if let WorkoutRef::Existing(id) = workout
            && already.contains(&(date, *id))
        {
            actions.already_scheduled += 1;
            continue;
        }
        actions.schedule.push(ScheduleAction {
            date: date.into(),
            workout: workout.clone(),
        });
    }
    Ok(actions)
}
