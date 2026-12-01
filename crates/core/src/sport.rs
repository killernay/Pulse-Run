//! Sports (Run, Ride), their HR zones from the profile and the user's primary Sport.
//!
//! Running zones are today's profile fields (`hr_zones.easy`, `alert_high`,
//! `hr_zones.stop_alert`, optional `hr_zones.source`), each falling back to the AF Base
//! defaults. Ride zones live in `ride_zones`: the same four values plus where they came from
//! (`source`: test, date, medication at the time), or `same_as_run: true` when the doctor
//! confirmed that the running values apply. Without ride zones no Ride plan is created.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use store::Sport;
use store::Store;

use crate::Result;
use crate::doctor::{HR_FLAG_BPM, PROFILE_KEY};
use crate::plan::{ALERT_HIGH, EASY_HR, HrRange};

/// Settings key holding the primary [`Sport`] (`"run"` or `"ride"`; unset means run).
pub const PRIMARY_SPORT_KEY: &str = "primary_sport";
/// Accepted bpm range for any zone value.
pub const ZONE_BPM: (u32, u32) = (60, 220);

/// Garmin workout-service `sportType` of a Sport (connect.garmin.com; cycling verified
/// against a real account in issue #13).
pub fn garmin_sport_type(sport: Sport) -> Value {
    match sport {
        Sport::Run => json!({"sportTypeId": 1, "sportTypeKey": "running", "displayOrder": 1}),
        Sport::Ride => json!({"sportTypeId": 2, "sportTypeKey": "cycling", "displayOrder": 2}),
    }
}

/// The four HR values of one Sport, in bpm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SportZones {
    pub easy_low: u32,
    /// Lap-average ceiling (the HR cap).
    pub easy_high: u32,
    /// Watch alert ceiling.
    pub alert_high: u32,
    /// Stop, walk or stop pedalling, and check the ECG above this.
    pub stop: u32,
}

impl SportZones {
    /// AF Base running defaults.
    pub const RUN_DEFAULT: SportZones = SportZones {
        easy_low: EASY_HR.0,
        easy_high: EASY_HR.1,
        alert_high: ALERT_HIGH,
        stop: HR_FLAG_BPM as u32,
    };

    /// Every value in [`ZONE_BPM`] and `easy_low < easy_high <= alert_high <= stop`.
    pub fn is_valid(&self) -> bool {
        [self.easy_low, self.easy_high, self.alert_high, self.stop]
            .iter()
            .all(|v| (ZONE_BPM.0..=ZONE_BPM.1).contains(v))
            && self.easy_low < self.easy_high
            && self.easy_high <= self.alert_high
            && self.alert_high <= self.stop
    }

    /// Watch alert range of easy steps.
    pub fn easy_alert(&self) -> HrRange {
        HrRange {
            low: self.easy_low,
            high: self.alert_high,
        }
    }
}

/// A bpm value given as a number or numeric text, rounded; `None` outside 30–250.
pub fn bpm(v: Option<&Value>) -> Option<u32> {
    let v = v?;
    let n = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
    (n.is_finite() && (30.0..=250.0).contains(&n)).then(|| n.round() as u32)
}

/// Running zones from the `profile` JSON; missing or malformed parts keep the defaults.
pub fn run_zones(profile: &Value) -> SportZones {
    let d = SportZones::RUN_DEFAULT;
    let zones = profile.get("hr_zones");
    let easy = zones.and_then(|z| z.get("easy"));
    let easy_low = bpm(easy.and_then(|e| e.get(0))).unwrap_or(d.easy_low);
    let easy_high = bpm(easy.and_then(|e| e.get(1)))
        .filter(|h| *h > easy_low)
        .unwrap_or(d.easy_high);
    SportZones {
        easy_low,
        easy_high,
        alert_high: bpm(profile.get("alert_high")).unwrap_or(d.alert_high),
        stop: bpm(zones.and_then(|z| z.get("stop_alert"))).unwrap_or(d.stop),
    }
}

