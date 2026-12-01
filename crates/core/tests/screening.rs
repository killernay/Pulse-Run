//! Screening and Clearance: the six prototype scenarios, persistence and the plan gate.

use chrono::{Months, NaiveDate};
use pulse_core::doctor::PROFILE_KEY;
use pulse_core::plan::Plan;
use pulse_core::screening::{
    self, Advisory, Answers, Condition, Headline, Intensity, Outcome, Rescreen, STRIDES_KEY,
    Symptom,
};
use serde_json::json;
use store::Store;

fn d0() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 10).unwrap()
}

fn months(n: u32) -> NaiveDate {
    d0().checked_add_months(Months::new(n)).unwrap()
}

fn mem() -> Store {
    Store::open_in_memory().unwrap()
}

fn answers(active: bool, conditions: &[Condition], symptoms: &[Symptom]) -> Answers {
    Answers {
        active,
        conditions: conditions.to_vec(),
        symptoms: symptoms.to_vec(),
        ..Default::default()
    }
}

fn has_plan(s: &Store) -> bool {
    !s.plan_range("0000-01-01", "9999-12-31").unwrap().is_empty()
}

#[test]
fn healthy_needs_no_doctor_and_gets_the_plan() {
    let s = mem();
    let up = screening::submit(&s, &answers(true, &[], &[]), d0(), false).unwrap();
    let d = &up.status.decision;
    assert_eq!(d.outcome, Some(Outcome::None));
    assert_eq!(d.headline, Some(Headline::Ok));
    assert!(d.plan_allowed && d.push_allowed && d.strides_allowed);
    assert_eq!(d.rescreen, None);
    assert!(up.plan_seeded);
    assert!(has_plan(&s));
    assert_eq!(up.status.next_due.as_deref(), Some("2027-01-10"));
}

#[test]
fn a_ride_plan_waits_for_ride_zones() {
    use pulse_core::sport::{self, PRIMARY_SPORT_KEY, Sport};
    let s = mem();
    s.set_setting(PRIMARY_SPORT_KEY, &Sport::Ride).unwrap();
    let up = screening::submit(&s, &answers(true, &[], &[]), d0(), false).unwrap();
    assert!(up.status.decision.plan_allowed);
    assert!(!up.plan_seeded, "no ride zones yet");
    assert!(!has_plan(&s));

    s.set_setting(
        PROFILE_KEY,
        &json!({ "ride_zones": { "same_as_run": true } }),
    )
    .unwrap();
    assert!(screening::seed_plan_if_allowed(&s, d0()).unwrap());
    let plan = Plan::load(&s).unwrap();
    assert!(plan.days.iter().any(|d| d.kind.sport() == Some(Sport::Ride)));
    assert!(plan.days.iter().all(|d| d.kind.sport() != Some(Sport::Run)));
    assert_eq!(sport::primary_sport(&s).unwrap(), Sport::Ride);
}

#[test]
fn af_inactive_needs_a_doctor_then_a_clearance_creates_the_plan() {
    let s = mem();
    let up = screening::submit(&s, &answers(false, &[Condition::Heart], &[]), d0(), false).unwrap();
    let d = &up.status.decision;
    assert_eq!(d.outcome, Some(Outcome::BeforeAny));
    assert_eq!(d.headline, Some(Headline::SeeDoctorFirst));
    assert!(!d.plan_allowed && !d.push_allowed && !d.strides_allowed);
    assert!(!up.plan_seeded);
    assert!(!has_plan(&s));

    let up = screening::record_clearance(&s, d0(), d0()).unwrap();
    let d = &up.status.decision;
    assert_eq!(d.outcome, Some(Outcome::BeforeAny));
    assert_eq!(d.headline, Some(Headline::Cleared));
    assert!(d.cleared && d.cleared_for_outcome && d.plan_allowed && d.strides_allowed);
    assert!(up.plan_seeded);
    assert!(has_plan(&s));
}

