use std::io::Write;

use pulse_core::apple::export::{import as import_export, parse_ecg_csv, read_export};
use pulse_core::apple::ingest::{PayloadSource, ingest, parse};
use pulse_core::apple::{SleepSegment, SleepValue, parse_ts, sleep_night, sleep_nights};
use serde_json::{Value, json};
use store::{ActivityKind, Store};

fn metric(s: &Store, name: &str, day: &str) -> Option<f64> {
    s.metrics_range(name, Some("apple"), day, day)
        .unwrap()
        .first()
        .map(|m| m.value)
}

fn hae() -> Value {
    json!({"data": {
        "metrics": [
            {"name": "resting_heart_rate", "units": "count/min", "data": [
                {"date": "2026-11-22 07:00:00 +0700", "qty": 60},
                {"date": "2026-11-22 20:00:00 +0700", "qty": 62},
                {"date": "2026-11-21 07:00:00 +0700", "qty": 59}]},
            {"name": "step_count", "units": "count", "data": [
                {"date": "2026-11-22 00:00:00 +0700", "qty": "1,200"},
                {"date": "2026-11-22 13:00:00 +0700", "qty": 800},
                {"date": "", "qty": 5}]},
            {"name": "blood_oxygen_saturation", "units": "%", "data": [
                {"date": "2026-11-22 03:00:00 +0700", "qty": 96}]},
            {"name": "heart_rate", "units": "count/min", "data": [
                {"date": "2026-11-22 03:00:00 +0700", "Min": 50, "Avg": 70, "Max": 90}]},
            {"name": "weight_body_mass", "units": "lb", "data": [
                {"date": "2026-11-22 08:00:00 +0700", "qty": 154}]},
            {"name": "mindful_minutes", "units": "min", "data": []},
            {"name": "sleep_analysis", "units": "hr", "data": [
                {"startDate": "2026-11-21 23:00:00 +0700", "endDate": "2026-11-22 01:00:00 +0700", "value": "Core"},
                {"startDate": "2026-11-22 01:00:00 +0700", "endDate": "2026-11-22 02:00:00 +0700", "value": "Deep"},
                {"startDate": "2026-11-22 02:00:00 +0700", "endDate": "2026-11-22 02:15:00 +0700", "value": "Awake"},
                {"startDate": "2026-11-22 02:15:00 +0700", "endDate": "2026-11-22 03:15:00 +0700", "value": "REM"},
                {"startDate": "2026-11-21 22:30:00 +0700", "endDate": "2026-11-22 03:30:00 +0700", "value": "In Bed"},
                {"startDate": "2026-11-21 23:30:00 +0700", "endDate": "2026-11-22 00:30:00 +0700", "value": "Core"}]}
        ],
        "workouts": [{
            "name": "Outdoor Run", "start": "2026-11-22 16:27:11 +0700", "end": "2026-11-22 17:08:24 +0700",
            "duration": 2473.4, "distance": {"qty": 3.1, "units": "mi"},
            "activeEnergyBurned": {"qty": 1000, "units": "kJ"},
            "heartRate": {"avg": {"qty": 125, "units": "bpm"}, "max": {"qty": 140, "units": "bpm"}},
            "stepCadence": {"qty": 150, "units": "spm"}}],
        "ecg": [{"start": "2026-11-19 08:00:00 +0700", "classification": "Sinus Rhythm",
                 "source": "Watch7,9", "averageHeartRate": 72}]
    }})
}

