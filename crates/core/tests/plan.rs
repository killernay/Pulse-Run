use chrono::NaiveDate;
use pulse_core::plan::{
    CalendarItem, GarminWorkout, Plan, Step, WorkoutDef, WorkoutRef, library, long_reps,
    plan_sync_diff, refresh_ride_workouts, ride_library, ride_workout,
};
use pulse_core::sport::{self, Sport};
use serde_json::Value;
use store::{PlanDay, PlanKind, Store};

/// Produced once by the Python reference (`workout_payload(k) for k in WORKOUTS`).
const GOLDEN: &str = include_str!("fixtures/workout_payloads.json");

#[test]
fn workout_payloads_match_python_golden() {
    let golden: serde_json::Map<String, Value> = serde_json::from_str(GOLDEN).unwrap();
    let lib = library();
    let mut keys: Vec<&str> = lib.iter().map(|w| w.key.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        golden.keys().map(String::as_str).collect::<Vec<_>>(),
        "library keys"
    );
    for w in &lib {
        assert_eq!(w.payload(), golden[&w.key], "payload of {}", w.key);
    }
}

#[test]
fn long_run_rep_math() {
    // round((km / 5.8 * 60 - 10) / (run + 1)), at least 1, ties to even.
    assert_eq!(long_reps(7.0, 3), 16);
    assert_eq!(long_reps(8.0, 3), 18);
    assert_eq!(long_reps(9.0, 4), 17);
    assert_eq!(long_reps(10.0, 5), 16);
    assert_eq!(long_reps(7.0, 5), 10);
    assert_eq!(long_reps(0.5, 3), 1);
}

#[test]
fn description_carries_alert_suffix_only_with_hr_targets() {
    let lib = library();
    let rw = lib.iter().find(|w| w.key == "rw4x9").unwrap();
    assert_eq!(
        rw.garmin_description(),
        "Run 4' easy / walk 1'. Watch HR alert 115-133; keep lap average <= 128."
    );
    let plain = WorkoutDef::new("x", "X", "Just walk.", vec![Step::warmup(60)]);
    assert_eq!(plain.garmin_description(), "Just walk.");
    let test = lib.iter().find(|w| w.key == "test20").unwrap();
    assert!(
        test.garmin_description()
            .ends_with("Watch HR alert 120-133; keep lap average <= 128.")
    );
}

#[test]
fn steps_round_trip_through_store() {
    let s = Store::open_in_memory().unwrap();
    let plan = Plan::af_base(plan_start());
    plan.save(&s).unwrap();
    s.set_garmin_workout("rw4x9", Some(77), Some("old"))
        .unwrap();
    plan.save(&s).unwrap(); // keeps the recorded Garmin id
    assert_eq!(
        s.workout_template("rw4x9")
            .unwrap()
            .unwrap()
            .garmin_workout_id,
        Some(77)
    );

    let loaded = Plan::load(&s).unwrap();
    assert_eq!(loaded.days, plan.days);
    for w in &plan.workouts {
        assert_eq!(loaded.workout(&w.key).unwrap(), w);
        assert_eq!(loaded.workout(&w.key).unwrap().payload(), w.payload());
    }
    assert_eq!(plan.months(), vec![(2026, 11), (2026, 12)]);
    let views = plan.day_views();
    let d = views.iter().find(|v| v.date == "2026-11-26").unwrap();
    assert_eq!((d.weekday.as_str(), d.est_min), ("Thu", Some(55)));
}

fn day(d: &str, key: Option<&str>) -> PlanDay {
    PlanDay {
        day: d.into(),
        kind: if key.is_some() {
            PlanKind::Run
        } else {
            PlanKind::Rest
        },
        title: "t".into(),
        detail: String::new(),
        workout_key: key.map(Into::into),
    }
}

