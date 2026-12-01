//! Pre-exercise Screening and the doctor's Clearance.
//!
//! The decision follows the ACSM 2015 pre-participation logic (Riebe et al.,
//! MSSE 2015): regular exercise, known heart/vascular, metabolic (diabetes) or
//! kidney disease, and current symptoms decide whether a doctor's OK is needed
//! before training. The questions are Pulse Run's own wording. Three extra
//! questions (injury, pregnancy, current illness) only produce advice.
//!
//! On top of ACSM (policy B, to be reviewed by a physician): known, stable AF
//! palpitations do not count as a symptom while a Clearance from the last 12
//! months is on file. New or worse palpitations always count.
//!
//! A Clearance lasts 12 months and ends early when a new or worse symptom is
//! reported after it. When the latest Screening's outcome is driven by
//! symptoms, the Clearance must be dated on or after that Screening.
//!
//! No plan is created before a Screening that allows one has been submitted
//! ([`seed_plan_if_allowed`]); strides stay out of the plan until the outcome
//! is `none` or a Clearance covers it ([`training_plan`]).

use std::collections::BTreeSet;

use chrono::{Months, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::{NewScreening, PlanDay, Store};

use crate::doctor::Profile;
use crate::plan::{self, Plan};
use crate::{Error, Result};

/// How long a Clearance lasts, and how often the Screening is repeated.
pub const VALID_MONTHS: u32 = 12;
/// The plan workout that carries strides.
pub const STRIDES_KEY: &str = "rw5x6_strides";

/// Disease a doctor has diagnosed (ACSM: cardiovascular, metabolic, renal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// Heart or blood-vessel disease, AF included.
    Heart,
    Diabetes,
    Kidney,
}

/// A current sign or symptom, at rest or during exertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symptom {
    /// Pain, pressure or tightness in the chest, neck, jaw or arms.
    Chest,
    /// Breathlessness at rest or with mild exertion.
    Breath,
    /// Dizziness, light-headedness or fainting.
    Dizzy,
    /// New palpitations, or palpitations worse than before.
    PalpNew,
    /// The known, stable palpitations of AF the doctor already knows about.
    PalpKnownAf,
    /// Ankle swelling.
    Ankle,
    /// Unusual fatigue with usual activities.
    Fatigue,
}

/// Advice-only questions outside ACSM; they never block a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Advisory {
    /// A muscle or joint injury.
    Injury,
    Pregnancy,
    /// Currently ill (e.g. a cold or fever).
    Illness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intensity {
    Light,
    /// The Pulse Run plan.
    #[default]
    Moderate,
    Vigorous,
}

/// One set of Screening answers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Answers {
    /// At least 30 minutes of moderate exercise, 3 days a week, for the last 3 months.
    pub active: bool,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub symptoms: Vec<Symptom>,
    #[serde(default)]
    pub advisory: Vec<Advisory>,
    /// How hard the user wants to train.
    #[serde(default)]
    pub intensity: Intensity,
}

/// What the ACSM logic asks for before training.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No doctor's OK needed.
    None,
    /// Moderate training may continue; vigorous needs a doctor's OK.
    BeforeVigorous,
    /// See a doctor before starting any training.
    BeforeAny,
    /// Stop exercising and see a doctor.
    StopAndSee,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::None => "none",
            Outcome::BeforeVigorous => "before_vigorous",
            Outcome::BeforeAny => "before_any",
            Outcome::StopAndSee => "stop_and_see",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "none" => Outcome::None,
            "before_vigorous" => Outcome::BeforeVigorous,
            "before_any" => Outcome::BeforeAny,
            "stop_and_see" => Outcome::StopAndSee,
            _ => return None,
        })
    }
}

/// Which ACSM branch led to the outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ActiveSymptoms,
    ActiveDisease,
    ActiveHealthy,
    InactiveSymptoms,
    InactiveDisease,
    InactiveHealthy,
}

