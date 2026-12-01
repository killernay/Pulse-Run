# sync

Garmin Connect → local store sync for Pulse Run. It turns raw Garmin JSON into `store` rows, runs incremental and backfill syncs, and pushes the training plan to the Garmin calendar. It does not depend on Tauri; the app crate (`src-tauri`) only schedules these calls.

## `map`: Garmin JSON → rows

The functions are pure and tolerant. A missing or malformed field becomes `None`, or produces no row; it never produces an error.

| Function | Garmin source | Rows |
|---|---|---|
| `daily_summary` | `usersummary/daily/{dn}`, or a Personal API `dailysummaries` row | `resting_hr` (bpm), `body_battery_high`, `stress_avg` (negative values mean "no data" and are skipped), `steps`. Nothing when `includesWellnessData` is false. |
| `hrv` | `hrv/{date}` → `hrvSummary`, or a Personal API `hrvSummaries[]` row | `hrv` = `lastNightAvg` (ms), keyed by the wake-up date |
| `training_readiness` | `trainingreadiness/{date}`, every recalculation of the day | `training_readiness` from the latest entry (by `timestampLocal`, as the watch shows it). `recovery_hours` = `recoveryTime` minutes ÷ 60, rounded to one decimal. |
| `sleep` | `dailySleepData/{dn}`, or a bare `dailySleepDTO` row | `SleepNight` keyed by `calendarDate − 1` (the evening it starts). Times are UTC `…Z`; the score is `sleepScores.overall.value`, `avg_hrv` is `avgOvernightHrv`. Stages come from `sleepLevels` (0 deep, 1 light, 2 rem, 3 awake). |
| `activity` | an activity-list row | `garmin:<activityId>`, kind from `activityType.typeKey` (`activity_kind`: cycling covers `*cycl*`, `*bik*`, `*ride*`, `*mtb*` and `bmx`; motor sports and multisport transitions such as `motorcycling_v2` and `swimToBikeTransition_v2` are `other`), `start_local` from `startTimeLocal`, `start_utc` from `startTimeGMT`, cadence in steps/min (running cadence only), `activityTrainingLoad`, `aerobicTrainingEffect` |
| `laps` | `activity/{id}/splits` → `lapDTOs` | idx = `lapIndex`, plus `intensityType`, cadence, `strideLength` (cm), `groundContactTime` (ms), `verticalOscillation` (cm), `verticalRatio` (%), `groundContactBalanceLeft` (%), `averagePower` (W) |
| `hr_zones` | `activity/{id}/hrTimeInZones` | zone, `zoneLowBoundary`, `secsInZone`, sorted by zone |

The fixtures in `tests/fixtures` have the shapes recorded from a live read-only run on 2026-11-26. Every value in them is synthetic.

## `SyncEngine`

```rust
let counts = SyncEngine::new(today).run(&client, &store_mutex, Mode::Incremental).await?;
```

| | Incremental | Backfill (first sync) |
|---|---|---|
| Daily data (summary, HRV, sleep, readiness) | last 3 days | last 60 days |
| Activities | 20 most recent | last 120 days, paged |
| Laps and HR zones | every Garmin activity from the last 120 days that has no detail yet | same |

- **Personal API key.** When the tokens hold a key, daily summaries, HRV and sleep come from the Personal API. If a call fails and a sign-in is available, that series falls back to the sign-in endpoints. Training readiness, activities, laps and zones always need a sign-in.
- **Errors that stop the run.** A dead session, rate limiting (429), a block (403), a network failure, or a store error stops the run with an error.
- **Errors that don't.** Any other failed request goes into `SyncCounts::skipped` and the run continues. An activity whose detail answers 404 is stamped with empty detail, so it isn't requested again.
- **Sleep.** Garmin's answer for a night overwrites the stored row (`keep_longer = false`), because Garmin re-scores nights.
- **Sync log.** Every run, whether it succeeds or not, appends a `sync_log` row with source `garmin`. The row holds the counts JSON, including `mode`. Rows written before an error stay in the store.
- **Store locking.** The store `Mutex` is locked only for each batch of writes, never across a request.

## `push_plan`

`push_plan(&client, &store_mutex)` loads the stored plan and lists every Garmin workout and the calendar months the plan covers. It runs `pulse_core::plan::plan_sync_diff` and carries out the actions in this order:

1. Replace (delete, then upload) and upload. A 404 on delete is ignored.
2. Unschedule.
3. Schedule.

Only calendar entries with `itemType: "workout"` count. Completed activities are never unscheduled. Each template's Garmin id and uploaded description are saved as soon as they are known. The function returns `PushCounts {uploaded, replaced, reused, scheduled, unscheduled, already_scheduled}`. It needs a sign-in, because the Personal API is read-only.

## Tests

```sh
cargo test -p sync          # mapping (fixtures) + engine/plan push against a wiremock fake Garmin
cargo clippy -p sync --all-targets -- -D warnings
PULSE_LIVE=1 cargo test -p sync --test live -- --ignored --nocapture
```

The live test is read-only. It loads `.secrets/garmin_tokens.json`, or the path in `PULSE_GARMIN_TOKENS`, and runs one incremental sync into a temporary store. It prints row counts per table and no values. Refreshed tokens are written only to `.secrets/garmin_tokens.json`. Set `PULSE_LIVE_DB=<path>` to keep the database.
