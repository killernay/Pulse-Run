use serde::{Deserialize, Serialize};
use serde_json::json;
use store::*;

fn mem() -> Store {
    Store::open_in_memory().unwrap()
}

fn metric(source: &str, metric: &str, day: &str, value: f64) -> MetricDaily {
    MetricDaily {
        source: source.into(),
        metric: metric.into(),
        day: day.into(),
        value,
        unit: "bpm".into(),
    }
}

fn activity(id: &str, kind: ActivityKind, start_local: &str) -> Activity {
    Activity {
        id: id.into(),
        source: "garmin".into(),
        name: "Morning Run".into(),
        kind,
        sport_raw: "running".into(),
        start_local: start_local.into(),
        start_utc: format!("{start_local}Z"),
        duration_s: Some(1800.0),
        distance_m: Some(5000.0),
        avg_hr: Some(130.0),
        max_hr: Some(150.0),
        avg_cadence: Some(170.0),
        calories: Some(350.0),
        training_load: Some(60.0),
        aerobic_te: Some(2.5),
        detail_fetched_at: None,
    }
}

fn lap(idx: i64, seconds: f64) -> ActivityLap {
    ActivityLap {
        idx,
        seconds: Some(seconds),
        intensity: Some("active".into()),
        ..Default::default()
    }
}

fn night(source: &str, night: &str, total_s: f64) -> SleepNight {
    SleepNight {
        source: source.into(),
        night: night.into(),
        start_utc: format!("{night}T15:00:00Z"),
        end_utc: format!("{night}T23:00:00Z"),
        total_s,
        deep_s: Some(3600.0),
        light_s: Some(14400.0),
        rem_s: Some(5400.0),
        awake_s: Some(600.0),
        score: None,
        avg_hr: Some(55.0),
        avg_hrv: Some(40.0),
    }
}

fn template(key: &str) -> WorkoutTemplate {
    WorkoutTemplate {
        key: key.into(),
        name: "Run/Walk 3/1".into(),
        description: "3 min run, 1 min walk".into(),
        steps: json!([{"run_s": 180, "walk_s": 60, "repeat": 10}]),
        sport: Sport::Run,
        garmin_workout_id: None,
        garmin_description: None,
    }
}

fn plan_day(day: &str, kind: PlanKind, workout_key: Option<&str>) -> PlanDay {
    PlanDay {
        day: day.into(),
        kind,
        title: format!("{kind} day"),
        detail: String::new(),
        workout_key: workout_key.map(Into::into),
    }
}