/// What the app does with the outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Headline {
    /// Stop exercising and see a doctor; no plan.
    Stop,
    /// See a doctor (and get an HR cap) before starting; no plan.
    SeeDoctorFirst,
    /// Wanted vigorous, but only moderate until a doctor's OK.
    ModerateOnly,
    /// A moderate plan is fine.
    Moderate,
    /// The doctor's OK covers it.
    Cleared,
    Ok,
}

/// Why the Screening should be answered again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rescreen {
    NeverScreened,
    /// 12 months since the last Screening.
    TwelveMonths,
    /// The profile's conditions were edited since the last Screening.
    ConditionsChanged,
}

/// Everything the decision depends on (the prototype's state, with dates).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// Answers of the latest submitted Screening.
    pub answers: Option<Answers>,
    pub screened_on: Option<NaiveDate>,
    /// Date of the latest Clearance.
    pub clearance_on: Option<NaiveDate>,
    /// A new or worse symptom was reported after the Clearance was recorded.
    pub symptoms_changed_since_clearance: bool,
    pub profile_conditions_changed: bool,
}

fn plus_valid(d: NaiveDate) -> NaiveDate {
    d.checked_add_months(Months::new(VALID_MONTHS))
        .unwrap_or(NaiveDate::MAX)
}

impl State {
    /// A Clearance counts for 12 months, unless a new or worse symptom appeared after it.
    pub fn clearance_valid(&self, today: NaiveDate) -> bool {
        self.clearance_on
            .is_some_and(|c| today < plus_valid(c) && !self.symptoms_changed_since_clearance)
    }

    /// A valid Clearance dated on or after the latest Screening.
    fn clearance_fresh(&self, today: NaiveDate) -> bool {
        self.clearance_valid(today)
            && matches!((self.clearance_on, self.screened_on), (Some(c), Some(s)) if c >= s)
    }

    /// Symptoms that count for the ACSM decision: all ticked ones, except known
    /// stable AF palpitations while a Clearance is valid (policy B).
    pub fn counted_symptoms(&self, today: NaiveDate) -> Vec<Symptom> {
        let cleared = self.clearance_valid(today);
        self.answers
            .iter()
            .flat_map(|a| &a.symptoms)
            .copied()
            .filter(|s| *s != Symptom::PalpKnownAf || !cleared)
            .collect()
    }

    pub fn rescreen(&self, today: NaiveDate) -> Option<Rescreen> {
        let Some(screened) = self.screened_on.filter(|_| self.answers.is_some()) else {
            return Some(Rescreen::NeverScreened);
        };
        if today >= plus_valid(screened) {
            Some(Rescreen::TwelveMonths)
        } else if self.profile_conditions_changed {
            Some(Rescreen::ConditionsChanged)
        } else {
            None
        }
    }
}

/// The ACSM branch for `answers`, given whether any symptom counts.
pub fn requirement(answers: &Answers, symptoms: bool) -> (Outcome, Reason) {
    let disease = !answers.conditions.is_empty();
    match (answers.active, symptoms, disease) {
        (true, true, _) => (Outcome::StopAndSee, Reason::ActiveSymptoms),
        (true, false, true) => (Outcome::BeforeVigorous, Reason::ActiveDisease),
        (true, false, false) => (Outcome::None, Reason::ActiveHealthy),
        (false, true, _) => (Outcome::BeforeAny, Reason::InactiveSymptoms),
        (false, false, true) => (Outcome::BeforeAny, Reason::InactiveDisease),
        (false, false, false) => (Outcome::None, Reason::InactiveHealthy),
    }
}

/// The live decision on `today`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decision {
    /// `None` until a Screening has been submitted.
    pub outcome: Option<Outcome>,
    pub reason: Option<Reason>,
    pub headline: Option<Headline>,
    pub counted_symptoms: Vec<Symptom>,
    /// A Clearance is on file and still valid.
    pub cleared: bool,
    /// The Clearance covers this outcome (dated on/after a symptom-driven Screening).
    pub cleared_for_outcome: bool,
    /// A plan may be created.
    pub plan_allowed: bool,
    /// The plan may be sent to the watch: allowed, or no Screening yet (existing plans stay).
    pub push_allowed: bool,
    pub max_intensity: Option<Intensity>,
    /// Sessions harder than usual (strides) are on.
    pub strides_allowed: bool,
    /// Advice-only answers (rest or take care; never blocks).
    pub advice: Vec<Advisory>,
    pub rescreen: Option<Rescreen>,
}

