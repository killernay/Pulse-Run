//! Mapping tests against recorded Garmin JSON shapes (values are synthetic).

use serde_json::Value;
use store::ActivityKind;
use sync::map;

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn metric<'a>(rows: &'a [store::MetricDaily], name: &str) -> &'a store::MetricDaily {
    rows.iter()
        .find(|m| m.metric == name)
        .unwrap_or_else(|| panic!("no {name} in {rows:?}"))
}

#[test]
fn daily_summary_maps_wellness_metrics() {
    let rows = map::daily_summary(&fixture("daily_stats.json"));
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|m| m.source == "garmin" && m.day == "2026-11-21")
    );
    assert_eq!(metric(&rows, "resting_hr").value, 54.0);
    assert_eq!(metric(&rows, "resting_hr").unit, "bpm");
    assert_eq!(metric(&rows, "body_battery_high").value, 88.0);
    assert_eq!(metric(&rows, "stress_avg").value, 27.0);
    assert_eq!(metric(&rows, "steps").value, 8421.0);
    assert_eq!(metric(&rows, "steps").unit, "count");
}

#[test]
fn daily_summary_without_wellness_data_is_empty() {
    assert!(map::daily_summary(&fixture("daily_stats_no_wellness.json")).is_empty());
    assert!(map::daily_summary(&Value::Null).is_empty());
}

#[test]
fn daily_summary_accepts_personal_api_field_names() {
    let row = serde_json::json!({"calendarDate": "2026-11-21", "restingHeartRateInBeatsPerMinute": 55, "steps": 100});
    let rows = map::daily_summary(&row);
    assert_eq!(metric(&rows, "resting_hr").value, 55.0);
    assert_eq!(metric(&rows, "steps").value, 100.0);
}

#[test]
fn hrv_uses_last_night_average() {
    let m = map::hrv(&fixture("hrv.json")).unwrap();
    assert_eq!(
        (m.metric.as_str(), m.day.as_str(), m.value, m.unit.as_str()),
        ("hrv", "2026-11-21", 42.0, "ms")
    );
    // A Personal API `hrvSummaries[]` row is the summary itself.
    let row = fixture("hrv.json")["hrvSummary"].clone();
    assert_eq!(map::hrv(&row).unwrap().value, 42.0);
    assert!(map::hrv(&Value::Null).is_none());
}

#[test]
fn readiness_takes_the_latest_entry_and_converts_recovery_minutes() {
    let rows = map::training_readiness(&fixture("training_readiness.json"));
    assert_eq!(rows.len(), 2);
    let score = metric(&rows, "training_readiness");
    assert_eq!((score.day.as_str(), score.value), ("2026-11-21", 38.0));
    let rec = metric(&rows, "recovery_hours");
    assert_eq!((rec.value, rec.unit.as_str()), (20.8, "h"));
    assert!(map::training_readiness(&Value::Array(Vec::new())).is_empty());
}

#[test]
fn vo2max_prefers_the_precise_value_and_skips_empty_days() {
    let rows = map::vo2max(&fixture("max_metrics.json"));
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].metric.as_str(), rows[0].day.as_str(), rows[0].value),
        ("vo2max", "2026-11-22", 41.4)
    );
    assert!(map::vo2max(&serde_json::json!([])).is_empty());
    assert!(map::vo2max(&serde_json::json!([{"generic": {"calendarDate": "2026-11-22", "vo2MaxPreciseValue": null}}])).is_empty());
}

