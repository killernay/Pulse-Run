//! Pushes the stored training plan to the Garmin Connect calendar.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::NaiveDate;
use garmin::Client;
use pulse_core::plan::{CalendarItem, GarminWorkout, WorkoutRef, plan_sync_diff};
use serde::Serialize;
use serde_json::Value;
use store::Store;

use crate::{Error, Result, lock};

/// Workouts listed per request.
const WORKOUT_PAGE: u32 = 100;

/// What [`push_plan`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct PushCounts {
    /// Workouts that did not exist on Garmin and were uploaded.
    pub uploaded: usize,
    /// Outdated workouts deleted and uploaded again.
    pub replaced: usize,
    /// Workouts already on Garmin with the current description.
    pub reused: usize,
    /// Calendar entries added.
    pub scheduled: usize,
    /// Plan-owned calendar entries removed because the plan no longer wants them.
    pub unscheduled: usize,
    /// Plan days already on the calendar.
    pub already_scheduled: usize,
}

/// Every workout in the account (`/workout-service/workouts`, paged).
async fn garmin_workouts(client: &Client) -> Result<Vec<GarminWorkout>> {
    let mut out = Vec::new();
    let mut start = 0;
    loop {
        let page = client.workouts(start, WORKOUT_PAGE).await?;
        let items = page.as_array().map(Vec::as_slice).unwrap_or_default();
        out.extend(
            items
                .iter()
                .filter_map(|w| serde_json::from_value(w.clone()).ok()),
        );
        if items.len() < WORKOUT_PAGE as usize {
            return Ok(out);
        }
        start += WORKOUT_PAGE;
    }
}

/// Scheduled-workout entries of one calendar month. Completed activities also appear in
/// the calendar (with the workout id they followed); only `itemType: "workout"` entries
/// can be unscheduled.
fn calendar_workouts(month: &Value) -> Vec<CalendarItem> {
    month
        .get("calendarItems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|i| {
            i.get("itemType")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "workout")
        })
        .filter_map(|i| serde_json::from_value(i.clone()).ok())
        .collect()
}

/// Makes the Garmin calendar match the stored plan as trained today
/// ([`pulse_core::screening::training_plan`]: no strides unless the Screening allows them): runs
/// [`plan_sync_diff`] and executes its actions in order (replace and upload, unschedule,
/// schedule). Each template's Garmin id and uploaded description are recorded in the store
/// as soon as it is known, so a push that fails halfway keeps what it did.
///
/// Needs a sign-in; the Personal API is read-only.
pub async fn push_plan(client: &Client, store: &Mutex<Store>) -> Result<PushCounts> {
    if !client.tokens().await.has_session() {
        return Err(Error::NeedsLogin("pushing the plan"));
    }
    let today = chrono::Local::now().date_naive();
    let plan = pulse_core::screening::training_plan(&lock(store), today)?;
    if plan.days.is_empty() {
        return Ok(PushCounts::default());
    }
    let existing = garmin_workouts(client).await?;
    let mut calendar = Vec::new();
    for (year, month) in plan.months() {
        calendar.extend(calendar_workouts(
            &client.scheduled_workouts(year, month).await?,
        ));
    }
    let actions = plan_sync_diff(&existing, &calendar, &plan)?;

    let record = |key: &str, id: i64| -> Result<()> {
        let description = plan.workout(key).map(|w| w.garmin_description());
        lock(store).set_garmin_workout(key, Some(id), description.as_deref())?;
        Ok(())
    };
    let mut ids: HashMap<String, i64> = HashMap::new();
    for r in &actions.reuse {
        record(&r.key, r.workout_id)?;
    }
    for r in &actions.replace {
        match client.delete_workout(r.delete_workout_id).await {
            Err(garmin::Error::Http { status: 404, .. }) | Ok(()) => {}
            Err(e) => return Err(e.into()),
        }
        let id = client.upload_workout(&r.payload).await?.workout_id;
        record(&r.key, id)?;
        ids.insert(r.key.clone(), id);
    }
    for u in &actions.upload {
        let id = client.upload_workout(&u.payload).await?.workout_id;
        record(&u.key, id)?;
        ids.insert(u.key.clone(), id);
    }
    for id in &actions.unschedule {
        client.unschedule_workout(*id).await?;
    }
    for s in &actions.schedule {
        let workout_id = match &s.workout {
            WorkoutRef::Existing(id) => *id,
            WorkoutRef::Uploaded(key) => *ids.get(key).ok_or_else(|| {
                pulse_core::Error::Invalid(format!("workout {key:?} was not uploaded"))
            })?,
        };
        let date = NaiveDate::parse_from_str(&s.date, "%Y-%m-%d")
            .map_err(|e| pulse_core::Error::Invalid(format!("plan day {:?}: {e}", s.date)))?;
        client.schedule_workout(workout_id, date).await?;
    }

    Ok(PushCounts {
        uploaded: actions.upload.len(),
        replaced: actions.replace.len(),
        reused: actions.reuse.len(),
        scheduled: actions.schedule.len(),
        unscheduled: actions.unschedule.len(),
        already_scheduled: actions.already_scheduled,
    })
}

#[cfg(test)]
mod tests {
    use super::calendar_workouts;

    #[test]
    fn calendar_keeps_only_scheduled_workouts() {
        let month =
            serde_json::from_str(include_str!("../tests/fixtures/calendar_month.json")).unwrap();
        let ids: Vec<i64> = calendar_workouts(&month).iter().map(|i| i.id).collect();
        assert_eq!(ids, [900001, 900003]);
    }
}