pub fn decide(state: &State, today: NaiveDate) -> Decision {
    let cleared = state.clearance_valid(today);
    let rescreen = state.rescreen(today);
    let Some(answers) = state
        .answers
        .as_ref()
        .filter(|_| state.screened_on.is_some())
    else {
        return Decision {
            outcome: None,
            reason: None,
            headline: None,
            counted_symptoms: Vec::new(),
            cleared,
            cleared_for_outcome: false,
            plan_allowed: false,
            push_allowed: true,
            max_intensity: None,
            strides_allowed: false,
            advice: Vec::new(),
            rescreen,
        };
    };
    let counted = state.counted_symptoms(today);
    let (outcome, reason) = requirement(answers, !counted.is_empty());
    let cleared_for_outcome = if counted.is_empty() {
        cleared
    } else {
        state.clearance_fresh(today)
    };
    let (headline, plan_allowed, max_intensity) = match outcome {
        Outcome::StopAndSee if !cleared_for_outcome => (Headline::Stop, false, None),
        Outcome::BeforeAny if !cleared_for_outcome => (Headline::SeeDoctorFirst, false, None),
        Outcome::BeforeVigorous if !cleared_for_outcome => (
            if answers.intensity == Intensity::Vigorous {
                Headline::ModerateOnly
            } else {
                Headline::Moderate
            },
            true,
            Some(Intensity::Moderate),
        ),
        _ => (
            if cleared && outcome != Outcome::None {
                Headline::Cleared
            } else {
                Headline::Ok
            },
            true,
            Some(answers.intensity),
        ),
    };
    let mut advice = answers.advisory.clone();
    advice.sort_unstable();
    advice.dedup();
    Decision {
        outcome: Some(outcome),
        reason: Some(reason),
        headline: Some(headline),
        counted_symptoms: counted,
        cleared,
        cleared_for_outcome,
        plan_allowed,
        push_allowed: plan_allowed,
        max_intensity,
        strides_allowed: plan_allowed && (outcome == Outcome::None || cleared_for_outcome),
        advice,
        rescreen,
    }
}

// ------------------------------------------------------------------ stored history

/// A submitted Screening.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub id: i64,
    pub day: String,
    pub answers: Answers,
    /// The outcome when it was submitted.
    pub outcome: Outcome,
    pub new_symptom: bool,
}

/// The latest Clearance and whether it still counts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClearanceInfo {
    pub day: String,
    /// First day it no longer counts.
    pub expires: String,
    pub valid: bool,
    /// 12 months have passed.
    pub expired: bool,
    /// A new or worse symptom was reported after it.
    pub symptoms_changed: bool,
}

/// Screening state for the UI and the doctor report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub latest: Option<Record>,
    pub clearance: Option<ClearanceInfo>,
    pub decision: Decision,
    /// When the next Screening is due (12 months after the latest).
    pub next_due: Option<String>,
}

/// Result of a submission or a new Clearance.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Updated {
    pub status: Status,
    /// The primary Sport's base plan was created because a plan is now allowed and none existed.
    pub plan_seeded: bool,
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn parse_day(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| Error::Invalid(format!("date {s:?}: {e}")))
}

fn record(row: &store::Screening) -> Result<Record> {
    Ok(Record {
        id: row.id,
        day: row.day.clone(),
        answers: serde_json::from_value(row.answers.clone())?,
        outcome: Outcome::parse(&row.outcome)
            .ok_or_else(|| Error::Invalid(format!("screening outcome {:?}", row.outcome)))?,
        new_symptom: row.new_symptom,
    })
}