fn small_plan() -> Plan {
    let lib = library();
    let pick = |k: &str| lib.iter().find(|w| w.key == k).unwrap().clone();
    Plan {
        workouts: vec![pick("rw3x7"), pick("rw4x9"), pick("test20")],
        days: vec![
            day("2026-11-10", None),
            day("2026-11-11", Some("rw3x7")),
            day("2026-11-12", Some("rw4x9")),
            day("2026-11-13", Some("test20")),
            day("2026-11-14", Some("rw3x7")),
            day("2026-11-20", None),
        ],
    }
}

fn gw(id: i64, def: &WorkoutDef, description: Option<String>) -> GarminWorkout {
    GarminWorkout {
        workout_id: id,
        workout_name: def.garmin_name(),
        description,
    }
}

fn item(id: i64, date: &str, workout_id: i64, title: &str) -> CalendarItem {
    CalendarItem {
        id,
        date: Some(date.into()),
        workout_id: Some(workout_id),
        title: Some(title.into()),
    }
}

#[test]
fn sync_from_empty_garmin_uploads_and_schedules_everything() {
    let plan = small_plan();
    let a = plan_sync_diff(&[], &[], &plan).unwrap();
    assert_eq!(
        a.upload.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(),
        ["rw3x7", "rw4x9", "test20"]
    );
    assert_eq!(
        a.upload[0].payload,
        plan.workout("rw3x7").unwrap().payload()
    );
    assert!(a.replace.is_empty() && a.reuse.is_empty() && a.unschedule.is_empty());
    let sched: Vec<(&str, &WorkoutRef)> = a
        .schedule
        .iter()
        .map(|s| (s.date.as_str(), &s.workout))
        .collect();
    assert_eq!(
        sched,
        [
            ("2026-11-11", &WorkoutRef::Uploaded("rw3x7".into())),
            ("2026-11-12", &WorkoutRef::Uploaded("rw4x9".into())),
            ("2026-11-13", &WorkoutRef::Uploaded("test20".into())),
            ("2026-11-14", &WorkoutRef::Uploaded("rw3x7".into())),
        ]
    );
    assert_eq!(a.already_scheduled, 0);
}

#[test]
fn sync_reuses_matching_replaces_outdated_and_fixes_calendar() {
    let plan = small_plan();
    let rw3 = plan.workout("rw3x7").unwrap();
    let rw4 = plan.workout("rw4x9").unwrap();
    let existing = vec![
        gw(1, rw3, Some(rw3.garmin_description())), // current → reuse
        gw(2, rw4, Some("Run 4' easy / walk 1'.".into())), // outdated → replace
        GarminWorkout {
            workout_id: 9,
            workout_name: "Someone else's".into(),
            description: None,
        },
    ];
    let items = vec![
        item(100, "2026-11-11", 1, "AF Base · RW 3/1 x7"), // wanted, already there
        item(100, "2026-11-11", 1, "AF Base · RW 3/1 x7"), // month-view overlap duplicate
        item(101, "2026-11-12", 1, "AF Base · RW 3/1 x7"), // ours, not wanted → unschedule
        item(102, "2026-11-12", 2, "AF Base · RW 4/1 x9"), // replaced workout: dropped by delete
        item(103, "2026-11-25", 1, "AF Base · RW 3/1 x7"), // outside plan window → keep
        item(104, "2026-11-13", 9, "Someone else's"),      // not ours → keep
        CalendarItem {
            id: 105,
            date: Some("2026-11-13".into()),
            workout_id: None,
            title: None,
        },
    ];
    let a = plan_sync_diff(&existing, &items, &plan).unwrap();
    assert_eq!(a.reuse.len(), 1);
    assert_eq!(
        (a.reuse[0].key.as_str(), a.reuse[0].workout_id),
        ("rw3x7", 1)
    );
    assert_eq!(a.replace.len(), 1);
    assert_eq!(
        (a.replace[0].key.as_str(), a.replace[0].delete_workout_id),
        ("rw4x9", 2)
    );
    assert_eq!(a.replace[0].payload, rw4.payload());
    assert_eq!(
        a.upload.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(),
        ["test20"]
    );
    assert_eq!(a.unschedule, [101]);
    assert_eq!(a.already_scheduled, 1);
    let sched: Vec<(&str, &WorkoutRef)> = a
        .schedule
        .iter()
        .map(|s| (s.date.as_str(), &s.workout))
        .collect();
    assert_eq!(
        sched,
        [
            ("2026-11-12", &WorkoutRef::Uploaded("rw4x9".into())),
            ("2026-11-13", &WorkoutRef::Uploaded("test20".into())),
            ("2026-11-14", &WorkoutRef::Existing(1)),
        ]
    );
}