#[test]
fn sleep_is_keyed_by_the_evening_it_starts() {
    let (n, stages) = map::sleep(&fixture("sleep.json")).unwrap();
    assert_eq!(n.source, "garmin");
    assert_eq!(n.night, "2026-11-20");
    assert_eq!(n.start_utc, "2026-11-20T15:30:00Z");
    assert_eq!(n.end_utc, "2026-11-20T22:45:00Z");
    assert_eq!(n.total_s, 25800.0);
    assert_eq!(
        (n.deep_s, n.light_s, n.rem_s, n.awake_s),
        (Some(3000.0), Some(19800.0), Some(3000.0), Some(300.0))
    );
    assert_eq!(n.score, Some(71.0));
    assert_eq!(n.avg_hr, Some(56.0));
    assert_eq!(n.avg_hrv, Some(41.0));
    let kinds: Vec<&str> = stages.iter().map(|s| s.stage.as_str()).collect();
    assert_eq!(kinds, ["light", "deep", "awake", "rem", "light"]);
    assert_eq!(stages[1].start_utc, "2026-11-20T16:10:00Z");
    assert_eq!(stages[1].end_utc, "2026-11-20T17:00:00Z");
}

#[test]
fn sleep_without_a_recording_is_none() {
    assert!(map::sleep(&fixture("sleep_none.json")).is_none());
}

#[test]
fn sleep_accepts_a_bare_dto_row() {
    let row = fixture("sleep.json")["dailySleepDTO"].clone();
    let (n, stages) = map::sleep(&row).unwrap();
    assert_eq!(n.night, "2026-11-20");
    assert_eq!(n.avg_hrv, None);
    assert!(stages.is_empty());
}

#[test]
fn activities_map_list_rows() {
    let list = fixture("activities.json");
    let rows: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .filter_map(map::activity)
        .collect();
    assert_eq!(rows.len(), 2, "the row without a start time is skipped");

    let run = &rows[0];
    assert_eq!(run.id, "garmin:21000000001");
    assert_eq!(run.source, "garmin");
    assert_eq!(run.kind, ActivityKind::Running);
    assert_eq!(run.sport_raw, "running");
    assert_eq!(run.name, "Bangkok - AF Base · RW 3/1 x10");
    assert_eq!(run.start_local, "2026-11-21T06:05:10");
    assert_eq!(run.start_utc, "2026-11-20T23:05:10Z");
    assert_eq!(run.duration_s, Some(1830.2));
    assert_eq!(run.distance_m, Some(2050.5));
    assert_eq!((run.avg_hr, run.max_hr), (Some(118.0), Some(131.0)));
    assert_eq!(run.avg_cadence, Some(132.5));
    assert_eq!(run.calories, Some(180.0));
    assert_eq!(run.training_load, Some(22.4));
    assert_eq!(run.aerobic_te, Some(1.8));
    assert_eq!(run.detail_fetched_at, None);

    let gym = &rows[1];
    assert_eq!(gym.kind, ActivityKind::Strength);
    assert_eq!(gym.start_local, "2026-11-19T18:00:00");
    assert_eq!(gym.distance_m, None);
}

#[test]
fn activity_kinds() {
    for (key, kind) in [
        ("running", ActivityKind::Running),
        ("treadmill_running", ActivityKind::Running),
        ("trail_running", ActivityKind::Running),
        ("walking", ActivityKind::Walking),
        ("casual_walking", ActivityKind::Walking),
        ("hiking", ActivityKind::Hiking),
        ("strength_training", ActivityKind::Strength),
        ("road_biking", ActivityKind::Cycling),
        ("indoor_cycling", ActivityKind::Cycling),
        ("virtual_ride", ActivityKind::Cycling),
        ("indoor_cardio", ActivityKind::Cardio),
        ("hiit", ActivityKind::Cardio),
        ("boating_v2", ActivityKind::Other),
        ("breathwork", ActivityKind::Other),
        // Garmin cycling types (issue #5): BMX and MTB are rides; motor sports and
        // multisport transitions are not.
        ("bmx", ActivityKind::Cycling),
        ("enduro_mtb", ActivityKind::Cycling),
        ("e_enduro_mtb", ActivityKind::Cycling),
        ("mountain_biking", ActivityKind::Cycling),
        ("gravel_cycling", ActivityKind::Cycling),
        ("motorcycling", ActivityKind::Other),
        ("motorcycling_v2", ActivityKind::Other),
        ("swimToBikeTransition_v2", ActivityKind::Other),
        ("bikeToRunTransition_v2", ActivityKind::Other),
    ] {
        assert_eq!(map::activity_kind(key), kind, "{key}");
    }
}