/// Profile conditions as a sorted set of trimmed, lower-cased names.
fn condition_set(v: Option<&Value>) -> BTreeSet<String> {
    let name = |v: &Value| match v {
        Value::String(s) => s.trim().to_lowercase(),
        other => other.to_string(),
    };
    match v {
        Some(Value::Array(items)) => items.iter().map(name).collect(),
        Some(Value::Null) | None => BTreeSet::new(),
        Some(other) => BTreeSet::from([name(other)]),
    }
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect()
}

/// A symptom (other than known stable AF palpitations) reported after `clearance`
/// that was not in the Screening it was given on, or a "new symptom" report.
fn symptoms_changed(records: &[Record], clearance: &store::Clearance) -> bool {
    let after = clearance.after_screening_id;
    let baseline: BTreeSet<Symptom> = records
        .iter()
        .find(|r| Some(r.id) == after)
        .map(|r| r.answers.symptoms.iter().copied().collect())
        .unwrap_or_default();
    records
        .iter()
        .filter(|r| after.is_none_or(|id| r.id > id))
        .any(|r| {
            r.new_symptom
                || r.answers
                    .symptoms
                    .iter()
                    .any(|s| *s != Symptom::PalpKnownAf && !baseline.contains(s))
        })
}

/// Stored history plus the current profile conditions.
struct Loaded {
    records: Vec<Record>,
    /// Profile conditions saved with the latest Screening.
    latest_conditions: Option<Value>,
    clearance: Option<store::Clearance>,
    conditions: Value,
}

impl Loaded {
    fn read(store: &Store) -> Result<Self> {
        let rows = store.screenings()?;
        let records = rows.iter().map(record).collect::<Result<_>>()?;
        Ok(Self {
            records,
            latest_conditions: rows.last().map(|r| r.profile_conditions.clone()),
            clearance: store.latest_clearance()?,
            conditions: Profile::load(store)?
                .conditions
                .unwrap_or(Value::Array(Vec::new())),
        })
    }

    fn state(&self) -> Result<State> {
        let latest = self.records.last();
        Ok(State {
            answers: latest.map(|r| r.answers.clone()),
            screened_on: latest.map(|r| parse_day(&r.day)).transpose()?,
            clearance_on: self
                .clearance
                .as_ref()
                .map(|c| parse_day(&c.day))
                .transpose()?,
            symptoms_changed_since_clearance: self
                .clearance
                .as_ref()
                .is_some_and(|c| symptoms_changed(&self.records, c)),
            profile_conditions_changed: self
                .latest_conditions
                .as_ref()
                .is_some_and(|c| condition_set(Some(c)) != condition_set(Some(&self.conditions))),
        })
    }

    fn status(&self, today: NaiveDate) -> Result<Status> {
        let state = self.state()?;
        let clearance = match (&self.clearance, state.clearance_on) {
            (Some(c), Some(on)) => {
                let expires = plus_valid(on);
                Some(ClearanceInfo {
                    day: c.day.clone(),
                    expires: iso(expires),
                    valid: state.clearance_valid(today),
                    expired: today >= expires,
                    symptoms_changed: state.symptoms_changed_since_clearance,
                })
            }
            _ => None,
        };
        Ok(Status {
            latest: self.records.last().cloned(),
            clearance,
            next_due: state.screened_on.map(|d| iso(plus_valid(d))),
            decision: decide(&state, today),
        })
    }
}

/// The current Screening state on `today`.
pub fn status(store: &Store, today: NaiveDate) -> Result<Status> {
    Loaded::read(store)?.status(today)
}

/// Every submitted Screening, oldest first.
pub fn history(store: &Store) -> Result<Vec<Record>> {
    store.screenings()?.iter().map(record).collect()
}

/// Records `answers` as submitted on `today` (with `new_symptom` when the user
/// reported a new or worse symptom), then seeds the plan if it is now allowed.
pub fn submit(
    store: &Store,
    answers: &Answers,
    today: NaiveDate,
    new_symptom: bool,
) -> Result<Updated> {
    let mut loaded = Loaded::read(store)?;
    // Decide with the new answers in place, so the stored outcome is the one shown.
    loaded.records.push(Record {
        id: i64::MAX,
        day: iso(today),
        answers: answers.clone(),
        outcome: Outcome::None,
        new_symptom,
    });
    loaded.latest_conditions = Some(loaded.conditions.clone());
    let outcome = decide(&loaded.state()?, today)
        .outcome
        .expect("a submitted screening has an outcome");
    store.insert_screening(&NewScreening {
        day: iso(today),
        answers: serde_json::to_value(answers)?,
        outcome: outcome.as_str().into(),
        profile_conditions: loaded.conditions,
        new_symptom,
    })?;
    updated(store, today)
}