#[test]
fn sync_is_a_no_op_when_garmin_matches() {
    let plan = small_plan();
    let mut existing = Vec::new();
    let mut items = Vec::new();
    for (i, w) in plan.workouts.iter().enumerate() {
        existing.push(gw(i as i64 + 1, w, Some(w.garmin_description())));
    }
    for (n, d) in plan.days.iter().enumerate() {
        if let Some(k) = &d.workout_key {
            let id = existing
                .iter()
                .position(|g| g.workout_name == plan.workout(k).unwrap().garmin_name())
                .unwrap() as i64
                + 1;
            items.push(item(
                200 + n as i64,
                &d.day,
                id,
                &plan.workout(k).unwrap().garmin_name(),
            ));
        }
    }
    let a = plan_sync_diff(&existing, &items, &plan).unwrap();
    assert!(
        a.upload.is_empty()
            && a.replace.is_empty()
            && a.schedule.is_empty()
            && a.unschedule.is_empty()
    );
    assert_eq!((a.reuse.len(), a.already_scheduled), (3, 4));
}

#[test]
fn sync_rejects_unknown_workout_keys() {
    let mut plan = small_plan();
    plan.days.push(day("2026-11-15", Some("nope")));
    assert!(plan_sync_diff(&[], &[], &plan).is_err());
}

#[test]
fn garmin_json_deserializes() {
    let w: GarminWorkout = serde_json::from_str(
        r#"{"workoutId": 5, "workoutName": "AF Base · RW 3/1 x7", "description": null, "ownerId": 1}"#,
    )
    .unwrap();
    assert_eq!(w.description, None);
    let c: CalendarItem = serde_json::from_str(
        r#"{"id": 9, "itemType": "workout", "date": "2026-11-11", "workoutId": 5, "title": "AF Base · RW 3/1 x7"}"#,
    )
    .unwrap();
    assert_eq!(c.workout_id, Some(5));
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}

#[test]
fn af_base_starts_on_the_next_saturday() {
    let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
    assert_eq!(Plan::af_base_start(d("2026-11-14")), d("2026-11-14")); // Saturday
    assert_eq!(Plan::af_base_start(d("2026-11-15")), d("2026-11-21")); // Sunday
    assert_eq!(Plan::af_base_start(d("2026-12-01")), d("2026-12-05")); // Tuesday
    let plan = Plan::af_base(d("2026-12-05"));
    assert_eq!(plan.days.first().unwrap().day, "2026-12-05");
    assert_eq!(plan.days.last().unwrap().day, "2027-01-03");
}

fn ride_profile() -> Value {
    serde_json::json!({
        "hr_zones": { "easy": [115, 128], "stop_alert": 150 },
        "alert_high": 133,
        "ride_zones": {
            "easy": [110, 122], "alert_high": 127, "stop_alert": 140,
            "source": { "test": "exercise_test", "date": "2026-10-01", "medication": "bisoprolol 2.5 mg" }
        }
    })
}