#[test]
fn laps_include_running_dynamics() {
    let laps = map::laps(&fixture("splits.json"));
    assert_eq!(laps.len(), 2);
    let a = &laps[0];
    assert_eq!(a.idx, 1);
    assert_eq!(a.intensity.as_deref(), Some("INTERVAL"));
    assert_eq!((a.seconds, a.meters), (Some(900.1), Some(1000.0)));
    assert_eq!(
        (a.avg_hr, a.max_hr, a.cadence),
        (Some(112.0), Some(124.0), Some(128.4))
    );
    assert_eq!(a.stride_cm, Some(78.5));
    assert_eq!(a.gct_ms, Some(342.0));
    assert_eq!(a.vo_cm, Some(6.9));
    assert_eq!(a.vr_pct, Some(8.8));
    assert_eq!(a.balance_left, Some(50.4));
    assert_eq!(a.power_w, Some(140.0));
    let b = &laps[1];
    assert_eq!(b.idx, 2);
    assert_eq!((b.stride_cm, b.gct_ms, b.balance_left), (None, None, None));
    assert_eq!(b.power_w, Some(160.0));
    assert!(map::laps(&Value::Null).is_empty());
}

#[test]
fn cycling_activity_and_laps_map() {
    let a = map::activity(&fixture("activities_ride.json")[0]).unwrap();
    assert_eq!(a.id, "garmin:21000000004");
    assert_eq!(a.kind, ActivityKind::Cycling);
    assert_eq!(a.sport_raw, "road_biking");
    assert_eq!((a.avg_hr, a.max_hr), (Some(121.0), Some(134.0)));
    assert_eq!((a.duration_s, a.distance_m), (Some(2700.0), Some(16500.0)));
    assert_eq!(
        a.avg_cadence, None,
        "cycling cadence is not a running cadence"
    );

    let laps = map::laps(&fixture("splits_ride.json"));
    assert_eq!(laps.len(), 4);
    let intensities: Vec<_> = laps.iter().map(|l| l.intensity.as_deref()).collect();
    assert_eq!(
        intensities,
        [
            Some("WARMUP"),
            Some("INTERVAL"),
            Some("INTERVAL"),
            Some("COOLDOWN")
        ]
    );
    assert_eq!((laps[2].avg_hr, laps[2].max_hr), (Some(126.0), Some(134.0)));
    assert_eq!(laps[2].power_w, Some(132.0));
    assert_eq!(laps[2].cadence, None);

    let zones = map::hr_zones(&fixture("hr_zones_ride.json"));
    assert_eq!(zones.len(), 5);
    assert_eq!(zones[1].seconds, Some(1800.0));
}

#[test]
fn hr_zones_are_sorted_by_zone() {
    let zones = map::hr_zones(&fixture("hr_zones.json"));
    let ids: Vec<i64> = zones.iter().map(|z| z.zone).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(
        (zones[0].low_bpm, zones[0].seconds),
        (Some(97.0), Some(1500.0))
    );
    assert_eq!(
        (zones[1].low_bpm, zones[1].seconds),
        (Some(116.0), Some(330.0))
    );
}

#[test]
fn time_helpers() {
    assert_eq!(
        map::naive_iso("2026-11-21 06:05:10").as_deref(),
        Some("2026-11-21T06:05:10")
    );
    assert_eq!(
        map::naive_iso("2026-11-21T06:05:10.0").as_deref(),
        Some("2026-11-21T06:05:10")
    );
    assert_eq!(map::naive_iso("not a time"), None);
    assert_eq!(
        map::utc_from_millis(1_779_377_400_000.0).as_deref(),
        Some("2026-05-21T15:30:00Z")
    );
    assert_eq!(map::garmin_activity_id("garmin:42"), Some(42));
    assert_eq!(
        map::garmin_activity_id("apple:2026-11-21 06:00:00 +0700"),
        None
    );
}