#[test]
fn health_auto_export_payload() {
    let p = parse(&hae()).unwrap();
    assert_eq!(p.source, PayloadSource::HealthAutoExport);
    let s = Store::open_in_memory().unwrap();
    let r = ingest(&s, &hae()).unwrap();
    let c = |k: &str| r.counts.get(k).copied();
    assert_eq!(c("resting_hr"), Some(2));
    assert_eq!(c("steps"), Some(1));
    assert_eq!(c("ignored_metrics"), Some(1));
    assert_eq!(
        (c("sleep_nights"), c("workouts"), c("ecg")),
        (Some(1), Some(1), Some(1))
    );

    assert_eq!(metric(&s, "resting_hr", "2026-11-22"), Some(61.0));
    assert_eq!(metric(&s, "resting_hr", "2026-11-21"), Some(59.0));
    assert_eq!(metric(&s, "steps", "2026-11-22"), Some(2000.0));
    assert_eq!(metric(&s, "spo2", "2026-11-22"), Some(0.96));
    assert_eq!(metric(&s, "heart_rate", "2026-11-22"), Some(70.0));
    assert!((metric(&s, "weight", "2026-11-22").unwrap() - 69.853).abs() < 1e-3);

    let n = s.latest_sleep("2026-11-30").unwrap().unwrap();
    assert_eq!(
        (n.source.as_str(), n.night.as_str()),
        ("apple", "2026-11-21")
    );
    // Overlapping core samples are merged: 23:00–02:00 + 02:15–03:15.
    assert_eq!(n.total_s, 4.0 * 3600.0);
    assert_eq!(
        (n.deep_s, n.light_s, n.rem_s, n.awake_s),
        (Some(3600.0), Some(7200.0), Some(3600.0), Some(900.0))
    );
    assert_eq!(
        (n.start_utc.as_str(), n.end_utc.as_str()),
        ("2026-11-21T16:00:00Z", "2026-11-21T20:15:00Z")
    );
    assert_eq!(s.sleep_stages_for("apple", "2026-11-21").unwrap().len(), 5);

    let a = s
        .activity("apple:2026-11-22 16:27:11 +0700")
        .unwrap()
        .unwrap();
    assert_eq!(
        (a.kind, a.start_local.as_str(), a.start_utc.as_str()),
        (
            ActivityKind::Running,
            "2026-11-22T16:27:11",
            "2026-11-22T09:27:11Z"
        )
    );
    assert!((a.distance_m.unwrap() - 4988.966).abs() < 1e-3);
    assert!((a.calories.unwrap() - 239.006).abs() < 1e-3);
    assert_eq!(
        (a.avg_hr, a.max_hr, a.avg_cadence, a.duration_s),
        (Some(125.0), Some(140.0), Some(150.0), Some(2473.4))
    );

    let e = s.latest_ecg().unwrap().unwrap();
    assert_eq!(
        (e.recorded_local.as_str(), e.device.as_deref(), e.avg_hr),
        ("2026-11-19T08:00:00", Some("Watch7,9"), Some(72.0))
    );
}

#[test]
fn sleep_keep_longer_protects_complete_nights() {
    let s = Store::open_in_memory().unwrap();
    ingest(&s, &hae()).unwrap();
    // A later push that starts mid-night only carries part of it.
    let partial = json!({"data": {"metrics": [{"name": "sleep_analysis", "data": [
        {"startDate": "2026-11-22 01:00:00 +0700", "endDate": "2026-11-22 02:00:00 +0700", "value": "Deep"}]}]}});
    let r = ingest(&s, &partial).unwrap();
    assert_eq!(r.counts["sleep_nights"], 0);
    let n = s.latest_sleep("2026-11-30").unwrap().unwrap();
    assert_eq!(n.total_s, 4.0 * 3600.0);
    assert_eq!(s.sleep_stages_for("apple", "2026-11-21").unwrap().len(), 5);
    // A longer copy replaces it.
    let longer = json!({"data": {"metrics": [{"name": "sleep_analysis", "data": [
        {"startDate": "2026-11-21 22:00:00 +0700", "endDate": "2026-11-22 05:00:00 +0700", "value": "Asleep"}]}]}});
    assert_eq!(ingest(&s, &longer).unwrap().counts["sleep_nights"], 1);
    let n = s.latest_sleep("2026-11-30").unwrap().unwrap();
    assert_eq!((n.total_s, n.deep_s), (7.0 * 3600.0, None));
    // Summarized HAE entries (hours) go through the same rule.
    let summary = json!({"data": {"metrics": [{"name": "sleep_analysis", "data": [
        {"sleepStart": "2026-11-21 22:00:00 +0700", "sleepEnd": "2026-11-22 04:00:00 +0700",
         "asleep": 6, "deep": 1, "core": 3, "rem": 2, "awake": 0.5}]}]}});
    assert_eq!(ingest(&s, &summary).unwrap().counts["sleep_nights"], 0);
}