#[test]
fn payload_sport_type_follows_the_sport() {
    let run = library().into_iter().find(|w| w.key == "rw4x9").unwrap();
    let p = run.payload();
    for st in [&p["sportType"], &p["workoutSegments"][0]["sportType"]] {
        assert_eq!(st["sportTypeId"], 1);
        assert_eq!(st["sportTypeKey"], "running");
    }

    let z = sport::ride_zones(&ride_profile()).unwrap();
    let ride = ride_workout(PlanKind::Ride, 45, &z);
    assert_eq!(ride.sport, Sport::Ride);
    let p = ride.payload();
    for st in [&p["sportType"], &p["workoutSegments"][0]["sportType"]] {
        assert_eq!(
            st,
            &serde_json::json!({"sportTypeId": 2, "sportTypeKey": "cycling", "displayOrder": 2})
        );
    }
    assert_eq!(p["workoutName"], "AF Base · Ride 45' @HR");
    assert_eq!(p["estimatedDurationInSecs"], 45 * 60);
    // Same step and HR-range format as running; the range comes from the ride zones.
    let steady = &p["workoutSegments"][0]["workoutSteps"][1];
    assert_eq!(steady["targetType"]["workoutTargetTypeKey"], "heart.rate.zone");
    assert_eq!((steady["targetValueOne"].as_f64(), steady["targetValueTwo"].as_f64()), (Some(110.0), Some(127.0)));

    // A ride workout whose name lacks "Ride" still gets it on Garmin.
    let bare = WorkoutDef::ride("x", "Easy 30'", "", vec![Step::warmup(60)]);
    assert_eq!(bare.garmin_name(), "AF Base · Ride Easy 30'");
    // Ride names never equal a run workout name.
    let run_names: Vec<String> = library().iter().map(WorkoutDef::garmin_name).collect();
    for w in ride_library(&z) {
        assert!(w.garmin_name().contains("Ride"), "{}", w.garmin_name());
        assert!(!run_names.contains(&w.garmin_name()));
    }
}

#[test]
fn ride_base_plan_uses_ride_zones_and_the_af_base_structure() {
    let start = plan_start();
    let ride = Plan::base(Sport::Ride, start, &ride_profile()).unwrap();
    let run = Plan::af_base(start);
    assert_eq!(ride.days.len(), run.days.len());
    for (r, a) in ride.days.iter().zip(&run.days) {
        assert_eq!(r.day, a.day);
        match a.kind.sport() {
            Some(_) => {
                assert_eq!(r.kind.sport(), Some(Sport::Ride), "{}", r.day);
                let w = ride.workout(r.workout_key.as_deref().unwrap()).unwrap();
                assert_eq!(w.sport, Sport::Ride);
            }
            // Strength, walk and rest days stay where they are.
            None => assert_eq!((r.kind, &r.title, &r.workout_key), (a.kind, &a.title, &None)),
        }
    }
    let minutes = |kind: PlanKind| -> Vec<i64> {
        ride.day_views()
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| d.est_min.unwrap())
            .collect()
    };
    assert_eq!(minutes(PlanKind::Ride), [30, 30, 30, 40, 45, 50, 55]);
    assert_eq!(minutes(PlanKind::LongRide), [45, 70, 90]);
    assert_eq!(minutes(PlanKind::RideTest), [35, 35]); // 10' warm-up + 20' steady + 5'
    // No intervals: one steady HR step per workout, inside the ride zones.
    for w in &ride.workouts {
        let ranges: Vec<_> = w.hr_ranges().into_iter().collect();
        assert_eq!(ranges.len(), 1, "{}", w.key);
        assert!(ranges[0].low >= 110 && ranges[0].high == 127, "{}", w.key);
        assert!(!w.steps.iter().any(|s| matches!(s, Step::Repeat { .. })));
    }
}

