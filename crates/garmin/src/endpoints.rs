//! Endpoint methods. Paths follow python-garminconnect's `Garmin` facade; the Personal API
//! paths follow the gconnect (MIT) documentation.
//!
//! Answers are returned as raw [`serde_json::Value`] so the sync layer can store them as-is.

use chrono::{Datelike, Days, NaiveDate};
use serde::Serialize;
use serde_json::{Value, json};

use crate::client::{Api, Client};
use crate::error::{Error, Result};
use crate::http::Method;

/// Python `MAX_ACTIVITY_LIMIT`.
pub const MAX_ACTIVITY_LIMIT: u32 = 1000;
/// Garmin answers at most 28 days per daily-steps request.
const STEPS_CHUNK_DAYS: u64 = 28;
/// Page size of `activities_by_date`, as the web app and Python use.
const ACTIVITY_PAGE: u32 = 20;

/// Answer of [`Client::upload_workout`].
#[derive(Clone, Debug)]
pub struct UploadedWorkout {
    pub workout_id: i64,
    /// The full workout Garmin stored.
    pub response: Value,
}

fn d(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// Percent-encodes one path segment (display names are user-chosen).
fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn check_range(start: NaiveDate, end: NaiveDate) -> Result<()> {
    if start > end {
        Err(Error::InvalidInput(format!(
            "start {start} is after end {end}"
        )))
    } else {
        Ok(())
    }
}

/// Inclusive `[start, end]` split into chunks of at most `days` days.
fn chunks(start: NaiveDate, end: NaiveDate, days: u64) -> Vec<(NaiveDate, NaiveDate)> {
    let mut out = Vec::new();
    let mut s = start;
    while s <= end {
        let e = s
            .checked_add_days(Days::new(days - 1))
            .map_or(end, |e| e.min(end));
        out.push((s, e));
        match e.checked_add_days(Days::new(1)) {
            Some(n) => s = n,
            None => break,
        }
    }
    out
}

/// Appends the rows of `part` to `acc`: arrays are concatenated, and for objects the array
/// under `key` is.
fn merge_rows(acc: &mut Option<Value>, part: Value, key: Option<&str>) {
    let Some(a) = acc else {
        *acc = Some(part);
        return;
    };
    match (key, a, part) {
        (None, Value::Array(a), Value::Array(p)) => a.extend(p),
        (Some(k), Value::Object(a), Value::Object(mut p)) => {
            if let (Some(Value::Array(dst)), Some(Value::Array(src))) = (a.get_mut(k), p.remove(k))
            {
                dst.extend(src);
            }
        }
        // An empty chunk (204) adds nothing.
        (_, _, Value::Null) => {}
        (_, a, p) => *a = p,
    }
}

impl Client {
    // ------------------------------------------------------------------ profile

    /// `/userprofile-service/socialProfile` (holds `displayName`, `fullName`).
    pub async fn social_profile(&self) -> Result<Value> {
        self.get("/userprofile-service/socialProfile", &[]).await
    }

    /// The display name that several daily endpoints need in their path.
    pub async fn display_name(&self) -> Result<String> {
        let p = self.social_profile().await?;
        p.get("displayName")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| Error::Decode("social profile has no displayName".into()))
    }

    /// `/userprofile-service/userprofile/user-settings` (Python `get_user_profile`).
    pub async fn user_settings(&self) -> Result<Value> {
        self.get("/userprofile-service/userprofile/user-settings", &[])
            .await
    }

    // ------------------------------------------------------------------ daily

    /// Daily summary (Python `get_stats` / `get_user_summary`).
    pub async fn daily_stats(&self, display_name: &str, date: NaiveDate) -> Result<Value> {
        let v = self
            .get(
                &format!(
                    "/usersummary-service/usersummary/daily/{}",
                    seg(display_name)
                ),
                &[("calendarDate", d(date))],
            )
            .await?;
        if v.get("privacyProtected").and_then(Value::as_bool) == Some(true) {
            return Err(Error::Blocked(
                "the daily summary is privacy protected (wrong display name?)".into(),
            ));
        }
        Ok(v)
    }

    /// Resting heart rate for one day (metricId 60).
    pub async fn resting_hr(&self, display_name: &str, date: NaiveDate) -> Result<Value> {
        self.get(
            &format!("/userstats-service/wellness/daily/{}", seg(display_name)),
            &[
                ("fromDate", d(date)),
                ("untilDate", d(date)),
                ("metricId", "60".into()),
            ],
        )
        .await
    }

    /// HRV for one day (`Null` when the watch recorded none).
    pub async fn hrv(&self, date: NaiveDate) -> Result<Value> {
        self.get(&format!("/hrv-service/hrv/{}", d(date)), &[])
            .await
    }

    pub async fn sleep(&self, display_name: &str, date: NaiveDate) -> Result<Value> {
        self.get(
            &format!(
                "/wellness-service/wellness/dailySleepData/{}",
                seg(display_name)
            ),
            &[("date", d(date)), ("nonSleepBufferMinutes", "60".into())],
        )
        .await
    }

    pub async fn training_readiness(&self, date: NaiveDate) -> Result<Value> {
        self.get(
            &format!("/metrics-service/metrics/trainingreadiness/{}", d(date)),
            &[],
        )
        .await
    }

    /// Daily steps for an inclusive range; split into 28-day requests and concatenated.
    pub async fn daily_steps(&self, start: NaiveDate, end: NaiveDate) -> Result<Value> {
        check_range(start, end)?;
        let mut acc = None;
        for (s, e) in chunks(start, end, STEPS_CHUNK_DAYS) {
            let part = self
                .get(
                    &format!("/usersummary-service/stats/steps/daily/{}/{}", d(s), d(e)),
                    &[],
                )
                .await?;
            merge_rows(&mut acc, part, None);
        }
        Ok(acc.unwrap_or(Value::Array(Vec::new())))
    }

    /// Max metrics (VO2 max) for one day.
    pub async fn max_metrics(&self, date: NaiveDate) -> Result<Value> {
        self.get(
            &format!(
                "/metrics-service/metrics/maxmet/daily/{}/{}",
                d(date),
                d(date)
            ),
            &[],
        )
        .await
    }

    // ------------------------------------------------------------------ activities

    /// Newest-first activity list; `start` is an offset, `limit` 1..=1000.
    pub async fn activities(&self, start: u32, limit: u32) -> Result<Value> {
        if limit == 0 || limit > MAX_ACTIVITY_LIMIT {
            return Err(Error::InvalidInput(format!(
                "limit must be 1..={MAX_ACTIVITY_LIMIT}"
            )));
        }
        let v = self
            .get(
                "/activitylist-service/activities/search/activities",
                &[("start", start.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(if v.is_null() {
            Value::Array(Vec::new())
        } else {
            v
        })
    }

    /// All activities between two dates (inclusive), fetched 20 at a time like the web app.
    /// `activity_type` is e.g. `"running"`.
    pub async fn activities_by_date(
        &self,
        start: NaiveDate,
        end: Option<NaiveDate>,
        activity_type: Option<&str>,
    ) -> Result<Vec<Value>> {
        if let Some(end) = end {
            check_range(start, end)?;
        }
        let mut out = Vec::new();
        let mut offset = 0u32;
        loop {
            let mut q = vec![
                ("startDate", d(start)),
                ("start", offset.to_string()),
                ("limit", ACTIVITY_PAGE.to_string()),
            ];
            if let Some(end) = end {
                q.push(("endDate", d(end)));
            }
            if let Some(t) = activity_type {
                q.push(("activityType", t.to_string()));
            }
            match self
                .get("/activitylist-service/activities/search/activities", &q)
                .await?
            {
                Value::Array(page) if !page.is_empty() => {
                    out.extend(page);
                    offset += ACTIVITY_PAGE;
                }
                _ => return Ok(out),
            }
        }
    }

    /// Activity summary (`summaryDTO`, basic splits).
    pub async fn activity(&self, activity_id: i64) -> Result<Value> {
        self.get(&format!("/activity-service/activity/{activity_id}"), &[])
            .await
    }

    /// Laps (`lapDTOs`).
    pub async fn activity_splits(&self, activity_id: i64) -> Result<Value> {
        self.get(
            &format!("/activity-service/activity/{activity_id}/splits"),
            &[],
        )
        .await
    }

    /// Seconds in each heart-rate zone.
    pub async fn activity_hr_zones(&self, activity_id: i64) -> Result<Value> {
        self.get(
            &format!("/activity-service/activity/{activity_id}/hrTimeInZones"),
            &[],
        )
        .await
    }

    /// The devices registered to the account (`partNumber`, `productDisplayName`, ...).
    pub async fn devices(&self) -> Result<Value> {
        self.get("/device-service/deviceregistration/devices", &[])
            .await
    }

    pub async fn device_last_used(&self) -> Result<Value> {
        self.get("/device-service/deviceservice/mylastused", &[])
            .await
    }

    // ------------------------------------------------------------------ ECG (ghs host)

    /// One page of ECG recordings (`/ghs/ecg/v1/ecg/list`, newest first); `page` is the token
    /// of the previous answer. Accounts without the ECG feature get HTTP 404.
    pub async fn ecg_list(
        &self,
        first_day: NaiveDate,
        last_day: NaiveDate,
        page_size: u32,
        page: Option<&str>,
    ) -> Result<Value> {
        check_range(first_day, last_day)?;
        if page_size == 0 {
            return Err(Error::InvalidInput("page_size must be positive".into()));
        }
        let mut q = vec![
            ("firstDay", d(first_day)),
            ("lastDay", d(last_day)),
            ("pageSize", page_size.to_string()),
        ];
        if let Some(p) = page {
            q.push(("page", p.to_string()));
        }
        self.request(Api::Ghs, Method::Get, "/ghs/ecg/v1/ecg/list", &q, None)
            .await
    }

    /// One ECG recording with its waveform (`/ghs/ecg/v1/ecg/{id}`).
    pub async fn ecg(&self, ecg_id: &str) -> Result<Value> {
        if ecg_id.is_empty()
            || !ecg_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::InvalidInput("ecg id must be alphanumeric".into()));
        }
        self.request(
            Api::Ghs,
            Method::Get,
            &format!("/ghs/ecg/v1/ecg/{ecg_id}"),
            &[],
            None,
        )
        .await
    }

    // ------------------------------------------------------------------ workouts

    pub async fn workouts(&self, start: u32, limit: u32) -> Result<Value> {
        if limit == 0 {
            return Err(Error::InvalidInput("limit must be positive".into()));
        }
        self.get(
            "/workout-service/workouts",
            &[("start", start.to_string()), ("limit", limit.to_string())],
        )
        .await
    }

    pub async fn workout(&self, workout_id: i64) -> Result<Value> {
        self.get(&format!("/workout-service/workout/{workout_id}"), &[])
            .await
    }

    /// Creates a workout template. Accepts a [`crate::workout::Workout`] or raw JSON.
    pub async fn upload_workout<T: Serialize + ?Sized>(
        &self,
        workout: &T,
    ) -> Result<UploadedWorkout> {
        let body = serde_json::to_value(workout)
            .map_err(|e| Error::InvalidInput(format!("workout does not serialize: {e}")))?;
        if !body.is_object() && !body.is_array() {
            return Err(Error::InvalidInput(
                "workout must be a JSON object or array".into(),
            ));
        }
        let response = self
            .request(
                Api::Connect,
                Method::Post,
                "/workout-service/workout",
                &[],
                Some(&body),
            )
            .await?;
        let workout_id = response
            .get("workoutId")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .ok_or_else(|| Error::Decode("upload answer has no workoutId".into()))?;
        Ok(UploadedWorkout {
            workout_id,
            response,
        })
    }

    /// Deletes a workout template.
    pub async fn delete_workout(&self, workout_id: i64) -> Result<()> {
        self.request(
            Api::Connect,
            Method::Delete,
            &format!("/workout-service/workout/{workout_id}"),
            &[],
            None,
        )
        .await
        .map(drop)
    }

    /// Calendar for one month (`month` 1–12; Garmin's path is 0-based).
    pub async fn scheduled_workouts(&self, year: i32, month: u32) -> Result<Value> {
        if !(1..=12).contains(&month) || year < 2000 {
            return Err(Error::InvalidInput(format!(
                "bad year/month {year}-{month}"
            )));
        }
        self.get(
            &format!("/calendar-service/year/{year}/month/{}", month - 1),
            &[],
        )
        .await
    }

    /// Puts a workout template on a calendar day. The answer holds `workoutScheduleId`.
    pub async fn schedule_workout(&self, workout_id: i64, date: NaiveDate) -> Result<Value> {
        let body = json!({ "date": d(date) });
        self.request(
            Api::Connect,
            Method::Post,
            &format!("/workout-service/schedule/{workout_id}"),
            &[],
            Some(&body),
        )
        .await
    }

    /// Removes a scheduled workout from the calendar, keeping the template.
    pub async fn unschedule_workout(&self, scheduled_workout_id: i64) -> Result<()> {
        self.request(
            Api::Connect,
            Method::Delete,
            &format!("/workout-service/schedule/{scheduled_workout_id}"),
            &[],
            None,
        )
        .await
        .map(drop)
    }

    // ------------------------------------------------------------------ Personal API

    async fn personal_range(
        &self,
        start: NaiveDate,
        end: NaiveDate,
        max_days: u64,
        key: Option<&str>,
        path: impl Fn(NaiveDate, NaiveDate) -> String,
    ) -> Result<Value> {
        check_range(start, end)?;
        let mut acc = None;
        for (s, e) in chunks(start, end, max_days) {
            let part = self
                .request(Api::Personal, Method::Get, &path(s, e), &[], None)
                .await?;
            merge_rows(&mut acc, part, key);
        }
        Ok(acc.unwrap_or(Value::Null))
    }

    /// Personal API daily summaries: `{"data": [...]}`, one row per day (90-day requests).
    pub async fn personal_daily_summaries(
        &self,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Value> {
        self.personal_range(start, end, 90, Some("data"), |s, e| {
            format!(
                "/usersummary-service/v2/dailysummaries?startDate={}&endDate={}",
                d(s),
                d(e)
            )
        })
        .await
    }

    /// Personal API sleep: `[...]` of `dailySleepDTO`-shaped rows (31-day requests).
    pub async fn personal_sleep(&self, start: NaiveDate, end: NaiveDate) -> Result<Value> {
        self.personal_range(start, end, 31, None, |s, e| {
            format!(
                "/sleep-service/sleep/dailySleepSummariesByDate?startDate={}&endDate={}",
                d(s),
                d(e)
            )
        })
        .await
    }

    /// Personal API HRV: `{"hrvSummaries": [...]}` (90-day requests).
    pub async fn personal_hrv(&self, start: NaiveDate, end: NaiveDate) -> Result<Value> {
        self.personal_range(start, end, 90, Some("hrvSummaries"), |s, e| {
            format!("/hrv-service/hrv/daily/{}/{}", d(s), d(e))
        })
        .await
    }

    /// Personal API Body Battery: `[...]` daily reports (31-day requests).
    pub async fn personal_body_battery(&self, start: NaiveDate, end: NaiveDate) -> Result<Value> {
        self.personal_range(start, end, 31, None, |s, e| {
            format!(
                "/wellness-service/wellness/bodyBattery/reports/daily?startDate={}&endDate={}",
                d(s),
                d(e)
            )
        })
        .await
    }

    /// Personal API fitness age on `date`.
    pub async fn personal_fitness_age(&self, date: NaiveDate) -> Result<Value> {
        self.request(
            Api::Personal,
            Method::Get,
            &format!("/fitnessage-service/fitnessage/v2/{}", d(date)),
            &[],
            None,
        )
        .await
    }
}

/// `(year, month)` pairs (month 1–12) covering an inclusive date range, for
/// [`Client::scheduled_workouts`].
pub fn months_between(start: NaiveDate, end: NaiveDate) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    let (mut y, mut m) = (start.year(), start.month());
    while (y, m) <= (end.year(), end.month()) {
        out.push((y, m));
        (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn chunks_cover_range() {
        let c = chunks(day("2026-01-01"), day("2026-02-27"), 28);
        assert_eq!(
            c,
            vec![
                (day("2026-01-01"), day("2026-01-28")),
                (day("2026-01-29"), day("2026-02-25")),
                (day("2026-02-26"), day("2026-02-27")),
            ]
        );
    }

    #[test]
    fn segment_encoding() {
        assert_eq!(seg("a b/c"), "a%20b%2Fc");
        assert_eq!(seg("3f2a-11"), "3f2a-11");
    }

    #[test]
    fn merges_keyed_rows() {
        let mut acc = None;
        merge_rows(&mut acc, json!({"data": [1]}), Some("data"));
        merge_rows(&mut acc, json!({"data": [2, 3]}), Some("data"));
        assert_eq!(acc.unwrap(), json!({"data": [1, 2, 3]}));
    }

    #[test]
    fn months() {
        assert_eq!(
            months_between(day("2026-11-20"), day("2027-01-03")),
            vec![(2026, 11), (2026, 12), (2027, 1)]
        );
    }
}