#[test]
fn sleep_night_key_is_the_evening() {
    let t = |s: &str| parse_ts(s).unwrap();
    assert_eq!(
        sleep_night(&t("2026-11-22 01:09:00 +0700")).to_string(),
        "2026-11-21"
    );
    assert_eq!(
        sleep_night(&t("2026-11-21 21:39:00 +0700")).to_string(),
        "2026-11-21"
    );
    assert_eq!(
        sleep_night(&t("2026-11-22 11:59:00 +0700")).to_string(),
        "2026-11-21"
    );
    assert_eq!(
        sleep_night(&t("2026-11-22 12:00:00 +0700")).to_string(),
        "2026-11-22"
    );
    // in-bed only → no night
    let seg = SleepSegment {
        value: SleepValue::InBed,
        start: t("2026-11-21 22:00:00 +0700"),
        end: t("2026-11-22 06:00:00 +0700"),
    };
    assert!(sleep_nights(&[seg]).is_empty());
}

#[test]
fn shortcuts_payload() {
    let payload = json!({
        "source": "shortcuts",
        "resting_hr": "2026-11-22T07:00:00+07:00|58\n2026-11-23T07:00:00+07:00 | 57\n",
        "steps": ["2026-11-22T10:00:00+07:00|1000", "2026-11-22T18:00:00+07:00|2,500"],
        "hrv": "",
        "sleep": "2026-11-22T23:00:00+07:00|2026-11-23T05:00:00+07:00|Core\n2026-11-23T05:00:00+07:00|2026-11-23T06:00:00+07:00|Bogus\nbad line\n"
    });
    let s = Store::open_in_memory().unwrap();
    let r = ingest(&s, &payload).unwrap();
    assert_eq!(r.source, PayloadSource::Shortcuts);
    let c = |k: &str| r.counts.get(k).copied();
    assert_eq!(
        (c("resting_hr"), c("steps"), c("hrv")),
        (Some(2), Some(1), None)
    );
    assert_eq!(
        (c("sleep_nights"), c("unknown_sleep_stages")),
        (Some(1), Some(1))
    );
    assert_eq!(metric(&s, "resting_hr", "2026-11-23"), Some(57.0));
    assert_eq!(metric(&s, "steps", "2026-11-22"), Some(3500.0));
    assert_eq!(
        s.latest_sleep("2026-11-30").unwrap().unwrap().total_s,
        6.0 * 3600.0
    );
    assert_eq!(serde_json::to_value(&r).unwrap()["source"], "shortcuts");

    assert!(parse(&json!({"hello": 1})).is_err());
    assert!(
        parse(&json!({"source": "shortcuts", "steps": "2026-11-22T10:00:00+07:00|lots"})).is_err()
    );
}