#[test]
fn af_active_wanting_vigorous_stays_moderate_until_cleared() {
    let s = mem();
    let a = Answers {
        intensity: Intensity::Vigorous,
        ..answers(true, &[Condition::Heart], &[])
    };
    let up = screening::submit(&s, &a, d0(), false).unwrap();
    let d = &up.status.decision;
    assert_eq!(d.outcome, Some(Outcome::BeforeVigorous));
    assert_eq!(d.headline, Some(Headline::ModerateOnly));
    assert!(d.plan_allowed);
    assert_eq!(d.max_intensity, Some(Intensity::Moderate));
    assert!(!d.strides_allowed, "strides need a clearance");
    assert!(up.plan_seeded);

    let d = screening::record_clearance(&s, d0(), d0())
        .unwrap()
        .status
        .decision;
    assert_eq!(d.headline, Some(Headline::Cleared));
    assert_eq!(d.max_intensity, Some(Intensity::Vigorous));
    assert!(d.strides_allowed);
}

#[test]
fn known_stable_af_palpitations_policy_b() {
    let s = mem();
    let a = answers(true, &[Condition::Heart], &[Symptom::PalpKnownAf]);
    let d = screening::submit(&s, &a, d0(), false)
        .unwrap()
        .status
        .decision;
    // No clearance yet: the palpitations count (ACSM as written).
    assert_eq!(d.outcome, Some(Outcome::StopAndSee));
    assert_eq!(d.counted_symptoms, vec![Symptom::PalpKnownAf]);
    assert!(!d.plan_allowed);

    let d = screening::record_clearance(&s, d0(), d0())
        .unwrap()
        .status
        .decision;
    assert!(d.counted_symptoms.is_empty());
    assert_eq!(d.outcome, Some(Outcome::BeforeVigorous));
    assert!(d.plan_allowed && d.strides_allowed);

    // Six months later the same answers again: the clearance still covers them.
    let up = screening::submit(&s, &a, months(6), false).unwrap();
    assert_eq!(
        up.status.latest.as_ref().unwrap().outcome,
        Outcome::BeforeVigorous
    );
    let c = up.status.clearance.as_ref().unwrap();
    assert!(c.valid && !c.symptoms_changed);
    assert!(up.status.decision.plan_allowed);

    // New or worse palpitations always count and end the clearance.
    let a = answers(true, &[Condition::Heart], &[Symptom::PalpNew]);
    let up = screening::submit(&s, &a, months(7), false).unwrap();
    let c = up.status.clearance.as_ref().unwrap();
    assert!(!c.valid && c.symptoms_changed && !c.expired);
    assert_eq!(up.status.decision.outcome, Some(Outcome::StopAndSee));
    assert!(!up.status.decision.plan_allowed);
}

#[test]
fn clearance_and_screening_expire_after_a_year() {
    let s = mem();
    screening::record_clearance(&s, d0(), d0()).unwrap();
    let d = screening::submit(
        &s,
        &answers(false, &[Condition::Diabetes], &[]),
        d0(),
        false,
    )
    .unwrap()
    .status
    .decision;
    assert_eq!(d.outcome, Some(Outcome::BeforeAny));
    assert!(d.plan_allowed);

    let st = screening::status(&s, months(6)).unwrap();
    assert!(st.decision.plan_allowed);
    assert_eq!(st.decision.rescreen, None);

    let st = screening::status(&s, months(12)).unwrap();
    let c = st.clearance.as_ref().unwrap();
    assert!(c.expired && !c.valid);
    assert_eq!(c.expires, "2027-01-10");
    assert!(!st.decision.plan_allowed && !st.decision.push_allowed);
    assert_eq!(st.decision.rescreen, Some(Rescreen::TwelveMonths));
}

#[test]
fn new_chest_pain_stops_training_despite_the_clearance() {
    let s = mem();
    screening::record_clearance(&s, d0(), d0()).unwrap();
    let d = screening::submit(&s, &answers(true, &[Condition::Heart], &[]), d0(), false)
        .unwrap()
        .status
        .decision;
    assert_eq!(d.headline, Some(Headline::Cleared));
    assert!(d.strides_allowed);

    let up = screening::submit(
        &s,
        &answers(true, &[Condition::Heart], &[Symptom::Chest]),
        d0(),
        true,
    )
    .unwrap();
    let d = &up.status.decision;
    assert_eq!(d.outcome, Some(Outcome::StopAndSee));
    assert_eq!(d.headline, Some(Headline::Stop));
    assert!(!d.cleared && !d.plan_allowed && !d.push_allowed && !d.strides_allowed);
    assert!(up.status.clearance.unwrap().symptoms_changed);
}

