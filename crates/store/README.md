# store

Local SQLite storage for Pulse Run. It uses `rusqlite` with the bundled SQLite, so the system SQLite is never used.

```rust
let store = store::Store::open(app_data_dir.join("pulse-run.sqlite"))?;
```

`Store::open` turns on WAL, `synchronous=NORMAL`, a 5 s busy timeout and foreign keys. It then applies pending migrations from `migrations/` and records each one in `schema_migrations(version, applied_at)`. Opening an existing database again changes nothing. If the database has a version newer than this build supports, open fails with `Error::SchemaTooNew`. `Store::open_in_memory()` is meant for tests.

`Store` wraps one connection. It is `Send` but not `Sync`, so share it behind a `Mutex`.

## Conventions

- Days are stored as `YYYY-MM-DD` and timestamps as ISO-8601 text, so sorting the text also sorts by time.
- Range queries include both ends. When the upper bound is a timestamp (`activities_range`, `ecg_range`), it matches as a prefix, so a bare date includes the whole day.
- Columns ending in `*_json` are exposed as `serde_json::Value`. Settings are read and written as any serde type.
- `ActivityKind` and `PlanKind` are enums. The database stores them as lowercase text and enforces the allowed values with `CHECK` constraints.

## Schema (v5)

| Table | Key | Columns |
|---|---|---|
| `metric_daily` | `(source, metric, day)` | `value REAL`, `unit`. Examples: garmin `resting_hr`, `training_readiness`, `recovery_hours`, `body_battery_high`, `stress_avg`, `hrv`, `steps`, `vo2max`; apple `hrv`, `resting_hr`, `afib_burden` |
| `activity` | `id` (`garmin:<id>` / `apple:<id>`) | `source`, `name`, `kind` (running\|walking\|hiking\|strength\|cardio\|cycling\|other), `sport_raw`, `start_local`, `start_utc`, `duration_s`, `distance_m`, `avg_hr`, `max_hr`, `avg_cadence`, `calories`, `training_load`, `aerobic_te`, `detail_fetched_at` |
| `activity_lap` | `(activity_id, idx)` | `intensity`, `seconds`, `meters`, `avg_hr`, `max_hr`, `cadence`, `stride_cm`, `gct_ms`, `vo_cm`, `vr_pct`, `balance_left`, `power_w` |
| `activity_hr_zone` | `(activity_id, zone)` | `low_bpm`, `seconds` |
| `sleep_night` | `(source, night)` | `night` = the evening the night starts; `start_utc`, `end_utc`, `total_s`, `deep_s`, `light_s`, `rem_s`, `awake_s`, `score`, `avg_hr`, `avg_hrv` |
| `sleep_stage` | indexed `(source, night, start_utc)` | `stage`, `start_utc`, `end_utc` |
| `ecg` | `recorded_local` | `classification`, `avg_hr`, `source`, `device` |
| `ecg_waveform` (v5) | `recorded_local` → `ecg(recorded_local)` | `lead`, `sample_rate_hz`, `unit`, `samples` (BLOB: little-endian `f32`, in `unit`). Deleted with its `ecg` row |
| `lab_result` | `(test_key, collected_on)` | `name`, `value`, `unit`, `ref_low`, `ref_high`, `source`, `ord` |
| `lab_panel` | `collected_on` | `source`, `notes_json` |
| `workout_template` | `key` | `name`, `description`, `steps_json`, `garmin_workout_id`, `garmin_description`, `sport` (run\|ride) |
| `plan_day` | `day` | `kind` (rest\|walk\|strength\|run\|long\|test\|ride\|long_ride\|ride_test), `title`, `detail`, `workout_key` → `workout_template(key)` |
| `settings` | `key` | `value_json` |
| `sync_log` | `id` | `at`, `source`, `ok`, `message`, `counts_json` |
| `ai_thread` (v4) | `id` | `title` (first question, shortened), `created_at`, `updated_at` |
| `ai_message` (v4) | `id`, indexed `(thread_id, id)` | `thread_id` → `ai_thread(id)`, `kind` (user\|answer\|proposal), `body_json`, `created_at` |
| `ai_review` (v4) | `id`, indexed `day` | `day`, `provider`, `model`, `share_conditions`, `lang`, `review_json`, `created_at`. Migration v4 moved the old `ai_weekly_review` setting here |

Indexes:

- `activity(start_local)`
- `activity(kind)`
- `metric_daily(metric, day)`
- `sleep_stage(source, night, start_utc)`
- `sync_log(source, at)`

Laps and HR zones are deleted automatically when their activity is deleted, an ECG waveform when its `ecg` row is deleted, and AI messages when their thread is deleted (`ON DELETE CASCADE`).

## API

| Area | Methods |
|---|---|
| Metrics | `upsert_metric`, `upsert_metrics` (one transaction), `metrics_range(metric, source?, from, to)` |
| Activities | `upsert_activity`, `activity`, `activities_range(from_local, to_local, kinds?)`, `activities_missing_detail(since, refetch_since?)` |
| Activity detail | `replace_laps`, `replace_hr_zones`, `laps_for`, `hr_zones_for` |
| Sleep | `upsert_sleep_night(night, keep_longer) -> bool`, `replace_sleep_stages`, `sleep_stages_for`, `latest_sleep(on_or_before)`, `sleep_nights_range` |
| ECG | `upsert_ecg`, `ecg(recorded_local)`, `latest_ecg`, `ecg_range`, `upsert_ecg_recording(ecg, waveform?)` (one transaction; `None` keeps a stored waveform), `upsert_ecg_waveform`, `ecg_waveform(recorded_local)`, `ecg_list(limit)` (newest first, with `has_waveform`) |
| Labs | `upsert_lab_result`, `upsert_lab_panel`, `lab_results_all`, `lab_panels_all` |
| Workouts | `upsert_workout_template`, `set_garmin_workout`, `workout_template`, `workout_templates`, `delete_workout_template` |
| Plan | `upsert_plan_day`, `plan_day`, `plan_range`, `delete_plan_day`, `replace_plan` (one transaction) |
| Settings | `setting::<T>`, `set_setting`, `delete_setting` |
| AI coach history | `append_ai_messages(thread_id?, title, items) -> Option<AiTurn>` (one transaction; a new thread when `thread_id` is `None`), `ai_threads`, `ai_thread`, `ai_messages`, `ai_message`, `set_ai_message_body`, `delete_ai_thread`, `insert_ai_review`, `ai_reviews`, `latest_ai_review(day, provider, model, share, lang)`, `clear_ai_history` |
| Sync log | `append_sync_log -> id`, `last_sync(source, ok_only)` |

How specific methods behave:

- **Upserts overwrite every column of the row.** The exception is `upsert_activity`: if the incoming `detail_fetched_at` is `None`, the stored stamp is kept.
- **Replacing laps or HR zones** (`replace_laps`, `replace_hr_zones`):
  - Runs in one transaction, so if anything fails, nothing changes.
  - Sets `detail_fetched_at` to the current UTC time.
- **`activities_missing_detail(since, refetch_since)`** returns activities with `start_local >= since` that have no detail yet. If `refetch_since` is given, it also returns activities whose detail was fetched before that time.
- **`upsert_sleep_night` with `keep_longer = true`** does not replace a stored night that has a longer `total_s`. This stops partial pushes from overwriting a complete night. The return value says whether the row was written.
- **`latest_sleep`** returns the newest night on or before the given date. If several sources recorded that night, it returns the longest one.
- **`replace_plan`** deletes every plan day, then inserts the new ones in the same transaction. If any day points to an unknown `workout_key`, the old plan stays in place.