const EXPORT_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE HealthData [
<!-- HealthKit Export Version: 13 -->
<!ELEMENT HealthData (ExportDate,Me,(Record|Correlation|Workout|ActivitySummary)*)>
<!ATTLIST HealthData locale CDATA #REQUIRED>
<!ATTLIST Record type CDATA #REQUIRED unit CDATA #IMPLIED value CDATA #IMPLIED>
]>
<HealthData locale="en_TH">
 <ExportDate value="2026-11-23 10:00:00 +0700"/>
 <Me HKCharacteristicTypeIdentifierDateOfBirth="1980-01-01" HKCharacteristicTypeIdentifierBiologicalSex="HKBiologicalSexMale"/>
 <Record type="HKQuantityTypeIdentifierRestingHeartRate" sourceName="Apple Watch" sourceVersion="11.1" unit="count/min" creationDate="2026-11-22 23:00:00 +0700" startDate="2026-11-22 07:00:00 +0700" endDate="2026-11-22 22:00:00 +0700" value="58"/>
 <Record type="HKQuantityTypeIdentifierStepCount" sourceName="iPhone" unit="count" startDate="2026-11-22 08:00:00 +0700" endDate="2026-11-22 08:30:00 +0700" value="3000"/>
 <Record type="HKQuantityTypeIdentifierStepCount" sourceName="iPhone" unit="count" startDate="2026-11-22 12:00:00 +0700" endDate="2026-11-22 12:30:00 +0700" value="1000"/>
 <Record type="HKQuantityTypeIdentifierStepCount" sourceName="Apple Watch" unit="count" startDate="2026-11-22 08:00:00 +0700" endDate="2026-11-22 08:30:00 +0700" value="3500"/>
 <Record type="HKQuantityTypeIdentifierOxygenSaturation" sourceName="Apple Watch" unit="%" startDate="2026-11-22 03:00:00 +0700" endDate="2026-11-22 03:00:00 +0700" value="0.97"/>
 <Record type="HKQuantityTypeIdentifierBodyMass" sourceName="Scale &amp; Co" unit="lb" startDate="2026-11-22 08:00:00 +0700" endDate="2026-11-22 08:00:00 +0700" value="154"/>
 <Record type="HKQuantityTypeIdentifierHeartRateVariabilitySDNN" sourceName="Apple Watch" unit="ms" startDate="2026-11-22 03:00:00 +0700" endDate="2026-11-22 03:01:00 +0700" value="42.5">
  <HeartRateVariabilityMetadataList>
   <InstantaneousBeatsPerMinute bpm="60" time="3:00:01.00 AM"/>
  </HeartRateVariabilityMetadataList>
 </Record>
 <Record type="HKQuantityTypeIdentifierDietaryWater" sourceName="App" unit="mL" startDate="2026-11-22 08:00:00 +0700" endDate="2026-11-22 08:00:00 +0700" value="250"/>
 <Record type="HKCategoryTypeIdentifierSleepAnalysis" sourceName="iPhone" startDate="2026-11-21 22:30:00 +0700" endDate="2026-11-22 06:00:00 +0700" value="HKCategoryValueSleepAnalysisInBed"/>
 <Record type="HKCategoryTypeIdentifierSleepAnalysis" sourceName="Apple Watch" startDate="2026-11-21 23:00:00 +0700" endDate="2026-11-22 03:00:00 +0700" value="HKCategoryValueSleepAnalysisAsleepCore"/>
 <Record type="HKCategoryTypeIdentifierSleepAnalysis" sourceName="Apple Watch" startDate="2026-11-22 03:00:00 +0700" endDate="2026-11-22 04:00:00 +0700" value="HKCategoryValueSleepAnalysisAsleepDeep"/>
 <Record type="HKCategoryTypeIdentifierSleepAnalysis" sourceName="Apple Watch" startDate="2026-11-22 04:00:00 +0700" endDate="2026-11-22 04:10:00 +0700" value="HKCategoryValueSleepAnalysisAwake"/>
 <Record type="HKCategoryTypeIdentifierAppleStandHour" sourceName="Apple Watch" startDate="2026-11-22 09:00:00 +0700" endDate="2026-11-22 10:00:00 +0700" value="HKCategoryValueAppleStandHourStood"/>
 <Record type="HKCategoryTypeIdentifierAppleStandHour" sourceName="Apple Watch" startDate="2026-11-22 10:00:00 +0700" endDate="2026-11-22 11:00:00 +0700" value="HKCategoryValueAppleStandHourIdle"/>
 <Workout workoutActivityType="HKWorkoutActivityTypeRunning" duration="41.22" durationUnit="min" sourceName="Apple Watch" creationDate="2026-11-22 17:09:00 +0700" startDate="2026-11-22 16:27:11 +0700" endDate="2026-11-22 17:08:24 +0700">
  <MetadataEntry key="HKIndoorWorkout" value="0"/>
  <WorkoutEvent type="HKWorkoutEventTypeSegment" date="2026-11-22 16:27:11 +0700" duration="5" durationUnit="min"/>
  <WorkoutStatistics type="HKQuantityTypeIdentifierHeartRate" startDate="2026-11-22 16:27:11 +0700" endDate="2026-11-22 17:08:24 +0700" average="126.5" minimum="90" maximum="141" unit="count/min"/>
  <WorkoutStatistics type="HKQuantityTypeIdentifierDistanceWalkingRunning" startDate="2026-11-22 16:27:11 +0700" endDate="2026-11-22 17:08:24 +0700" sum="5.02" unit="km"/>
  <WorkoutStatistics type="HKQuantityTypeIdentifierActiveEnergyBurned" startDate="2026-11-22 16:27:11 +0700" endDate="2026-11-22 17:08:24 +0700" sum="380" unit="kcal"/>
  <WorkoutStatistics type="HKQuantityTypeIdentifierStepCount" startDate="2026-11-22 16:27:11 +0700" endDate="2026-11-22 17:08:24 +0700" sum="6183" unit="count"/>
  <WorkoutRoute sourceName="Apple Watch"><FileReference path="/workout-routes/route_2026-11-22.gpx"/></WorkoutRoute>
 </Workout>
 <Workout workoutActivityType="HKWorkoutActivityTypeTraditionalStrengthTraining" duration="45" durationUnit="min" totalEnergyBurned="200" totalEnergyBurnedUnit="kcal" sourceName="Apple Watch" startDate="2026-11-23 10:00:00 +0700" endDate="2026-11-23 10:45:00 +0700"/>
 <ActivitySummary dateComponents="2026-11-22" activeEnergyBurned="500"/>