#[test]
fn ecg_summary_maps_the_list_row() {
    let list = fixture("ecg_list.json");
    let rows: Vec<_> = list["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| map::ecg_summary(r).unwrap())
        .collect();
    assert_eq!(rows[0].id, "00000000-0000-4000-8000-000000000001");
    let e = &rows[0].ecg;
    assert_eq!(e.recorded_local, "2026-12-17T13:15:03");
    assert_eq!(
        (e.classification.as_str(), e.raw_classification.as_deref()),
        ("Sinus Rhythm", Some("SINUS_NORMAL"))
    );
    assert_eq!((e.source.as_str(), e.avg_hr), ("garmin", Some(69.0)));
    // Garmin sends an empty productName; the device is looked up by part number.
    assert_eq!(e.device, None);
    assert_eq!(rows[0].part_number.as_deref(), Some("006-B4954-00"));
    assert_eq!(rows[1].ecg.classification, "Atrial Fibrillation");
    assert_eq!(rows[1].ecg.avg_hr, Some(112.0));
}

#[test]
fn ecg_summary_falls_back_to_utc_start_plus_offset() {
    let mut row = fixture("ecg_list.json")["content"][0].clone();
    row.as_object_mut().unwrap().remove("startTimeLocal");
    assert_eq!(
        map::ecg_summary(&row).unwrap().ecg.recorded_local,
        "2026-12-17T13:15:03"
    );
    row.as_object_mut().unwrap().remove("detailId");
    assert!(map::ecg_summary(&row).is_none());
    assert!(map::ecg_summary(&Value::Null).is_none());
}

#[test]
fn ecg_classification_uses_the_apple_labels_and_titles_the_rest() {
    for (raw, label) in [
        ("SINUS_NORMAL", "Sinus Rhythm"),
        ("SINUS_RHYTHM", "Sinus Rhythm"),
        ("AFIB", "Atrial Fibrillation"),
        ("ATRIAL_FIBRILLATION", "Atrial Fibrillation"),
        ("INCONCLUSIVE", "Inconclusive"),
        ("POOR_RECORDING", "Poor Recording"),
        ("HIGH_HEART_RATE", "High Heart Rate"),
    ] {
        assert_eq!(map::ecg_classification(raw), label, "{raw}");
    }
}

#[test]
fn ecg_waveform_maps_reading_and_refuses_unusable_traces() {
    let detail = fixture("ecg_detail.json");
    let w = map::ecg_waveform(&detail, "2026-12-17T13:15:03").unwrap();
    assert_eq!(w.source, "garmin");
    assert_eq!(w.recorded_local, "2026-12-17T13:15:03");
    assert_eq!(
        (w.lead.as_str(), w.unit.as_str(), w.sample_rate_hz),
        ("Lead I", "mV", 128.0)
    );
    assert_eq!(w.samples.len(), 16);
    assert_eq!(w.samples[10], 2.7);

    let mut broken = detail.clone();
    broken["reading"]["samples"] = serde_json::json!([0.1, "x", 0.2]);
    assert!(map::ecg_waveform(&broken, "t").is_none());
    broken["reading"]["samples"] = serde_json::json!([]);
    assert!(map::ecg_waveform(&broken, "t").is_none());
    let mut no_rate = detail.clone();
    no_rate["reading"]["sampleRate"] = serde_json::json!(0);
    assert!(map::ecg_waveform(&no_rate, "t").is_none());
    assert!(map::ecg_waveform(&serde_json::json!({"summary": {}}), "t").is_none());
}

#[test]
fn device_name_matches_by_part_number() {
    let devices = fixture("ecg_devices.json");
    assert_eq!(
        map::device_name(&devices, "006-B4954-00").as_deref(),
        Some("fenix 9 Pro - 51 mm")
    );
    assert_eq!(map::device_name(&devices, "006-B0000-00"), None);
    assert_eq!(map::device_name(&Value::Null, "x"), None);
}
