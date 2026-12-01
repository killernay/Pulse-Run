//! `recovery(days)`: daily recovery markers and the sleep nights behind them.

use std::collections::{BTreeMap, HashMap};

use chrono::{Days, NaiveDate};
use pulse_core::num::round;
use pulse_core::source::{APPLE, GARMIN};
use serde::Serialize;
use store::Store;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecoveryDay {
    pub date: String,
    /// Resting HR (Garmin, else Apple).
    pub rhr: Option<f64>,
    /// Overnight HRV in ms (Garmin, else Apple).
    pub hrv: Option<f64>,
    /// The night ending this morning (keyed by the evening before); Apple's duration wins
    /// when both recorded it, as in the exercise dashboard.
    pub sleep_hours: Option<f64>,
    /// Garmin sleep score of that night.
    pub sleep_score: Option<f64>,
    pub readiness: Option<f64>,
    pub body_battery_high: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SleepNightView {
    /// Date of the evening the night starts.
    pub night: String,
    pub total_h: f64,
    pub deep_h: Option<f64>,
    pub rem_h: Option<f64>,
    pub light_h: Option<f64>,
    pub awake_h: Option<f64>,
    pub score: Option<f64>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recovery {
    pub daily: Vec<RecoveryDay>,
    /// Every recorded night (one row per source), oldest first.
    pub sleep_nights: Vec<SleepNightView>,
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn hours(s: f64) -> f64 {
    round(s / 3600.0, 2)
}

/// The `days` days ending `today`.
pub fn recovery(store: &Store, today: NaiveDate, days: u32) -> store::Result<Recovery> {
    let start = today
        .checked_sub_days(Days::new(u64::from(days.max(1)) - 1))
        .unwrap_or(today);
    let (from, to) = (iso(start), iso(today));
    let series = |metric: &str, source: &str| -> store::Result<HashMap<String, f64>> {
        Ok(store
            .metrics_range(metric, Some(source), &from, &to)?
            .into_iter()
            .map(|m| (m.day, m.value))
            .collect())
    };
    let rhr = (series("resting_hr", GARMIN)?, series("resting_hr", APPLE)?);
    let hrv = (series("hrv", GARMIN)?, series("hrv", APPLE)?);
    let readiness = series("training_readiness", GARMIN)?;
    let battery = series("body_battery_high", GARMIN)?;

    let first_night = start.pred_opt().unwrap_or(start);
    let nights: Vec<_> = store
        .sleep_nights_range(&iso(first_night), &to)?
        .into_iter()
        .filter(|n| n.total_s > 0.0)
        .collect();
    // night → (hours, score)
    let mut by_night: BTreeMap<&str, (Option<f64>, Option<f64>, bool)> = BTreeMap::new();
    for n in &nights {
        let e = by_night
            .entry(n.night.as_str())
            .or_insert((None, None, false));
        let apple = n.source == APPLE;
        if e.0.is_none() || (apple && !e.2) {
            *e = (Some(round(n.total_s / 3600.0, 1)), e.1, apple);
        }
        if n.score.is_some() {
            e.1 = n.score;
        }
    }

    let mut daily = Vec::new();
    let mut d = start;
    while d <= today {
        let key = iso(d);
        let night = d
            .pred_opt()
            .map(iso)
            .and_then(|k| by_night.get(k.as_str()).copied());
        daily.push(RecoveryDay {
            rhr: rhr.0.get(&key).or_else(|| rhr.1.get(&key)).copied(),
            hrv: hrv.0.get(&key).or_else(|| hrv.1.get(&key)).copied(),
            sleep_hours: night.and_then(|n| n.0),
            sleep_score: night.and_then(|n| n.1),
            readiness: readiness.get(&key).copied(),
            body_battery_high: battery.get(&key).copied(),
            date: key,
        });
        d = match d.succ_opt() {
            Some(n) => n,
            None => break,
        };
    }

    let sleep_nights = nights
        .iter()
        .map(|n| SleepNightView {
            night: n.night.clone(),
            total_h: hours(n.total_s),
            deep_h: n.deep_s.map(hours),
            rem_h: n.rem_s.map(hours),
            light_h: n.light_s.map(hours),
            awake_h: n.awake_s.map(hours),
            score: n.score,
            source: n.source.clone(),
        })
        .collect();
    Ok(Recovery {
        daily,
        sleep_nights,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::{MetricDaily, SleepNight};

    fn metric(source: &str, metric: &str, day: &str, value: f64) -> MetricDaily {
        MetricDaily {
            source: source.into(),
            metric: metric.into(),
            day: day.into(),
            value,
            unit: String::new(),
        }
    }

    fn night(source: &str, night: &str, total_s: f64, score: Option<f64>) -> SleepNight {
        SleepNight {
            source: source.into(),
            night: night.into(),
            start_utc: format!("{night}T15:00:00Z"),
            end_utc: format!("{night}T23:00:00Z"),
            total_s,
            deep_s: Some(3600.0),
            light_s: None,
            rem_s: None,
            awake_s: None,
            score,
            avg_hr: None,
            avg_hrv: None,
        }
    }

    #[test]
    fn days_merge_sources() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_metrics(&[
            metric(GARMIN, "resting_hr", "2026-11-21", 55.0),
            metric(APPLE, "resting_hr", "2026-11-21", 60.0),
            metric(APPLE, "resting_hr", "2026-11-22", 58.0),
            metric(APPLE, "hrv", "2026-11-22", 33.0),
            metric(GARMIN, "training_readiness", "2026-11-22", 38.0),
            metric(GARMIN, "body_battery_high", "2026-11-22", 88.0),
        ])
        .unwrap();
        s.upsert_sleep_night(
            &night(GARMIN, "2026-11-21", 7.0 * 3600.0, Some(71.0)),
            false,
        )
        .unwrap();
        s.upsert_sleep_night(&night(APPLE, "2026-11-21", 7.5 * 3600.0, None), false)
            .unwrap();

        let r = recovery(&s, NaiveDate::from_ymd_opt(2026, 11, 22).unwrap(), 2).unwrap();
        assert_eq!(r.daily.len(), 2);
        assert_eq!(r.daily[0].rhr, Some(55.0), "Garmin first");
        let today = &r.daily[1];
        assert_eq!(today.date, "2026-11-22");
        assert_eq!((today.rhr, today.hrv), (Some(58.0), Some(33.0)));
        assert_eq!(
            (today.sleep_hours, today.sleep_score),
            (Some(7.5), Some(71.0))
        );
        assert_eq!(
            (today.readiness, today.body_battery_high),
            (Some(38.0), Some(88.0))
        );
        assert_eq!(r.sleep_nights.len(), 2);
        assert_eq!(r.sleep_nights[0].deep_h, Some(1.0));
    }
}