#[test]
fn symptom_driven_outcome_needs_a_clearance_on_or_after_the_screening() {
    let s = mem();
    let a = answers(false, &[], &[Symptom::Breath]);
    let d = screening::submit(&s, &a, d0(), false)
        .unwrap()
        .status
        .decision;
    assert_eq!(d.outcome, Some(Outcome::BeforeAny));
    assert!(!d.plan_allowed);

    // A clearance dated before the screening does not cover its symptoms.
    let d = screening::record_clearance(&s, d0().pred_opt().unwrap(), d0())
        .unwrap()
        .status
        .decision;
    assert!(d.cleared && !d.cleared_for_outcome && !d.plan_allowed);

    let d = screening::record_clearance(&s, d0(), d0())
        .unwrap()
        .status
        .decision;
    assert!(d.cleared_for_outcome && d.plan_allowed);

    // The same, unchanged symptom a month later needs a new visit.
    let up = screening::submit(&s, &a, months(1), false).unwrap();
    let c = up.status.clearance.as_ref().unwrap();
    assert!(c.valid && !c.symptoms_changed);
    assert!(!up.status.decision.cleared_for_outcome && !up.status.decision.plan_allowed);

    assert!(screening::record_clearance(&s, months(3), months(2)).is_err());
}

#[test]
fn advisory_answers_advise_but_never_block() {
    let s = mem();
    let a = Answers {
        advisory: vec![Advisory::Illness, Advisory::Pregnancy, Advisory::Illness],
        ..answers(true, &[], &[])
    };
    let d = screening::submit(&s, &a, d0(), false)
        .unwrap()
        .status
        .decision;
    assert_eq!(d.advice, vec![Advisory::Pregnancy, Advisory::Illness]);
    assert!(d.plan_allowed);
}

#[test]
fn screenings_and_clearances_persist_with_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pulse.db");
    let full = Answers {
        active: false,
        conditions: vec![Condition::Heart, Condition::Kidney],
        symptoms: vec![Symptom::PalpKnownAf, Symptom::Ankle],
        advisory: vec![Advisory::Injury],
        intensity: Intensity::Light,
    };
    {
        let s = Store::open(&path).unwrap();
        screening::submit(&s, &answers(true, &[], &[]), d0(), false).unwrap();
        screening::record_clearance(&s, d0(), d0()).unwrap();
        screening::submit(&s, &full, months(1), true).unwrap();
        screening::record_clearance(&s, months(2), months(2)).unwrap();
    }
    let s = Store::open(&path).unwrap();
    let history = screening::history(&s).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].answers, answers(true, &[], &[]));
    assert_eq!(history[0].outcome, Outcome::None);
    assert_eq!(
        (history[1].day.as_str(), history[1].new_symptom),
        ("2026-02-10", true)
    );
    assert_eq!(history[1].answers, full);
    assert_eq!(history[1].outcome, Outcome::BeforeAny);

    let clearances = s.clearances().unwrap();
    assert_eq!(clearances.len(), 2);
    assert_eq!(clearances[0].after_screening_id, Some(history[0].id));
    assert_eq!(clearances[1].after_screening_id, Some(history[1].id));

    let st = screening::status(&s, months(2)).unwrap();
    assert_eq!(st.latest.unwrap().answers, full);
    let c = st.clearance.unwrap();
    assert_eq!(c.day, "2026-03-10");
    assert!(c.valid && !c.symptoms_changed);
    assert!(st.decision.plan_allowed);
}

