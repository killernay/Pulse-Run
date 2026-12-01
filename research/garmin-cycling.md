# Garmin cycling data and cycling workouts in Pulse Run

Ticket: [#5](https://github.com/killernay/Pulse-Run/issues/5) (map [#1](https://github.com/killernay/Pulse-Run/issues/1)).
Code references are to `main` at
[`177ed50`](https://github.com/killernay/Pulse-Run/tree/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf).
No live Garmin API call was made for this note. Every claim below is either **verified** (read
in source code, a captured Garmin JSON, or a Garmin manual) or marked **[inferred]** /
**[unverified]**.

## Question

Using the Garmin Connect endpoints Pulse Run already calls (`crates/garmin`):

1. Which fields does Garmin return for cycling activities (HR, power, cadence, speed, laps, time in
   HR zones), and does Pulse Run's mapping keep or drop them?
2. Does `workout-service` accept a cycling workout (`sportType` cycling) with an HR target built the
   same way as the running workouts, and can it be put on the calendar with the same endpoint?
3. What do Edge bike computers do differently from watches with scheduled workouts?

## Short answer

1. **Garmin returns the cycling data; Pulse Run keeps the HR data and drops the rest.** The three
   calls the sync makes (activity list, `/splits`, `/hrTimeInZones`) use the same JSON shape for every
   sport, so a ride's avg/max HR, duration, distance, calories, training load, laps (HR, power) and
   seconds per HR zone are already stored, and the ride is classified as `cycling`. What is lost:
   bike cadence (the mapping reads only the *running* cadence keys, so cadence is `None` for rides),
   whole-activity avg/max/normalized power, and average/max speed. None of them matter for an HR cap.
   Pulse Run has no cycling fixture, and three cycling type keys (`bmx`, `enduro_mtb`, `e_enduro_mtb`)
   fall to `other`.
2. **Yes, with a one-field change** [the live upload is unverified]. Cycling is `sportTypeId: 2`,
   `sportTypeKey: "cycling"`. The step format, the HR target (`workoutTargetTypeId: 4`,
   `heart.rate.zone`, with `targetValueOne`/`targetValueTwo` as a bpm range) and the end conditions
   are not tied to a sport. python-garminconnect ships `CyclingWorkout` and `upload_cycling_workout`
   on the same `POST /workout-service/workout`. Scheduling is
   `POST /workout-service/schedule/{workoutId}` with `{"date": ...}`. That call does not name a sport,
   so it is the same for cycling. Pulse Run hard-codes `running()` in `plan.rs`, so cycling only needs
   the `sportType` in the payload to vary by sport. Also, the constant tables in `garmin::workout`
   are out of date for every ID other than running and cycling (details in 2.4).
3. **The calendar path is the same; the sensor and the device you train on differ.** An Edge shows
   the workouts Garmin Connect sends it in its training calendar, and it beeps and shows a message
   when HR goes above or below a step's HR target. Each sync of scheduled workouts *overwrites* the
   Edge's calendar. An Edge has no HR sensor of its own: it needs a chest strap or a watch
   broadcasting wrist HR. A watch shows a cycling workout only after you pick a bike activity. Using a
   bpm range instead of a zone number avoids differences in per-sport/per-device zone settings.
   Whether an Edge also receives *running* workouts is undocumented [unverified].

## 1. Cycling activity data vs Pulse Run's mapping

### 1.1 What Pulse Run calls

The sync engine makes only three per-activity calls
([`engine.rs` 350–411](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/src/engine.rs#L350-L411)):

| Call | Client method | Mapper |
|---|---|---|
| `GET /activitylist-service/activities/search/activities` | `activities` / `activities_by_date` ([endpoints.rs 165–199](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/endpoints.rs#L165-L199)) | `map::activity` ([map.rs 273–300](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/src/map.rs#L273-L300)) |
| `GET /activity-service/activity/{id}/splits` | `activity_splits` ([207–209](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/endpoints.rs#L207-L209)) | `map::laps` ([303–328](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/src/map.rs#L303-L328)) |
| `GET /activity-service/activity/{id}/hrTimeInZones` | `activity_hr_zones` ([212–214](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/endpoints.rs#L212-L214)) | `map::hr_zones` ([331–347](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/src/map.rs#L331-L347)) |

`Client::activity` (`/activity-service/activity/{id}`, holding `summaryDTO`) exists
([202–204](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/endpoints.rs#L202-L204)),
but nothing calls it (verified: no `client.activity(` call in `crates/` or `src-tauri/`). The same
paths are used by python-garminconnect `get_activity_splits` / `get_activity_hr_in_timezones` /
`get_activity`
([api/activities.py 534–590](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/api/activities.py#L534-L590)).

### 1.2 Fields Garmin returns for a ride

The activity list row has the same keys for every sport. Sport-specific keys are simply `null`.
Verified from a captured `activitylist-service` row in garmin-connect-export
([`json/activitylist-service.json`](https://github.com/pe-st/garmin-connect-export/blob/7bb17ab2d99a6c0942f00071983ab4742d17cc2c/json/activitylist-service.json)),
which contains `averageBikingCadenceInRevPerMinute`, `maxBikingCadenceInRevPerMinute`, `avgPower`,
`maxPower`, `normPower`, `max20MinPower`, `averageSpeed`, `maxSpeed`, `averageHR`, `maxHR`,
`averageRunningCadenceInStepsPerMinute` and more. python-garminconnect's typed model of the same
row also lists `avgPower`/`maxPower`/`normPower`/`averageSpeed`
([typed.py 396–452](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/typed.py#L396-L452)).
Several other tools read the ride cadence from `averageBikingCadenceInRevPerMinute`, for example
[GarminDB](https://github.com/tcgoetz/GarminDB/blob/master/garmindb/garmin_json_data.py) and
[garmin-connect-export `gcexport.py`](https://github.com/pe-st/garmin-connect-export/blob/7bb17ab2d99a6c0942f00071983ab4742d17cc2c/gcexport.py).

Laps (`/splits` → `lapDTOs`) of a real **cycling** activity, captured in ConnectStats' test samples
([`activitylaps_4018408912.json`](https://github.com/roznet/connectstats/blob/a565e0b44c9542a33e28fc1e8bac78e85ac53abd/ConnectStatsTests/samples/activity_modern_json/activitylaps_4018408912.json),
whose companion
[`activity_4018408912.json`](https://github.com/roznet/connectstats/blob/a565e0b44c9542a33e28fc1e8bac78e85ac53abd/ConnectStatsTests/samples/activity_modern_json/activity_4018408912.json)
has `activityTypeDTO.typeKey = "cycling"`), have these keys: `averageHR`, `maxHR`,
`averageBikeCadence`, `maxBikeCadence`, `averagePower`, `maxPower`, `minPower`, `normalizedPower`,
`averageSpeed`, `maxSpeed`, `averageMovingSpeed`, `distance`, `duration`, `movingDuration`,
`elevationGain/Loss`, `totalWork`, `left/rightTorqueEffectiveness`, `left/rightPedalSmoothness`, …
The `summaryDTO` of `/activity-service/activity/{id}` in that capture has `averageBikeCadence`,
`averagePower`, `normalizedPower`, `maxPowerTwentyMinutes`, `intensityFactor`,
`functionalThresholdPower`, … Caveat: that capture is from **2019** (file history). Newer captures
may add keys [unverified], but the 2026 python model in the previous paragraph still uses the same
list-row power keys.

`/hrTimeInZones` is a sport-independent list of `{zoneNumber, secsInZone, zoneLowBoundary}`
(captured example:
[`activity_2541953812_zones.json`](https://github.com/pe-st/garmin-connect-export/blob/7bb17ab2d99a6c0942f00071983ab4742d17cc2c/json/activity_2541953812_zones.json);
Pulse Run fixture `crates/sync/tests/fixtures/hr_zones.json` has the same shape). Garmin watches
allow **separate HR zones per sport profile** (running, cycling, swimming)
([Forerunner 570 manual, "Setting Your Heart Rate Zones", p. 94](https://www8.garmin.com/manuals/webhelp/GUID-25E3235D-44D2-4384-A591-DD1D71BEBCB1/EN-US/Forerunner_570_OM_EN-US.pdf)).
A ride's `zoneLowBoundary` values can therefore differ from a run's [inferred: that the endpoint
reports the zones of the sport profile that recorded the activity]. Pulse Run stores `low_bpm` per
activity, so that information is kept.

### 1.3 Keep or drop (per field)

| Data | Garmin key (ride) | Pulse Run | Where |
|---|---|---|---|
| Avg / max HR | `averageHR`, `maxHR` (row and laps) | **kept** | `map::activity`, `map::laps` |
| Duration, distance, calories, training load, aerobic TE | `duration`, `distance`, `calories`, `activityTrainingLoad`, `aerobicTrainingEffect` | **kept** | `map::activity` |
| Seconds per HR zone + zone floor | `/hrTimeInZones` | **kept** | `map::hr_zones` |
| Lap HR, duration, distance, intensity | `lapDTOs[]` | **kept** | `map::laps` |
| Lap average power | `averagePower` | **kept** (`power_w`) | `map::laps` L325 |
| Activity cadence | `averageBikingCadenceInRevPerMinute` | **dropped**: only `averageRunningCadenceInStepsPerMinute` is read | `map::activity` L294 |
| Lap cadence | `averageBikeCadence` | **dropped**: only `averageRunCadence` is read | `map::laps` L319 |
| Activity avg / max / normalized power | `avgPower`, `maxPower`, `normPower` | **dropped**: no field in `store::Activity` | [`types.rs` 79–99](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/store/src/types.rs#L79-L99) |
| Lap normalized / max power | `normalizedPower`, `maxPower` | **dropped** | `map::laps` |
| Avg / max speed | `averageSpeed`, `maxSpeed` (row and laps) | **dropped**, but `distance/duration` can be derived | — |
| Elevation, torque/pedal metrics, FTP, IF | various | **dropped** | — |
| `hrTimeInZone_1..5` on the list row | row | not read (the `/hrTimeInZones` call covers it) | — |

The running-dynamics lap columns (`stride_cm`, `gct_ms`, `vo_cm`, `vr_pct`, `balance_left`) are
simply `None` for rides.

### 1.4 Classification and fixtures

`map::activity_kind`
([map.rs 236–264](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/src/map.rs#L236-L264))
matches substrings `cycl`/`bik`/`ride`. I ran that logic against Garmin's activity-type list
(snapshot in
[garmin-connect-export `json/activityTypes.json`](https://github.com/pe-st/garmin-connect-export/blob/7bb17ab2d99a6c0942f00071983ab4742d17cc2c/json/activityTypes.json)):

- Correctly `Cycling`: `cycling`, `road_biking`, `mountain_biking`, `gravel_cycling`,
  `indoor_cycling`, `virtual_ride`, `cyclocross`, `downhill_biking`, `track_cycling`,
  `recumbent_cycling`, `e_bike_fitness`, `e_bike_mountain`, `hand_cycling`, `indoor_hand_cycling`.
- Cycling subtypes (parent type 2) that fall to `Other`: `bmx`, `enduro_mtb`, `e_enduro_mtb`.
- Non-cycling keys classified `Cycling`: `motorcycling_v2`, `swimToBikeTransition_v2`.
- Every list row also has `activityType.parentTypeId` (cycling = 2 in that list), which would
  classify more reliably than substrings [inferred].

`crates/sync/tests/fixtures/` has **no cycling activity, splits or zones fixture**. The only list
fixture rows are `running` and `strength_training`
([`activities.json`](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/tests/fixtures/activities.json)).
The ConnectStats ride captures above would be a suitable source for a synthetic fixture.

Out of scope, but relevant for later tickets: several downstream analyses filter on
`activity_type == "running"` (`crates/core/src/exercise.rs` 635/690/722, `crates/ai/src/context.rs`
390), so stored rides will not show up there yet.

## 2. Cycling workouts and the calendar

### 2.1 What Pulse Run uploads today

`WorkoutDef::payload`
([plan.rs 224–236](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/core/src/plan.rs#L224-L236))
writes `"sportType": running()` (`{"sportTypeId": 1, "sportTypeKey": "running", "displayOrder": 1}`,
[L117–119](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/core/src/plan.rs#L117-L119))
at both workout and segment level. Steps
([`build_steps`, L121–165](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/core/src/plan.rs#L121-L165))
use the time end condition (`conditionTypeId 2`) and the iterations end condition (`7`). An HR step
has target `workoutTargetTypeId 4` / `heart.rate.zone` with `targetValueOne`/`targetValueTwo` = the
bpm range. The push flow (`plan_push.rs`) uploads with `POST /workout-service/workout` and
schedules with `POST /workout-service/schedule/{workoutId}` body `{"date": "YYYY-MM-DD"}`
([endpoints.rs 234–271](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/endpoints.rs#L234-L271)).

### 2.2 Cycling is accepted with the same shape (verified in public client code; live call unverified)

- Sport type: `CYCLING = 2`, `sportTypeKey: "cycling"`. python-garminconnect says its IDs come
  "from /workout-service/workout/types"
  ([workout.py 36–50](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/workout.py#L36-L50)),
  pins them in a regression test
  ([tests/test_workout_constants.py](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/tests/test_workout_constants.py)),
  and defines `CyclingWorkout`
  ([workout.py 229–238](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/workout.py#L229-L238)).
  `upload_cycling_workout` posts `to_dict()` to the same `/workout-service/workout` as running
  ([api/workouts.py 103–121, 190–226](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/api/workouts.py#L103-L226)).
  The library's sample cycling workout uses `{"sportTypeId": 2, "sportTypeKey": "cycling", "displayOrder": 2}`
  ([test_data/sample_cycling_workout.py](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/test_data/sample_cycling_workout.py)).
  Pulse Run's `garmin::workout::sport_type(2)` yields exactly that
  ([workout.rs 131–144](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/workout.rs#L131-L144)).
- HR target: the target types are shared by all sports. `CustomHeartRateTarget` (a bpm range) sends
  `workoutTargetTypeId 4`, `heart.rate.zone`, `targetValueOne`/`targetValueTwo`, which is
  byte-for-byte the shape `plan.rs` builds
  ([workout.py 382–395](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/workout.py#L382-L395);
  test
  [test_workout_targets.py 80–105](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/tests/test_workout_targets.py#L80-L105)).
  The step builders take no sport argument. One difference: the python helper sets the target's
  `displayOrder` to 1, while `plan.rs` sends 4. The running uploads work with 4 today, so this field is
  not decisive [inferred].
- On the device side, an Edge workout step can have "Heart Rate Zone" as its target, either a zone
  or a custom range. The device "beeps and displays a message" each time HR goes above or below it
  ([Edge 1050 manual, "Creating a Workout", p. 12](https://www8.garmin.com/manuals/webhelp/GUID-08ACA9FC-DEE6-4C8D-8A95-F62181C512E9/EN-AU/Edge_1050_OM_EN-US.pdf)).
  So HR-range targets are a supported concept for cycling workouts.
- **Not verified:** an actual `POST` of a cycling workout with an HR range to Garmin. Under this
  ticket's rules no account was used. The first real push should be checked by reading the workout
  back (`GET /workout-service/workout/{id}`) and confirming that `sportType.sportTypeKey == "cycling"`
  and the targets survived.

### 2.3 Scheduling is sport-agnostic (verified in code)

`schedule_workout(workout_id, date)` takes no sport in either Pulse Run (endpoints.rs 261–264) or
python-garminconnect
([api/workouts.py 388–401](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/api/workouts.py#L388-L401)).
The sport belongs to the workout template. The calendar month view returns a `sportTypeKey` per
item (Pulse Run fixture
[`calendar_month.json`](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/sync/tests/fixtures/calendar_month.json)).

What would have to change in Pulse Run for cycling (design notes, not done here):

- `plan.rs` `running()` → a sport chosen per workout or per plan.
- `plan_sync_diff` matches existing Garmin workouts by **name/description only**
  (`GarminWorkout`/`CalendarItem`, [plan.rs 526–544](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/core/src/plan.rs#L526-L544)
  ignore `sportTypeKey`). A running and a cycling template with the same name would be treated as
  the same workout. Either put the sport in the name or description, or compare `sportTypeKey`.

### 2.4 Side finding: stale ID tables in `garmin::workout`

`crates/garmin/src/workout.rs`
([L10–51](https://github.com/killernay/Pulse-Run/blob/177ed50af8c1e73cc2f222a6986cd1e3f23deeaf/crates/garmin/src/workout.rs#L10-L51))
says it ports python's `workout.py`, but its tables match an older python release. Upstream has
since corrected them against `/workout-service/workout/types`
([issue #333](https://github.com/cyberjunky/python-garminconnect/issues/333), closed 2026-04-02;
[issue #370](https://github.com/cyberjunky/python-garminconnect/issues/370), closed 2026-06-15):

| Constant | Pulse Run | Upstream (2026-11-28) |
|---|---|---|
| sport 3 / 4 / 5 / 7 / 8 | swimming / walking / multi_sport / hiking / other | other / swimming / strength_training / yoga / pilates (multi_sport = 10) |
| condition 1 / 3 / 5 / 6 | distance / heart_rate / cadence / power | lap.button / distance / power / heart_rate |
| target 6 | open | pace.zone |

Upstream also says Garmin has **no walking or hiking workout sport type**. Uploads with those IDs
are stored without a sport type, so the typed helpers now raise an error
([CHANGELOG 0.3.19](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/CHANGELOG.md),
[api/workouts.py 16–20, 250–285](https://github.com/cyberjunky/python-garminconnect/blob/6f8cd338a4927189a602da970c51dc71ce1f6995/garminconnect/api/workouts.py#L250-L285)).
Impact today: none for the running plan. `plan.rs` builds its own JSON, and the IDs it uses
(sport 1, conditions 2 and 7, targets 1 and 4) agree in both tables. `garmin::workout` is used only
by `crates/garmin/tests/fake_garmin.rs`. Cycling (2) is also the same in both. The tables matter
if v0.2 builds a walking/hiking/swimming workout through that module, or uses its `condition`
constants.

## 3. Edge bike computers vs watches

Verified from Garmin manuals:

- **Same calendar path.** On an Edge, "All scheduled workouts sent to the device appear in the
  training calendar", and you can view or start them from there
  ([Edge 1050 manual, "Training Plans"/"Viewing the Training Calendar", p. 11](https://www8.garmin.com/manuals/webhelp/GUID-08ACA9FC-DEE6-4C8D-8A95-F62181C512E9/EN-AU/Edge_1050_OM_EN-US.pdf)).
  Starting one ends with "Select **Ride**" (p. 13–14).
- **Overwrite and persistence.** "When you send scheduled workouts from Garmin Connect, they
  overwrite the existing training calendar", and "the scheduled workout stays on your device whether
  you complete it or skip it"
  ([Edge 130 Plus, "About the Training Calendar"](https://www8.garmin.com/manuals/webhelp/GUID-0E629F64-4ADF-459F-8A85-1E28685E4ED4/EN-US/GUID-F5EB9C7C-A74E-4A26-BFB5-1E6DA4399067.html)).
  The current Edge 1050 manual does not repeat the overwrite sentence. Whether that is still true on
  current units is [unverified].
- **HR needs an external sensor.** The Edge "Heart Rate" data field requires the device to be
  "connected to a compatible heart rate monitor or another device that has wrist-based heart rate".
  The manual lists external straps (HRM 200/600, HRM-Dual, HRM-Fit, HRM-Pro) as the HR source
  ([Edge 1050 manual, Appendix data fields p. 94–95; Connected Features p. 59](https://www8.garmin.com/manuals/webhelp/GUID-08ACA9FC-DEE6-4C8D-8A95-F62181C512E9/EN-AU/Edge_1050_OM_EN-US.pdf)).
  With no sensor paired, an HR-capped workout on an Edge has no HR to alert on. Whether a chest
  strap is the better HR source than wrist HR for an AF rider is outside this ticket [not assessed].
- **Alerts.** On an Edge, an HR-zone/custom-range step target beeps and shows a message whenever HR
  leaves the range (p. 12). That is the behaviour the HR cap needs.
- **Zones.** Edge zones are set on the device (BPM, %Max, %HRR or %LTHR; p. 60). Watches can keep
  separate zones per sport profile (Forerunner 570 manual p. 94). Pulse Run sends a **custom bpm
  range** (`targetValueOne/Two`), not a zone number, so the cap does not depend on which zones a
  device or sport profile holds [inferred from the target semantics in 2.2].
- **Watches filter by activity.** On a watch you pick an activity first, then the workout. "Only
  workouts that are compatible with the selected activity appear in the list"
  ([Forerunner 570 manual, "Starting a Workout", p. 10–11](https://www8.garmin.com/manuals/webhelp/GUID-25E3235D-44D2-4384-A591-DD1D71BEBCB1/EN-US/Forerunner_570_OM_EN-US.pdf)).
  A cycling workout therefore appears only under a bike activity, and only on a watch that has one.
- **Running workouts on an Edge: [unverified].** No Garmin page I could read says whether an Edge
  receives or hides running-type scheduled workouts. Garmin's support FAQ
  ([How to Send Workouts to a Garmin Device](https://support.garmin.com/en-US/?faq=Oyqt6jUjOF8L1Rnuc9Sms8))
  could not be fetched (Cloudflare). Third-party services that push to Edge only push cycling
  workouts (e.g.
  [TrainerRoad](https://support.trainerroad.com/hc/trainerroad-support/articles/360028351772-pushing-an-outside-workout-to-garmin):
  "Planned swim and run workouts cannot be pushed to Garmin"). That is a product choice of theirs,
  not evidence about the Edge. Practical rule: rides should be scheduled as `cycling` workouts.

## Verified vs inferred summary

| Claim | Status |
|---|---|
| Pulse Run calls list/splits/hrTimeInZones only; mapping keeps HR, drops bike cadence/power/speed | verified (code) |
| Ride list rows and laps carry bike cadence, power, NP, speed keys | verified (captured Garmin JSON; lap/summary capture is from 2019) |
| `bmx`/`enduro_mtb`/`e_enduro_mtb` → Other; `motorcycling_v2` → Cycling | verified (ran the matcher against a Garmin type-list snapshot) |
| Cycling = sportTypeId 2 / `cycling`; HR range target shape is sport-agnostic | verified (python-garminconnect source + tests) |
| Garmin accepts and stores a cycling workout with an HR range | **unverified** (no live call) |
| Schedule endpoint is the same for cycling | verified (code: it takes only workoutId + date) |
| Edge: calendar sync, HR alerts, external HR sensor, overwrite on send | verified (Garmin manuals; overwrite sentence from Edge 130 Plus) |
| Edge behaviour with running-type workouts | **unverified** |
| zoneLowBoundary reflects the recording sport profile's zones | inferred |
