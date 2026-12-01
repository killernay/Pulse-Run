use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::{Activity, ActivityKind, ActivityLap, HrZone, PREFIX_END, Result, Store};

const COLUMNS: &str = "id, source, name, kind, sport_raw, start_local, start_utc, duration_s,
     distance_m, avg_hr, max_hr, avg_cadence, calories, training_load, aerobic_te,
     detail_fetched_at";

fn from_row(r: &Row<'_>) -> rusqlite::Result<Activity> {
    Ok(Activity {
        id: r.get(0)?,
        source: r.get(1)?,
        name: r.get(2)?,
        kind: r.get(3)?,
        sport_raw: r.get(4)?,
        start_local: r.get(5)?,
        start_utc: r.get(6)?,
        duration_s: r.get(7)?,
        distance_m: r.get(8)?,
        avg_hr: r.get(9)?,
        max_hr: r.get(10)?,
        avg_cadence: r.get(11)?,
        calories: r.get(12)?,
        training_load: r.get(13)?,
        aerobic_te: r.get(14)?,
        detail_fetched_at: r.get(15)?,
    })
}

fn stamp_detail(tx: &Transaction<'_>, activity_id: &str) -> Result<()> {
    tx.execute(
        "UPDATE activity SET detail_fetched_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1",
        params![activity_id],
    )?;
    Ok(())
}

impl Store {
    /// Inserts or overwrites an activity summary. A `None`
    /// `detail_fetched_at` keeps the stored stamp, so re-syncing summaries
    /// does not force a detail refetch.
    pub fn upsert_activity(&self, a: &Activity) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO activity (id, source, name, kind, sport_raw, start_local, start_utc,
                     duration_s, distance_m, avg_hr, max_hr, avg_cadence, calories,
                     training_load, aerobic_te, detail_fetched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT (id) DO UPDATE SET
                     source = excluded.source, name = excluded.name, kind = excluded.kind,
                     sport_raw = excluded.sport_raw, start_local = excluded.start_local,
                     start_utc = excluded.start_utc, duration_s = excluded.duration_s,
                     distance_m = excluded.distance_m, avg_hr = excluded.avg_hr,
                     max_hr = excluded.max_hr, avg_cadence = excluded.avg_cadence,
                     calories = excluded.calories, training_load = excluded.training_load,
                     aerobic_te = excluded.aerobic_te,
                     detail_fetched_at =
                         COALESCE(excluded.detail_fetched_at, activity.detail_fetched_at)",
            )?
            .execute(params![
                a.id,
                a.source,
                a.name,
                a.kind,
                a.sport_raw,
                a.start_local,
                a.start_utc,
                a.duration_s,
                a.distance_m,
                a.avg_hr,
                a.max_hr,
                a.avg_cadence,
                a.calories,
                a.training_load,
                a.aerobic_te,
                a.detail_fetched_at,
            ])?;
        Ok(())
    }

    pub fn activity(&self, id: &str) -> Result<Option<Activity>> {
        Ok(self
            .conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM activity WHERE id = ?1"))?
            .query_row(params![id], from_row)
            .optional()?)
    }

    /// Activities with `from_local <= start_local <= to_local`, oldest first.
    /// `to_local` is matched as a prefix, so a bare `YYYY-MM-DD` includes that
    /// whole day. `kinds = None` (or empty) returns every kind.
    pub fn activities_range(
        &self,
        from_local: &str,
        to_local: &str,
        kinds: Option<&[ActivityKind]>,
    ) -> Result<Vec<Activity>> {
        let to = format!("{to_local}{PREFIX_END}");
        let kinds_json = match kinds {
            Some(k) if !k.is_empty() => Some(serde_json::to_string(k)?),
            _ => None,
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM activity
             WHERE start_local >= ?1 AND start_local <= ?2
               AND (?3 IS NULL OR kind IN (SELECT value FROM json_each(?3)))
             ORDER BY start_local, id"
        ))?;
        let rows = stmt.query_map(params![from_local, to, kinds_json], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Activities started at/after `since` whose detail (laps, HR zones) has
    /// never been fetched or, when `refetch_since` is given, was fetched
    /// before that UTC timestamp. Oldest first.
    pub fn activities_missing_detail(
        &self,
        since: &str,
        refetch_since: Option<&str>,
    ) -> Result<Vec<Activity>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM activity
             WHERE start_local >= ?1
               AND (detail_fetched_at IS NULL OR detail_fetched_at < ?2)
             ORDER BY start_local, id"
        ))?;
        let rows = stmt.query_map(params![since, refetch_since], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Atomically replaces all laps of an activity and stamps
    /// `detail_fetched_at`. On error nothing changes.
    pub fn replace_laps(&self, activity_id: &str, laps: &[ActivityLap]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM activity_lap WHERE activity_id = ?1",
            params![activity_id],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO activity_lap (activity_id, idx, intensity, seconds, meters, avg_hr,
                     max_hr, cadence, stride_cm, gct_ms, vo_cm, vr_pct, balance_left, power_w)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for l in laps {
                stmt.execute(params![
                    activity_id,
                    l.idx,
                    l.intensity,
                    l.seconds,
                    l.meters,
                    l.avg_hr,
                    l.max_hr,
                    l.cadence,
                    l.stride_cm,
                    l.gct_ms,
                    l.vo_cm,
                    l.vr_pct,
                    l.balance_left,
                    l.power_w,
                ])?;
            }
        }
        stamp_detail(&tx, activity_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically replaces all HR-zone rows of an activity and stamps
    /// `detail_fetched_at`. On error nothing changes.
    pub fn replace_hr_zones(&self, activity_id: &str, zones: &[HrZone]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM activity_hr_zone WHERE activity_id = ?1",
            params![activity_id],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO activity_hr_zone (activity_id, zone, low_bpm, seconds)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for z in zones {
                stmt.execute(params![activity_id, z.zone, z.low_bpm, z.seconds])?;
            }
        }
        stamp_detail(&tx, activity_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Laps of an activity ordered by `idx`.
    pub fn laps_for(&self, activity_id: &str) -> Result<Vec<ActivityLap>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT idx, intensity, seconds, meters, avg_hr, max_hr, cadence, stride_cm, gct_ms,
                    vo_cm, vr_pct, balance_left, power_w
             FROM activity_lap WHERE activity_id = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map(params![activity_id], |r| {
            Ok(ActivityLap {
                idx: r.get(0)?,
                intensity: r.get(1)?,
                seconds: r.get(2)?,
                meters: r.get(3)?,
                avg_hr: r.get(4)?,
                max_hr: r.get(5)?,
                cadence: r.get(6)?,
                stride_cm: r.get(7)?,
                gct_ms: r.get(8)?,
                vo_cm: r.get(9)?,
                vr_pct: r.get(10)?,
                balance_left: r.get(11)?,
                power_w: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// HR zones of an activity ordered by zone number.
    pub fn hr_zones_for(&self, activity_id: &str) -> Result<Vec<HrZone>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT zone, low_bpm, seconds FROM activity_hr_zone
             WHERE activity_id = ?1 ORDER BY zone",
        )?;
        let rows = stmt.query_map(params![activity_id], |r| {
            Ok(HrZone {
                zone: r.get(0)?,
                low_bpm: r.get(1)?,
                seconds: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