fn filled(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

/// Ride zones from the `profile` JSON: the running zones when the doctor confirmed they
/// apply (`same_as_run`), else the four `ride_zones` values with their test and date.
/// `None` when unset, incomplete or inconsistent.
pub fn ride_zones(profile: &Value) -> Option<SportZones> {
    let r = profile.get("ride_zones").filter(|r| r.is_object())?;
    if r.get("same_as_run").and_then(Value::as_bool) == Some(true) {
        return Some(run_zones(profile));
    }
    let source = r.get("source");
    if !filled(source.and_then(|s| s.get("test"))) || !filled(source.and_then(|s| s.get("date")))
    {
        return None;
    }
    let easy = r.get("easy");
    let z = SportZones {
        easy_low: bpm(easy.and_then(|e| e.get(0)))?,
        easy_high: bpm(easy.and_then(|e| e.get(1)))?,
        alert_high: bpm(r.get("alert_high"))?,
        stop: bpm(r.get("stop_alert"))?,
    };
    z.is_valid().then_some(z)
}

/// Zones of `sport` (always some for running).
pub fn zones(profile: &Value, sport: Sport) -> Option<SportZones> {
    match sport {
        Sport::Run => Some(run_zones(profile)),
        Sport::Ride => ride_zones(profile),
    }
}

/// With `ride_zones.same_as_run`, writes the four running values into `ride_zones` (the
/// copy the doctor confirmed), so the saved profile shows the values in force.
pub fn copy_run_zones_if_confirmed(profile: &mut Value) {
    let run = run_zones(profile);
    let Some(r) = profile.get_mut("ride_zones").and_then(Value::as_object_mut) else {
        return;
    };
    if r.get("same_as_run").and_then(Value::as_bool) != Some(true) {
        return;
    }
    r.insert("easy".into(), json!([run.easy_low, run.easy_high]));
    r.insert("alert_high".into(), json!(run.alert_high));
    r.insert("stop_alert".into(), json!(run.stop));
}

/// The raw `profile` setting (`null` when unset or unreadable).
pub fn profile_json(store: &Store) -> Result<Value> {
    Ok(match store.setting::<Value>(PROFILE_KEY) {
        Ok(v) => v.unwrap_or(Value::Null),
        Err(store::Error::Json(_)) => Value::Null,
        Err(e) => return Err(e.into()),
    })
}

/// The primary Sport; running when unset or unreadable.
pub fn primary_sport(store: &Store) -> Result<Sport> {
    Ok(match store.setting::<Sport>(PRIMARY_SPORT_KEY) {
        Ok(s) => s.unwrap_or_default(),
        Err(store::Error::Json(_)) => Sport::Run,
        Err(e) => return Err(e.into()),
    })
}

/// Sport settings for the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SportStatus {
    pub primary: Sport,
    /// Whether the primary Sport was ever chosen.
    pub chosen: bool,
    pub run_zones: SportZones,
    /// `None` until the profile has usable ride zones.
    pub ride_zones: Option<SportZones>,
}

pub fn status(store: &Store) -> Result<SportStatus> {
    let profile = profile_json(store)?;
    Ok(SportStatus {
        primary: primary_sport(store)?,
        chosen: matches!(store.setting::<Sport>(PRIMARY_SPORT_KEY), Ok(Some(_))),
        run_zones: run_zones(&profile),
        ride_zones: ride_zones(&profile),
    })
}

/// What [`set_primary`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SportChanged {
    pub status: SportStatus,
    /// Days after today were replaced with the new Sport's base plan.
    pub plan_replaced: bool,
    /// A first plan was created (none existed and the Screening allows one).
    pub plan_seeded: bool,
}

/// Saves `sport` as the primary Sport. With `replace_plan`, every plan day after `today`
/// is replaced with `sport`'s base plan; past days and today stay. Fails with
/// [`crate::Error::NoRideZones`] (changing nothing) when a Ride plan is asked for without
/// ride zones. Without a plan, seeds one when the Screening allows it.
pub fn set_primary(
    store: &Store,
    sport: Sport,
    replace_plan: bool,
    today: chrono::NaiveDate,
) -> Result<SportChanged> {
    let has_plan = !store.plan_range("0000-01-01", "9999-12-31")?.is_empty();
    let replace = replace_plan && has_plan;
    if replace {
        let profile = profile_json(store)?;
        if sport == Sport::Ride && ride_zones(&profile).is_none() {
            return Err(crate::Error::NoRideZones);
        }
        store.set_setting(PRIMARY_SPORT_KEY, &sport)?;
        crate::plan::replace_remaining(store, sport, &profile, today)?;
    } else {
        store.set_setting(PRIMARY_SPORT_KEY, &sport)?;
    }
    let plan_seeded = !has_plan && crate::screening::seed_plan_if_allowed(store, today)?;
    Ok(SportChanged {
        status: status(store)?,
        plan_replaced: replace,
        plan_seeded,
    })
}