#[test]
fn no_ride_plan_without_ride_zones() {
    let no_zones = serde_json::json!({ "hr_zones": { "easy": [115, 128] } });
    assert!(matches!(
        Plan::base(Sport::Ride, plan_start(), &no_zones),
        Err(pulse_core::Error::NoRideZones)
    ));
    // Values without the test and date that set them are not ride zones.
    let unsourced = serde_json::json!({ "ride_zones": { "easy": [110, 122], "alert_high": 127, "stop_alert": 140 } });
    assert!(sport::ride_zones(&unsourced).is_none());
    // The doctor's confirmation copies the running values.
    let confirmed = serde_json::json!({
        "hr_zones": { "easy": [112, 126], "stop_alert": 145 }, "alert_high": 131,
        "ride_zones": { "same_as_run": true }
    });
    let z = sport::ride_zones(&confirmed).unwrap();
    assert_eq!((z.easy_low, z.easy_high, z.alert_high, z.stop), (112, 126, 131, 145));
    assert!(Plan::base(Sport::Ride, plan_start(), &confirmed).is_ok());
}

#[test]
fn replacing_the_plan_keeps_past_days() {
    let s = Store::open_in_memory().unwrap();
    s.set_setting(pulse_core::doctor::PROFILE_KEY, &ride_profile())
        .unwrap();
    let run = Plan::af_base(plan_start());
    run.save(&s).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap(); // a Wednesday, day 11

    let changed = sport::set_primary(&s, Sport::Ride, true, today).unwrap();
    assert!(changed.plan_replaced);
    assert_eq!(changed.status.primary, Sport::Ride);
    assert_eq!(sport::primary_sport(&s).unwrap(), Sport::Ride);

    let after = Plan::load(&s).unwrap();
    let past: Vec<&PlanDay> = after.days.iter().filter(|d| d.day.as_str() <= "2026-11-25").collect();
    let before: Vec<&PlanDay> = run.days.iter().filter(|d| d.day.as_str() <= "2026-11-25").collect();
    assert_eq!(past, before, "past days and today are untouched");
    let future: Vec<&PlanDay> = after.days.iter().filter(|d| d.day.as_str() > "2026-11-25").collect();
    assert_eq!(future.first().unwrap().day, "2026-11-28", "the Ride plan starts on Saturday");
    assert!(future.iter().all(|d| d.kind.sport() != Some(Sport::Run)));
    assert!(future.iter().any(|d| d.kind == PlanKind::LongRide));
    // Run workouts of past days stay in the library.
    assert!(after.workout("rw3x7").is_some());
}

#[test]
fn switching_to_ride_without_zones_changes_nothing() {
    let s = Store::open_in_memory().unwrap();
    let run = Plan::af_base(plan_start());
    run.save(&s).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
    assert!(matches!(
        sport::set_primary(&s, Sport::Ride, true, today),
        Err(pulse_core::Error::NoRideZones)
    ));
    assert_eq!(sport::primary_sport(&s).unwrap(), Sport::Run);
    assert_eq!(Plan::load(&s).unwrap().days, run.days);
    // Without replacing, the primary Sport changes and the plan stays.
    let changed = sport::set_primary(&s, Sport::Ride, false, today).unwrap();
    assert!(!changed.plan_replaced);
    assert_eq!(Plan::load(&s).unwrap().days, run.days);
}

#[test]
fn ride_workouts_follow_new_ride_zones() {
    let s = Store::open_in_memory().unwrap();
    let mut profile = ride_profile();
    let z = sport::ride_zones(&profile).unwrap();
    Plan::ride_base(plan_start(), &z).save(&s).unwrap();
    s.set_garmin_workout("ride45", Some(77), Some("old")).unwrap();
    profile["ride_zones"]["easy"] = serde_json::json!([108, 120]);
    refresh_ride_workouts(&s, &profile).unwrap();
    let t = s.workout_template("ride45").unwrap().unwrap();
    assert_eq!(t.garmin_workout_id, Some(77));
    let w = WorkoutDef::from_template(&t).unwrap();
    assert_eq!(w.hr_ranges().into_iter().next().unwrap().low, 108);
}