</HealthData>
"#;

const ECG_CSV: &str = "Name,Test Runner\nDate of Birth,\"Jan 1, 1980\"\nRecorded Date,2026-11-19 08:00:00 +0700\nClassification,Atrial Fibrillation\nSymptoms,\nSoftware Version,2\nDevice,\"Watch7,9\"\nSample Rate,512 hertz\n\nLead,Lead I\nUnit,µV\n\n-12.345\n-13.0\n";

fn check_imported(s: &Store) {
    assert_eq!(metric(s, "resting_hr", "2026-11-22"), Some(58.0));
    assert_eq!(metric(s, "steps", "2026-11-22"), Some(4000.0)); // largest source total
    assert_eq!(metric(s, "spo2", "2026-11-22"), Some(0.97));
    assert_eq!(metric(s, "hrv", "2026-11-22"), Some(42.5));
    assert!((metric(s, "weight", "2026-11-22").unwrap() - 69.853).abs() < 1e-3);
    assert_eq!(metric(s, "stand_hours", "2026-11-22"), Some(1.0));
    let n = s.latest_sleep("2026-11-30").unwrap().unwrap();
    assert_eq!(
        (n.night.as_str(), n.total_s, n.deep_s, n.awake_s),
        ("2026-11-21", 5.0 * 3600.0, Some(3600.0), Some(600.0))
    );
    let acts = s
        .activities_range("2026-11-01", "2026-11-30", None)
        .unwrap();
    assert_eq!(acts.len(), 2);
    let run = &acts[0];
    assert_eq!(
        (run.id.as_str(), run.kind, run.name.as_str()),
        (
            "apple:2026-11-22 16:27:11 +0700",
            ActivityKind::Running,
            "Running"
        )
    );
    assert!((run.duration_s.unwrap() - 2473.2).abs() < 1e-9);
    assert_eq!(
        (run.distance_m, run.avg_hr, run.max_hr, run.calories),
        (Some(5020.0), Some(126.5), Some(141.0), Some(380.0))
    );
    assert!((run.avg_cadence.unwrap() - 150.0).abs() < 0.01);
    let lift = &acts[1];
    assert_eq!(
        (lift.kind, lift.name.as_str(), lift.calories),
        (
            ActivityKind::Strength,
            "Traditional Strength Training",
            Some(200.0)
        )
    );
    let e = s.latest_ecg().unwrap().unwrap();
    assert_eq!(
        (
            e.recorded_local.as_str(),
            e.classification.as_str(),
            e.device.as_deref()
        ),
        (
            "2026-11-19T08:00:00",
            "Atrial Fibrillation",
            Some("Watch7,9")
        )
    );
}

#[test]
fn export_xml_from_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("apple_health_export");
    std::fs::create_dir_all(root.join("electrocardiograms")).unwrap();
    std::fs::write(root.join("export.xml"), EXPORT_XML).unwrap();
    std::fs::write(root.join("electrocardiograms/ecg_2026-11-19.csv"), ECG_CSV).unwrap();
    let s = Store::open_in_memory().unwrap();
    let c = import_export(&s, dir.path()).unwrap();
    assert_eq!(
        (
            c.records,
            c.written.workouts,
            c.written.ecg,
            c.written.sleep_nights
        ),
        (14, 2, 1, 1)
    );
    check_imported(&s);
    // Re-import changes nothing.
    import_export(&s, &root.join("export.xml")).unwrap();
    check_imported(&s);
}

#[test]
fn export_zip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("apple_health_export/export.xml", opts)
        .unwrap();
    zip.write_all(EXPORT_XML.as_bytes()).unwrap();
    zip.start_file("apple_health_export/export_cda.xml", opts)
        .unwrap();
    zip.write_all(b"<ClinicalDocument/>").unwrap();
    zip.start_file(
        "apple_health_export/electrocardiograms/ecg_2026-11-19.csv",
        opts,
    )
    .unwrap();
    zip.write_all(ECG_CSV.as_bytes()).unwrap();
    zip.finish().unwrap();

    let (batch, records) = read_export(&path).unwrap();
    assert_eq!(
        (records, batch.activities.len(), batch.ecgs.len()),
        (14, 2, 1)
    );
    let s = Store::open_in_memory().unwrap();
    import_export(&s, &path).unwrap();
    check_imported(&s);
}