#[test]
fn migrations_are_idempotent_on_disk() {
    let dir = std::env::temp_dir().join(format!("pulse-store-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    let _ = std::fs::remove_file(&path);
    {
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 6);
        s.upsert_metric(&metric("garmin", "resting_hr", "2026-11-01", 58.0))
            .unwrap();
    }
    // Re-open twice: no migration re-run, data intact.
    for _ in 0..2 {
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 6);
        let rows = s
            .metrics_range("resting_hr", None, "2026-11-01", "2026-11-01")
            .unwrap();
        assert_eq!(rows.len(), 1);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn metric_upsert_overwrites_and_range_filters() {
    let s = mem();
    s.upsert_metric(&metric("garmin", "resting_hr", "2026-11-01", 60.0))
        .unwrap();
    s.upsert_metric(&metric("garmin", "resting_hr", "2026-11-01", 57.0))
        .unwrap();
    s.upsert_metrics(&[
        metric("apple", "resting_hr", "2026-11-01", 59.0),
        metric("garmin", "resting_hr", "2026-11-02", 56.0),
        metric("garmin", "resting_hr", "2026-11-05", 55.0),
        metric("garmin", "hrv", "2026-11-02", 42.0),
    ])
    .unwrap();

    let all = s
        .metrics_range("resting_hr", None, "2026-11-01", "2026-11-02")
        .unwrap();
    let got: Vec<_> = all
        .iter()
        .map(|m| (m.source.as_str(), m.day.as_str(), m.value))
        .collect();
    assert_eq!(
        got,
        [
            ("apple", "2026-11-01", 59.0),
            ("garmin", "2026-11-01", 57.0),
            ("garmin", "2026-11-02", 56.0)
        ]
    );

    let garmin = s
        .metrics_range("resting_hr", Some("garmin"), "2026-11-01", "2026-11-30")
        .unwrap();
    assert_eq!(garmin.len(), 3);
    assert!(garmin.iter().all(|m| m.source == "garmin"));
}

#[test]
fn activity_upsert_overwrites_but_keeps_detail_stamp() {
    let s = mem();
    let a = activity("garmin:1", ActivityKind::Running, "2026-11-10T07:00:00");
    s.upsert_activity(&a).unwrap();
    s.replace_laps("garmin:1", &[lap(0, 300.0)]).unwrap();
    let stamped = s.activity("garmin:1").unwrap().unwrap().detail_fetched_at;
    assert!(stamped.is_some());

    let mut renamed = a.clone();
    renamed.name = "Easy Run".into();
    renamed.distance_m = Some(5100.0);
    s.upsert_activity(&renamed).unwrap();
    let got = s.activity("garmin:1").unwrap().unwrap();
    assert_eq!(got.name, "Easy Run");
    assert_eq!(got.distance_m, Some(5100.0));
    assert_eq!(got.detail_fetched_at, stamped);

    let mut explicit = renamed.clone();
    explicit.detail_fetched_at = Some("2020-01-01T00:00:00Z".into());
    s.upsert_activity(&explicit).unwrap();
    assert_eq!(
        s.activity("garmin:1")
            .unwrap()
            .unwrap()
            .detail_fetched_at
            .as_deref(),
        Some("2020-01-01T00:00:00Z")
    );
}

#[test]
fn activities_range_by_date_and_kind() {
    let s = mem();
    s.upsert_activity(&activity(
        "garmin:1",
        ActivityKind::Running,
        "2026-11-09T18:00:00",
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "garmin:2",
        ActivityKind::Walking,
        "2026-11-10T07:00:00",
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "garmin:3",
        ActivityKind::Running,
        "2026-11-10T23:59:59",
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "apple:4",
        ActivityKind::Strength,
        "2026-11-11T06:00:00",
    ))
    .unwrap();

    let ids = |v: Vec<Activity>| v.into_iter().map(|a| a.id).collect::<Vec<_>>();

    // Bare dates are inclusive of the whole `to` day.
    assert_eq!(
        ids(s
            .activities_range("2026-11-10", "2026-11-10", None)
            .unwrap()),
        ["garmin:2", "garmin:3"]
    );
    assert_eq!(
        ids(s
            .activities_range("2026-11-01", "2026-11-30", None)
            .unwrap())
        .len(),
        4
    );
    assert_eq!(
        ids(s
            .activities_range("2026-11-01", "2026-11-30", Some(&[ActivityKind::Running]))
            .unwrap()),
        ["garmin:1", "garmin:3"]
    );
    assert_eq!(
        ids(s
            .activities_range(
                "2026-11-01",
                "2026-11-30",
                Some(&[ActivityKind::Walking, ActivityKind::Strength])
            )
            .unwrap()),
        ["garmin:2", "apple:4"]
    );
    assert_eq!(
        ids(s
            .activities_range("2026-11-01", "2026-11-30", Some(&[]))
            .unwrap())
        .len(),
        4
    );
    // Timestamp bounds.
    assert_eq!(
        ids(s
            .activities_range("2026-11-10T00:00:00", "2026-11-10T12:00:00", None)
            .unwrap()),
        ["garmin:2"]
    );
}

#[test]
fn activities_missing_detail() {
    let s = mem();
    s.upsert_activity(&activity(
        "garmin:1",
        ActivityKind::Running,
        "2026-10-01T07:00:00",
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "garmin:2",
        ActivityKind::Running,
        "2026-11-05T07:00:00",
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "garmin:3",
        ActivityKind::Running,
        "2026-11-06T07:00:00",
    ))
    .unwrap();
    s.replace_hr_zones(
        "garmin:3",
        &[HrZone {
            zone: 1,
            low_bpm: Some(100.0),
            seconds: Some(60.0),
        }],
    )
    .unwrap();

    let ids = |v: Vec<Activity>| v.into_iter().map(|a| a.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.activities_missing_detail("2026-11-01", None).unwrap()),
        ["garmin:2"]
    );
    // Detail stamped "now" is older than a far-future cutoff → refetch.
    assert_eq!(
        ids(s
            .activities_missing_detail("2026-11-01", Some("9999-01-01"))
            .unwrap()),
        ["garmin:2", "garmin:3"]
    );
    assert_eq!(
        ids(s
            .activities_missing_detail("2026-11-01", Some("2000-01-01"))
            .unwrap()),
        ["garmin:2"]
    );
}

#[test]
fn replace_laps_is_transactional() {
    let s = mem();
    s.upsert_activity(&activity(
        "garmin:1",
        ActivityKind::Running,
        "2026-11-10T07:00:00",
    ))
    .unwrap();
    s.replace_laps("garmin:1", &[lap(0, 300.0), lap(1, 310.0), lap(2, 305.0)])
        .unwrap();
    s.replace_laps("garmin:1", &[lap(0, 600.0), lap(1, 620.0)])
        .unwrap();
    let laps = s.laps_for("garmin:1").unwrap();
    assert_eq!(
        laps.iter().map(|l| l.seconds.unwrap()).collect::<Vec<_>>(),
        [600.0, 620.0]
    );

    // Duplicate idx fails midway: the previous laps survive intact.
    assert!(
        s.replace_laps("garmin:1", &[lap(0, 1.0), lap(0, 2.0)])
            .is_err()
    );
    assert_eq!(s.laps_for("garmin:1").unwrap(), laps);

    // Unknown activity: FK violation, nothing stored.
    assert!(s.replace_laps("garmin:missing", &[lap(0, 1.0)]).is_err());
    assert!(s.laps_for("garmin:missing").unwrap().is_empty());
}

#[test]
fn hr_zones_replace() {
    let s = mem();
    s.upsert_activity(&activity(
        "garmin:1",
        ActivityKind::Running,
        "2026-11-10T07:00:00",
    ))
    .unwrap();
    let z = |zone, secs| HrZone {
        zone,
        low_bpm: Some(100.0 + zone as f64 * 10.0),
        seconds: Some(secs),
    };
    s.replace_hr_zones("garmin:1", &[z(2, 20.0), z(1, 10.0)])
        .unwrap();
    s.replace_hr_zones("garmin:1", &[z(1, 15.0)]).unwrap();
    assert_eq!(s.hr_zones_for("garmin:1").unwrap(), [z(1, 15.0)]);
}

#[test]
fn sleep_keep_longer_rule() {
    let s = mem();
    assert!(
        s.upsert_sleep_night(&night("apple", "2026-11-20", 25_000.0), true)
            .unwrap()
    );

    // Shorter partial push is refused with keep_longer…
    let mut partial = night("apple", "2026-11-20", 9_000.0);
    partial.avg_hr = Some(70.0);
    assert!(!s.upsert_sleep_night(&partial, true).unwrap());
    let stored = s.latest_sleep("2026-11-20").unwrap().unwrap();
    assert_eq!(stored.total_s, 25_000.0);
    assert_eq!(stored.avg_hr, Some(55.0));

    // …but a longer one replaces it…
    assert!(
        s.upsert_sleep_night(&night("apple", "2026-11-20", 26_000.0), true)
            .unwrap()
    );
    assert_eq!(
        s.latest_sleep("2026-11-20").unwrap().unwrap().total_s,
        26_000.0
    );

    // …and without keep_longer the shorter one overwrites.
    assert!(s.upsert_sleep_night(&partial, false).unwrap());
    assert_eq!(
        s.latest_sleep("2026-11-20").unwrap().unwrap().total_s,
        9_000.0
    );
}

#[test]
fn latest_sleep_and_stages() {
    let s = mem();
    assert!(s.latest_sleep("2026-11-30").unwrap().is_none());
    s.upsert_sleep_night(&night("garmin", "2026-11-18", 20_000.0), false)
        .unwrap();
    s.upsert_sleep_night(&night("garmin", "2026-11-20", 21_000.0), false)
        .unwrap();
    s.upsert_sleep_night(&night("apple", "2026-11-20", 24_000.0), false)
        .unwrap();
    s.upsert_sleep_night(&night("garmin", "2026-11-22", 22_000.0), false)
        .unwrap();

    let latest = s.latest_sleep("2026-11-21").unwrap().unwrap();
    assert_eq!(
        (latest.source.as_str(), latest.night.as_str()),
        ("apple", "2026-11-20")
    );
    assert_eq!(
        s.latest_sleep("2026-11-19").unwrap().unwrap().night,
        "2026-11-18"
    );
    assert_eq!(
        s.sleep_nights_range("2026-11-19", "2026-11-22")
            .unwrap()
            .len(),
        3
    );

    let st = |stage: &str, a: &str, b: &str| SleepStage {
        stage: stage.into(),
        start_utc: a.into(),
        end_utc: b.into(),
    };
    s.replace_sleep_stages("apple", "2026-11-20", &[st("light", "T1", "T2")])
        .unwrap();
    let stages = [st("rem", "T3", "T4"), st("deep", "T1", "T3")];
    s.replace_sleep_stages("apple", "2026-11-20", &stages)
        .unwrap();
    assert_eq!(
        s.sleep_stages_for("apple", "2026-11-20").unwrap(),
        [stages[1].clone(), stages[0].clone()]
    );
    assert!(
        s.sleep_stages_for("garmin", "2026-11-20")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn ecg_upsert_and_latest() {
    let s = mem();
    assert!(s.latest_ecg().unwrap().is_none());
    let e = |t: &str, c: &str| Ecg {
        recorded_local: t.into(),
        classification: c.into(),
        raw_classification: None,
        avg_hr: Some(80.0),
        source: "apple".into(),
        device: Some("Watch".into()),
    };
    s.upsert_ecg(&e("2026-11-12T08:00:00", "atrialFibrillation"))
        .unwrap();
    s.upsert_ecg(&e("2026-11-13T08:00:00", "inconclusive"))
        .unwrap();
    s.upsert_ecg(&e("2026-11-13T08:00:00", "sinusRhythm"))
        .unwrap();
    let latest = s.latest_ecg().unwrap().unwrap();
    assert_eq!(latest.classification, "sinusRhythm");
    assert_eq!(s.ecg_range("2026-11-12", "2026-11-12").unwrap().len(), 1);
    assert_eq!(s.ecg_range("2026-11-01", "2026-11-30").unwrap().len(), 2);
}

fn ecg_row(t: &str, c: &str) -> Ecg {
    Ecg {
        recorded_local: t.into(),
        classification: c.into(),
        raw_classification: None,
        avg_hr: None,
        source: "apple".into(),
        device: Some("Watch".into()),
    }
}

fn waveform(t: &str, samples: Vec<f32>) -> EcgWaveform {
    EcgWaveform {
        source: "apple".into(),
        recorded_local: t.into(),
        lead: "Lead I".into(),
        sample_rate_hz: 512.0,
        unit: "µV".into(),
        samples,
    }
}

#[test]
fn ecg_waveform_round_trip_and_replace() {
    let s = mem();
    let t = "2026-11-12T08:00:00";
    assert!(s.ecg_waveform("apple", t).unwrap().is_none());
    let w = waveform(t, vec![-12.345, 0.0, 1e-3, 3000.5, f32::MIN_POSITIVE]);
    s.upsert_ecg_recording(&ecg_row(t, "sinusRhythm"), Some(&w))
        .unwrap();
    assert_eq!(s.ecg_waveform("apple", t).unwrap().unwrap(), w);

    // Re-import replaces the samples and the ecg row; a header-only re-import keeps them.
    let w2 = waveform(t, vec![1.0, 2.0]);
    s.upsert_ecg_recording(&ecg_row(t, "atrialFibrillation"), Some(&w2))
        .unwrap();
    assert_eq!(s.ecg_waveform("apple", t).unwrap().unwrap(), w2);
    s.upsert_ecg_recording(&ecg_row(t, "sinusRhythm"), None)
        .unwrap();
    assert_eq!(s.ecg_waveform("apple", t).unwrap().unwrap(), w2);
    assert_eq!(
        s.latest_ecg().unwrap().unwrap().classification,
        "sinusRhythm"
    );

    // A waveform for a recording that is not stored is refused (foreign key).
    assert!(
        s.upsert_ecg_waveform(&waveform("2026-01-01T00:00:00", vec![1.0]))
            .is_err()
    );
}

#[test]
fn ecg_list_is_newest_first_and_flags_waveforms() {
    let s = mem();
    assert!(s.ecg_list(10).unwrap().is_empty());
    s.upsert_ecg_recording(
        &ecg_row("2026-11-12T08:00:00", "sinusRhythm"),
        Some(&waveform("2026-11-12T08:00:00", vec![1.0])),
    )
    .unwrap();
    s.upsert_ecg(&ecg_row("2026-11-13T08:00:00", "atrialFibrillation"))
        .unwrap();
    s.upsert_ecg(&ecg_row("2026-11-11T08:00:00", "inconclusive"))
        .unwrap();
    let all = s.ecg_list(10).unwrap();
    let got: Vec<_> = all
        .iter()
        .map(|e| (e.recorded_local.as_str(), e.has_waveform))
        .collect();
    assert_eq!(
        got,
        [
            ("2026-11-13T08:00:00", false),
            ("2026-11-12T08:00:00", true),
            ("2026-11-11T08:00:00", false)
        ]
    );
    assert_eq!(all[0].classification, "atrialFibrillation");
    assert_eq!(all[0].device.as_deref(), Some("Watch"));
    assert_eq!(s.ecg_list(2).unwrap().len(), 2);
}

#[test]
fn labs_upsert_and_order() {
    let s = mem();
    let l = |key: &str, on: &str, value: f64, ord: i64| LabResult {
        test_key: key.into(),
        collected_on: on.into(),
        name: key.to_uppercase(),
        value,
        unit: "mg/dL".into(),
        ref_low: Some(0.0),
        ref_high: None,
        source: "hospital".into(),
        ord,
    };
    s.upsert_lab_result(&l("ldl", "2026-06-01", 130.0, 2))
        .unwrap();
    s.upsert_lab_result(&l("hdl", "2026-06-01", 50.0, 1))
        .unwrap();
    s.upsert_lab_result(&l("ldl", "2026-01-01", 150.0, 2))
        .unwrap();
    s.upsert_lab_result(&l("ldl", "2026-06-01", 120.0, 2))
        .unwrap();
    let all = s.lab_results_all().unwrap();
    let got: Vec<_> = all
        .iter()
        .map(|r| (r.collected_on.as_str(), r.test_key.as_str(), r.value))
        .collect();
    assert_eq!(
        got,
        [
            ("2026-01-01", "ldl", 150.0),
            ("2026-06-01", "hdl", 50.0),
            ("2026-06-01", "ldl", 120.0)
        ]
    );

    let p = |notes| LabPanel {
        collected_on: "2026-06-01".into(),
        source: "hospital".into(),
        notes,
    };
    s.upsert_lab_panel(&p(json!({"fasting": false}))).unwrap();
    s.upsert_lab_panel(&p(json!({"fasting": true}))).unwrap();
    assert_eq!(s.lab_panels_all().unwrap(), [p(json!({"fasting": true}))]);
}

#[test]
fn workout_templates_crud() {
    let s = mem();
    s.upsert_workout_template(&template("rw31")).unwrap();
    let mut t = template("rw31");
    t.name = "Run/Walk 3/1 x10".into();
    s.upsert_workout_template(&t).unwrap();
    assert!(
        s.set_garmin_workout("rw31", Some(12345), Some("AF Base"))
            .unwrap()
    );
    assert!(!s.set_garmin_workout("nope", Some(1), None).unwrap());

    let got = s.workout_template("rw31").unwrap().unwrap();
    assert_eq!(got.name, "Run/Walk 3/1 x10");
    assert_eq!(got.steps, t.steps);
    assert_eq!(got.garmin_workout_id, Some(12345));
    assert_eq!(s.workout_templates().unwrap().len(), 1);

    // Referenced template cannot be deleted.
    s.upsert_plan_day(&plan_day("2026-11-27", PlanKind::Run, Some("rw31")))
        .unwrap();
    assert!(s.delete_workout_template("rw31").is_err());
    assert!(s.delete_plan_day("2026-11-27").unwrap());
    assert!(s.delete_workout_template("rw31").unwrap());
    assert!(s.workout_template("rw31").unwrap().is_none());
}

#[test]
fn plan_replace_is_atomic() {
    let s = mem();
    s.upsert_workout_template(&template("rw31")).unwrap();
    s.replace_plan(&[
        plan_day("2026-11-27", PlanKind::Run, Some("rw31")),
        plan_day("2026-11-28", PlanKind::Rest, None),
    ])
    .unwrap();
    s.upsert_plan_day(&plan_day("2026-11-28", PlanKind::Walk, None))
        .unwrap();
    assert_eq!(
        s.plan_day("2026-11-28").unwrap().unwrap().kind,
        PlanKind::Walk
    );

    let new_plan = [
        plan_day("2026-12-01", PlanKind::Strength, None),
        plan_day("2026-12-06", PlanKind::Long, Some("rw31")),
    ];
    s.replace_plan(&new_plan).unwrap();
    assert_eq!(s.plan_range("2026-11-01", "2026-12-31").unwrap(), new_plan);

    // Unknown workout key fails; the previous plan is untouched.
    let bad = [
        plan_day("2026-12-02", PlanKind::Test, None),
        plan_day("2026-12-03", PlanKind::Run, Some("missing")),
    ];
    assert!(s.replace_plan(&bad).is_err());
    assert_eq!(s.plan_range("2026-11-01", "2026-12-31").unwrap(), new_plan);
    assert_eq!(
        s.plan_range("2026-12-02", "2026-12-06").unwrap(),
        [new_plan[1].clone()]
    );
}

#[test]
fn ride_days_and_templates_roundtrip() {
    let s = mem();
    let mut ride = template("ride30");
    ride.sport = Sport::Ride;
    s.upsert_workout_template(&ride).unwrap();
    s.upsert_workout_template(&template("rw31")).unwrap();
    let days = [
        plan_day("2026-12-01", PlanKind::Ride, Some("ride30")),
        plan_day("2026-12-02", PlanKind::LongRide, Some("ride30")),
        plan_day("2026-12-03", PlanKind::RideTest, Some("ride30")),
    ];
    s.replace_plan(&days).unwrap();
    assert_eq!(s.plan_range("2026-12-01", "2026-12-31").unwrap(), days);
    assert_eq!(
        s.workout_template("ride30").unwrap().unwrap().sport,
        Sport::Ride
    );
    assert_eq!(
        s.workout_template("rw31").unwrap().unwrap().sport,
        Sport::Run
    );
}

#[test]
fn settings_roundtrip() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Zones {
        max_hr: u32,
        cap: u32,
        meds: Vec<String>,
    }
    let s = mem();
    assert_eq!(s.setting::<Zones>("hr_zones").unwrap(), None);
    let z = Zones {
        max_hr: 170,
        cap: 128,
        meds: vec!["dabigatran".into()],
    };
    s.set_setting("hr_zones", &z).unwrap();
    assert_eq!(s.setting::<Zones>("hr_zones").unwrap(), Some(z));
    s.set_setting("hr_zones", &json!({"max_hr": 165, "cap": 125, "meds": []}))
        .unwrap();
    assert_eq!(s.setting::<Zones>("hr_zones").unwrap().unwrap().cap, 125);
    // Wrong shape surfaces a JSON error.
    assert!(matches!(s.setting::<u32>("hr_zones"), Err(Error::Json(_))));
    s.set_setting("theme", "dark").unwrap();
    assert_eq!(
        s.setting::<String>("theme").unwrap().as_deref(),
        Some("dark")
    );
    assert!(s.delete_setting("theme").unwrap());
    assert_eq!(s.setting::<String>("theme").unwrap(), None);
}

#[test]
fn sync_log_last() {
    let s = mem();
    assert!(s.last_sync("garmin", false).unwrap().is_none());
    let e = |at: &str, ok: bool| NewSyncLog {
        at: at.into(),
        source: "garmin".into(),
        ok,
        message: if ok { "ok".into() } else { "429".into() },
        counts: json!({"activities": 3}),
    };
    let id1 = s.append_sync_log(&e("2026-11-25T08:00:00Z", true)).unwrap();
    let id2 = s
        .append_sync_log(&e("2026-11-26T08:00:00Z", false))
        .unwrap();
    assert!(id2 > id1);
    s.append_sync_log(&NewSyncLog {
        source: "apple".into(),
        ..e("2026-11-27T08:00:00Z", true)
    })
    .unwrap();

    let last = s.last_sync("garmin", false).unwrap().unwrap();
    assert_eq!(
        (last.id, last.ok, last.message.as_str()),
        (id2, false, "429")
    );
    let last_ok = s.last_sync("garmin", true).unwrap().unwrap();
    assert_eq!(last_ok.id, id1);
    assert_eq!(last_ok.counts, json!({"activities": 3}));
}

#[test]
fn kind_enums_roundtrip_text() {
    for k in ActivityKind::ALL {
        assert_eq!(ActivityKind::parse(k.as_str()), Some(*k));
        assert_eq!(serde_json::to_value(k).unwrap(), json!(k.as_str()));
    }
    for k in PlanKind::ALL {
        assert_eq!(PlanKind::parse(k.as_str()), Some(*k));
        assert_eq!(serde_json::to_value(k).unwrap(), json!(k.as_str()));
    }
    assert_eq!(PlanKind::LongRide.sport(), Some(Sport::Ride));
    assert_eq!(PlanKind::Test.sport(), Some(Sport::Run));
    assert_eq!(PlanKind::Walk.sport(), None);
    assert_eq!(serde_json::to_value(Sport::Ride).unwrap(), json!("ride"));
    assert_eq!(ActivityKind::parse("swimming"), None);
}

#[test]
fn ai_threads_messages_and_cascade() {
    let s = mem();
    assert!(s.ai_threads().unwrap().is_empty());
    let turn = s
        .append_ai_messages(
            None,
            "What should I run today?",
            &[
                (AiMessageKind::User, json!("What should I run today?")),
                (
                    AiMessageKind::Answer,
                    json!({"answer_markdown": "Easy 30 min"}),
                ),
            ],
        )
        .unwrap()
        .unwrap();
    assert_eq!(turn.items.len(), 2);
    assert_eq!(turn.items[0].kind, AiMessageKind::User);
    assert_eq!(turn.items[1].body["answer_markdown"], "Easy 30 min");
    assert!(turn.items.iter().all(|m| m.thread_id == turn.thread_id));

    let more = s
        .append_ai_messages(
            Some(turn.thread_id),
            "ignored",
            &[(AiMessageKind::Proposal, json!({"state": "pending"}))],
        )
        .unwrap()
        .unwrap();
    assert_eq!(more.thread_id, turn.thread_id);
    // Unknown thread: nothing written.
    assert!(
        s.append_ai_messages(Some(999), "x", &[(AiMessageKind::User, json!("x"))])
            .unwrap()
            .is_none()
    );

    let other = s
        .append_ai_messages(None, "Second", &[(AiMessageKind::User, json!("Second"))])
        .unwrap()
        .unwrap();
    let threads = s.ai_threads().unwrap();
    assert_eq!(threads.len(), 2);
    let first = threads.iter().find(|t| t.id == turn.thread_id).unwrap();
    assert_eq!(
        (first.title.as_str(), first.message_count),
        ("What should I run today?", 3)
    );

    let msgs = s.ai_messages(turn.thread_id).unwrap();
    assert_eq!(
        msgs.iter().map(|m| m.kind).collect::<Vec<_>>(),
        [
            AiMessageKind::User,
            AiMessageKind::Answer,
            AiMessageKind::Proposal
        ]
    );
    let pid = msgs[2].id;
    let updated = s
        .set_ai_message_body(pid, &json!({"state": "cancelled"}))
        .unwrap()
        .unwrap();
    assert_eq!(updated.body["state"], "cancelled");
    assert!(s.set_ai_message_body(999, &json!(1)).unwrap().is_none());

    assert!(s.delete_ai_thread(turn.thread_id).unwrap());
    assert!(!s.delete_ai_thread(turn.thread_id).unwrap());
    assert!(s.ai_messages(turn.thread_id).unwrap().is_empty());
    assert!(s.ai_message(pid).unwrap().is_none());
    assert!(s.ai_thread(turn.thread_id).unwrap().is_none());
    assert_eq!(
        s.ai_thread(other.thread_id).unwrap().unwrap().message_count,
        1
    );
}

#[test]
fn ai_reviews_history_and_clear() {
    let s = mem();
    let r = |day: &str, model: &str, text: &str| NewAiReview {
        day: day.into(),
        provider: "openrouter".into(),
        model: model.into(),
        share_conditions: false,
        lang: "th".into(),
        review: json!({"text_markdown": text}),
    };
    let a = s.insert_ai_review(&r("2026-12-01", "m1", "a")).unwrap();
    let b = s.insert_ai_review(&r("2026-12-02", "m1", "b")).unwrap();
    // Regenerating the same day keeps both.
    let c = s.insert_ai_review(&r("2026-12-02", "m1", "c")).unwrap();
    assert_eq!(
        s.ai_reviews()
            .unwrap()
            .iter()
            .map(|x| x.id)
            .collect::<Vec<_>>(),
        [c, b, a]
    );
    let hit = s
        .latest_ai_review("2026-12-02", "openrouter", "m1", false, "th")
        .unwrap()
        .unwrap();
    assert_eq!(hit.review["text_markdown"], "c");
    for miss in [
        ("2026-12-03", "openrouter", "m1", false, "th"),
        ("2026-12-02", "custom", "m1", false, "th"),
        ("2026-12-02", "openrouter", "m2", false, "th"),
        ("2026-12-02", "openrouter", "m1", true, "th"),
        ("2026-12-02", "openrouter", "m1", false, "en"),
    ] {
        assert!(
            s.latest_ai_review(miss.0, miss.1, miss.2, miss.3, miss.4)
                .unwrap()
                .is_none(),
            "{miss:?}"
        );
    }

    s.append_ai_messages(None, "t", &[(AiMessageKind::User, json!("t"))])
        .unwrap();
    s.clear_ai_history().unwrap();
    assert!(s.ai_reviews().unwrap().is_empty());
    assert!(s.ai_threads().unwrap().is_empty());
}

fn garmin_ecg(t: &str) -> Ecg {
    Ecg {
        source: "garmin".into(),
        raw_classification: Some("SINUS_NORMAL".into()),
        device: Some("fenix 9 Pro - 51 mm".into()),
        ..ecg_row(t, "Sinus Rhythm")
    }
}

#[test]
fn a_garmin_resync_updates_in_place_and_keeps_its_waveform() {
    let s = mem();
    let t = "2026-12-17T13:15:03";
    let w = EcgWaveform {
        source: "garmin".into(),
        sample_rate_hz: 128.0,
        unit: "mV".into(),
        ..waveform(t, vec![0.1, 0.2])
    };
    assert!(!s.has_ecg_waveform("garmin", t).unwrap());
    s.upsert_ecg_recording(&garmin_ecg(t), Some(&w)).unwrap();
    assert!(s.has_ecg_waveform("garmin", t).unwrap());
    // The same recording synced again, header only: one row, label refreshed, samples kept.
    let relabelled = Ecg {
        classification: "Inconclusive".into(),
        raw_classification: Some("INCONCLUSIVE".into()),
        ..garmin_ecg(t)
    };
    s.upsert_ecg_recording(&relabelled, None).unwrap();
    assert_eq!(s.ecg_list(10).unwrap().len(), 1);
    let e = s.ecg("garmin", t).unwrap().unwrap();
    assert_eq!(
        (e.classification.as_str(), e.raw_classification.as_deref()),
        ("Inconclusive", Some("INCONCLUSIVE"))
    );
    assert_eq!(s.ecg_waveform("garmin", t).unwrap().unwrap(), w);
}

#[test]
fn apple_and_garmin_recordings_of_the_same_second_never_collide() {
    let s = mem();
    let t = "2026-12-17T13:15:03";
    let apple_w = waveform(t, vec![1.0, 2.0, 3.0]);
    let garmin_w = EcgWaveform {
        source: "garmin".into(),
        sample_rate_hz: 128.0,
        unit: "mV".into(),
        ..waveform(t, vec![9.0])
    };
    s.upsert_ecg_recording(&ecg_row(t, "Atrial Fibrillation"), Some(&apple_w))
        .unwrap();
    s.upsert_ecg_recording(&garmin_ecg(t), Some(&garmin_w))
        .unwrap();

    let list = s.ecg_list(10).unwrap();
    let got: Vec<_> = list
        .iter()
        .map(|e| (e.source.as_str(), e.classification.as_str(), e.has_waveform))
        .collect();
    assert_eq!(
        got,
        [
            ("apple", "Atrial Fibrillation", true),
            ("garmin", "Sinus Rhythm", true)
        ]
    );
    assert_eq!(s.ecg_waveform("apple", t).unwrap().unwrap(), apple_w);
    assert_eq!(s.ecg_waveform("garmin", t).unwrap().unwrap(), garmin_w);
    assert_eq!(s.ecg_range("2026-12-17", "2026-12-17").unwrap().len(), 2);

    // A waveform needs its own source's recording.
    assert!(
        s.upsert_ecg_waveform(&EcgWaveform {
            source: "garmin".into(),
            ..waveform("2026-01-01T00:00:00", vec![1.0])
        })
        .is_err()
    );
}

#[test]
fn latest_ecg_is_the_newest_of_either_source() {
    let s = mem();
    s.upsert_ecg(&ecg_row("2026-12-16T08:00:00", "Sinus Rhythm"))
        .unwrap();
    s.upsert_ecg(&garmin_ecg("2026-12-17T13:15:03")).unwrap();
    let e = s.latest_ecg().unwrap().unwrap();
    assert_eq!(
        (e.source.as_str(), e.recorded_local.as_str()),
        ("garmin", "2026-12-17T13:15:03")
    );
    s.upsert_ecg(&ecg_row("2026-12-18T07:00:00", "Atrial Fibrillation"))
        .unwrap();
    assert_eq!(s.latest_ecg().unwrap().unwrap().source, "apple");
}