/// Records a doctor's Clearance dated `day` (not after `today`), then seeds the
/// plan if it is now allowed.
pub fn record_clearance(store: &Store, day: NaiveDate, today: NaiveDate) -> Result<Updated> {
    if day > today {
        return Err(Error::Invalid(format!(
            "the clearance date {day} is in the future"
        )));
    }
    store.insert_clearance(&iso(day))?;
    updated(store, today)
}

fn updated(store: &Store, today: NaiveDate) -> Result<Updated> {
    let plan_seeded = seed_plan_if_allowed(store, today)?;
    Ok(Updated {
        status: status(store, today)?,
        plan_seeded,
    })
}

/// Creates the primary Sport's base plan when there is none and the latest Screening
/// allows one. Returns whether it did. Before any Screening, no plan is created; a Ride
/// plan also waits for ride zones in the profile.
pub fn seed_plan_if_allowed(store: &Store, today: NaiveDate) -> Result<bool> {
    if !store.plan_range("0000-01-01", "9999-12-31")?.is_empty()
        || !status(store, today)?.decision.plan_allowed
    {
        return Ok(false);
    }
    let sport = crate::sport::primary_sport(store)?;
    let profile = crate::sport::profile_json(store)?;
    match Plan::base(sport, Plan::af_base_start(today), &profile) {
        Ok(plan) => plan.save(store)?,
        Err(Error::NoRideZones) => return Ok(false),
        Err(e) => return Err(e),
    }
    Ok(true)
}

/// `day` with its strides workout replaced by [`plan::rw5x6`].
pub fn strides_free_day(day: PlanDay) -> PlanDay {
    if day.workout_key.as_deref() != Some(STRIDES_KEY) {
        return day;
    }
    PlanDay {
        title: "Easy วิ่ง/เดิน 5/1 × 6".into(),
        detail: "~46′ · HR เฉลี่ย ≤ 128 · ยังไม่มี Strides จนกว่าหมออนุญาต".into(),
        workout_key: Some(plan::rw5x6().key),
        ..day
    }
}

/// `plan` without strides: every strides day uses [`plan::rw5x6`] instead.
pub fn strides_free(mut plan: Plan) -> Plan {
    if !plan
        .days
        .iter()
        .any(|d| d.workout_key.as_deref() == Some(STRIDES_KEY))
    {
        return plan;
    }
    plan.days = plan.days.into_iter().map(strides_free_day).collect();
    let rw = plan::rw5x6();
    if plan.workout(&rw.key).is_none() {
        plan.workouts.push(rw);
    }
    plan
}

/// The stored plan as it is trained and sent to the watch on `today`: without
/// strides unless the Screening allows them.
pub fn training_plan(store: &Store, today: NaiveDate) -> Result<Plan> {
    let plan = Plan::load(store)?;
    Ok(if status(store, today)?.decision.strides_allowed {
        plan
    } else {
        strides_free(plan)
    })
}

/// One stored plan day as it is trained on `today` (see [`training_plan`]).
pub fn training_day(store: &Store, today: NaiveDate, day: PlanDay) -> Result<PlanDay> {
    if day.workout_key.as_deref() != Some(STRIDES_KEY)
        || status(store, today)?.decision.strides_allowed
    {
        return Ok(day);
    }
    Ok(strides_free_day(day))
}

/// The doctor report's "Pre-exercise screening" section; `None` before any Screening.
pub fn report_section(store: &Store, today: NaiveDate) -> Result<Option<Status>> {
    let status = status(store, today)?;
    Ok(status.latest.is_some().then_some(status))
}