#[test]
fn no_plan_is_seeded_before_an_allowing_screening() {
    let s = mem();
    assert!(!screening::seed_plan_if_allowed(&s, d0()).unwrap());
    assert!(!has_plan(&s));
    let st = screening::status(&s, d0()).unwrap();
    assert_eq!(st.decision.rescreen, Some(Rescreen::NeverScreened));
    assert!(!st.decision.plan_allowed);

    let up = screening::submit(&s, &answers(true, &[], &[Symptom::Dizzy]), d0(), false).unwrap();
    assert!(!up.plan_seeded);
    assert!(!screening::seed_plan_if_allowed(&s, d0()).unwrap());
    assert!(!has_plan(&s));

    let up = screening::submit(&s, &answers(true, &[], &[]), d0(), false).unwrap();
    assert!(up.plan_seeded);
    let plan = Plan::load(&s).unwrap();
    assert_eq!(plan.days.first().unwrap().day, "2026-01-10"); // a Saturday
    // Already seeded: nothing more.
    assert!(!screening::seed_plan_if_allowed(&s, d0()).unwrap());
}

#[test]
fn existing_plan_without_screening_trains_without_strides() {
    let s = mem();
    Plan::af_base(d0()).save(&s).unwrap();
    let st = screening::status(&s, d0()).unwrap();
    assert!(st.decision.push_allowed && !st.decision.strides_allowed);

    let plan = screening::training_plan(&s, d0()).unwrap();
    let keys: Vec<_> = plan
        .days
        .iter()
        .filter_map(|d| d.workout_key.as_deref())
        .collect();
    assert!(!keys.contains(&STRIDES_KEY));
    assert!(keys.contains(&"rw5x6"));
    let rw = plan.workout("rw5x6").unwrap();
    assert_eq!(rw.duration_secs(), 300 + 6 * 360 + 300);
    // Same number of workout days as stored.
    assert_eq!(
        keys.len(),
        Plan::load(&s)
            .unwrap()
            .days
            .iter()
            .filter(|d| d.workout_key.is_some())
            .count()
    );

    let strides_day = Plan::load(&s)
        .unwrap()
        .days
        .into_iter()
        .find(|d| d.workout_key.as_deref() == Some(STRIDES_KEY))
        .unwrap();
    let day = screening::training_day(&s, d0(), strides_day.clone()).unwrap();
    assert_eq!(day.workout_key.as_deref(), Some("rw5x6"));
    assert_eq!(day.day, strides_day.day);

    // A healthy Screening brings the strides back.
    screening::submit(&s, &answers(true, &[], &[]), d0(), false).unwrap();
    assert_eq!(
        screening::training_day(&s, d0(), strides_day.clone()).unwrap(),
        strides_day
    );
    assert_eq!(
        screening::training_plan(&s, d0()).unwrap().days,
        Plan::load(&s).unwrap().days
    );
}

#[test]
fn editing_profile_conditions_asks_for_a_new_screening() {
    let s = mem();
    s.set_setting(PROFILE_KEY, &json!({ "conditions": ["AF"] }))
        .unwrap();
    screening::submit(&s, &answers(true, &[Condition::Heart], &[]), d0(), false).unwrap();
    s.set_setting(PROFILE_KEY, &json!({ "conditions": [" af "] }))
        .unwrap();
    assert_eq!(screening::status(&s, d0()).unwrap().decision.rescreen, None);

    s.set_setting(
        PROFILE_KEY,
        &json!({ "conditions": ["AF", "Hypertension"] }),
    )
    .unwrap();
    assert_eq!(
        screening::status(&s, d0()).unwrap().decision.rescreen,
        Some(Rescreen::ConditionsChanged)
    );
}

#[test]
fn doctor_report_has_the_screening_section() {
    let s = mem();
    assert!(
        pulse_core::doctor::report(&s, d0(), 30)
            .unwrap()
            .screening
            .is_none()
    );
    screening::record_clearance(&s, d0(), d0()).unwrap();
    screening::submit(&s, &answers(false, &[Condition::Heart], &[]), d0(), false).unwrap();
    let r = pulse_core::doctor::report(&s, months(13), 30).unwrap();
    let sec = r.screening.unwrap();
    assert_eq!(sec.latest.unwrap().day, "2026-01-10");
    assert!(sec.clearance.unwrap().expired);
    let j = serde_json::to_value(pulse_core::doctor::report(&s, d0(), 30).unwrap()).unwrap();
    assert_eq!(j["screening"]["latest"]["outcome"], "before_any");
    assert_eq!(
        j["screening"]["latest"]["answers"]["conditions"],
        json!(["heart"])
    );
    assert_eq!(j["screening"]["clearance"]["day"], "2026-01-10");
}