#[test]
fn ecg_csv_header_and_samples() {
    let r = parse_ecg_csv(ECG_CSV).unwrap();
    assert_eq!(r.ecg.classification, "Atrial Fibrillation");
    assert_eq!(r.ecg.recorded_local, "2026-11-19T08:00:00");
    assert_eq!(r.ecg.device.as_deref(), Some("Watch7,9"));
    let w = r.waveform.unwrap();
    assert_eq!(w.recorded_local, r.ecg.recorded_local);
    assert_eq!(
        (w.lead.as_str(), w.sample_rate_hz, w.unit.as_str()),
        ("Lead I", 512.0, "µV")
    );
    assert_eq!(w.samples, [-12.345f32, -13.0]);
    assert!(parse_ecg_csv("Name,Test Runner\n1.0\n").is_none());
}

#[test]
fn ecg_csv_many_samples_crlf_and_quoted_rate() {
    let mut text = String::from(
        "Name,Test Runner\r\nDate of Birth,\"Jan 1, 1980\"\r\nRecorded Date,2026-11-18 15:31:31 +0700\r\nClassification,Sinus Rhythm\r\nSymptoms,\r\nSoftware Version,2\r\nDevice,\"Watch7,9\"\r\nSample Rate,\"512 hertz\"\r\n\r\nLead,Lead I\r\nUnit,µV\r\n\r\n",
    );
    for i in 0..15_360 {
        text.push_str(&format!("{}\r\n", i as f32 * 0.25 - 100.0));
    }
    text.push_str("not a number\r\n\r\n");
    let r = parse_ecg_csv(&text).unwrap();
    assert_eq!(r.ecg.recorded_local, "2026-11-18T15:31:31");
    assert_eq!(r.ecg.classification, "Sinus Rhythm");
    let w = r.waveform.unwrap();
    assert_eq!(w.sample_rate_hz, 512.0);
    assert_eq!(w.samples.len(), 15_360);
    assert_eq!(w.samples[0], -100.0);
    assert_eq!(*w.samples.last().unwrap(), 15_359.0 * 0.25 - 100.0);
}

#[test]
fn ecg_csv_without_waveform_is_header_only() {
    let header = "Name,Test Runner\nRecorded Date,2026-11-19 08:00:00 +0700\nClassification,Sinus Rhythm\nSample Rate,512 hertz\nLead,Lead I\nUnit,µV\n\n";
    let r = parse_ecg_csv(header).unwrap();
    assert_eq!(r.ecg.classification, "Sinus Rhythm");
    assert!(r.waveform.is_none());
    // Samples without a sample rate cannot be placed in time.
    let no_rate =
        "Recorded Date,2026-11-19 08:00:00 +0700\nClassification,Sinus Rhythm\n\n1.0\n2.0\n";
    assert!(parse_ecg_csv(no_rate).unwrap().waveform.is_none());
}

#[test]
fn import_stores_waveforms_and_replaces_them_on_reimport() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("apple_health_export");
    std::fs::create_dir_all(root.join("electrocardiograms")).unwrap();
    std::fs::write(root.join("export.xml"), EXPORT_XML).unwrap();
    let csv = root.join("electrocardiograms/ecg_2026-11-19.csv");
    std::fs::write(&csv, ECG_CSV).unwrap();
    let s = Store::open_in_memory().unwrap();
    import_export(&s, dir.path()).unwrap();
    let w = s
        .ecg_waveform("apple", "2026-11-19T08:00:00")
        .unwrap()
        .unwrap();
    assert_eq!(w.samples, [-12.345f32, -13.0]);
    assert_eq!(s.ecg_list(10).unwrap().len(), 1);
    assert!(s.ecg_list(10).unwrap()[0].has_waveform);

    // A corrected export replaces the samples.
    std::fs::write(&csv, ECG_CSV.replace("-13.0\n", "-13.0\n4.5\n")).unwrap();
    import_export(&s, dir.path()).unwrap();
    let w = s
        .ecg_waveform("apple", "2026-11-19T08:00:00")
        .unwrap()
        .unwrap();
    assert_eq!(w.samples, [-12.345f32, -13.0, 4.5]);
}
