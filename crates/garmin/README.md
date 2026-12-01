# garmin

Garmin Connect sign-in and API client for Pulse Run.

The sign-in flow is a Rust port of the auth engine in
[python-garminconnect](https://github.com/cyberjunky/python-garminconnect) 0.3.2 (MIT, see
`NOTICE` at the repo root): same URLs, headers, parameters, JSON shapes, strategy order and
error classification. The Personal API key paths follow the MIT-licensed
[gconnect](https://github.com/danihrndzld/gconnect) documentation.

Garmin's sign-in API is private and can change without notice. Use it for your own data and
keep request rates low.

## Quick start

```rust
use garmin::{Auth, Client, LoginOutcome, Tokens};

let auth = Auth::new();
let tokens = match auth.login(&email, &password).await? {
    LoginOutcome::Done(tokens) => tokens,
    LoginOutcome::MfaRequired(challenge) => {
        // Ask the user for the code Garmin sent (challenge.method() is "email", "sms", …).
        let code = ask_user_for_code(challenge.method());
        auth.complete_mfa(challenge, &code).await?
    }
};
tokens.save("garmin_tokens.json")?; // mode 0600

let path = std::path::PathBuf::from("garmin_tokens.json");
let client = Client::new(tokens, move |t| { let _ = t.save(&path); });
let name = client.display_name().await?;
let today = chrono::Local::now().date_naive();
let summary = client.daily_stats(&name, today).await?;
```

Sign in once and keep the tokens. Never call `login` in a loop or retry it automatically:
Garmin locks an account's sign-in (in the official app too) after a few attempts.

## Sign-in flows

`Auth::login` tries these strategies in order. Bad credentials and an MFA prompt stop the
chain at once; a 429, a Cloudflare page, a non-JSON answer or a network error moves on to the
next strategy.

| # | Flow | Requests | Fingerprints |
|---|------|----------|--------------|
| 1 | **Mobile (iOS app)** | `POST sso.garmin.com/mobile/api/login?clientId=GCM_IOS_DARK&locale=en-US&service=https://mobile.integration.garmin.com/gcm/ios` with JSON `{username, password, rememberMe, captchaToken}` | Safari iOS, Safari, Chrome (`impersonate`), then plain |
| 2 | **SSO embed widget** | `GET /sso/embed` → `GET /sso/signin` (CSRF) → 3–8 s pause → `POST /sso/signin` form; the page `<title>` decides (`Success`, `…MFA…`, `Invalid/Locked…`) and the ticket is read from `embed?ticket=…` | Chrome (`impersonate`), else plain |
| 3 | **Portal (web)** | `GET /portal/sso/en-US/sign-in` → 10–20 s pause → `POST /portal/api/login?clientId=GarminConnect&service=https://connect.garmin.com/app` | Safari, Safari iOS, Chrome, Edge (`impersonate`), then plain |

The JSON flows answer `responseStatus.type`: `SUCCESSFUL` (+ `serviceTicketId`),
`MFA_REQUIRED` (+ `customerMfaInfo.mfaLastMethodUsed`) or `INVALID_USERNAME_PASSWORD`.

Every successful sign-in yields a CAS service ticket, which is exchanged for tokens:

1. **DI OAuth2** — `POST https://diauth.garmin.com/di-oauth2-service/oauth/token`, form
   `client_id, service_ticket, grant_type=https://connectapi.garmin.com/di-oauth2-service/oauth/grant/service_ticket, service_url`,
   `Authorization: Basic base64("<client_id>:")` and the Android app headers. The client ids
   `GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2`, `…_2024Q4`, `…_ANDROID_DI`, `…_IOS_DI` are tried in
   turn. `service_url` must be the one the login used.
2. **JWT_WEB fallback** — if every DI exchange fails, `GET <service_url>?ticket=…` and keep the
   `JWT_WEB` cookie. Data calls then use cookie headers (`NK: NT`, `DI-Backend`, …). Such a
   login cannot be refreshed; when it expires the user signs in again.

Login errors: `BadCredentials`, `RateLimited { retry_after }` (every strategy got 429),
`Network` (every strategy failed to connect), otherwise `Blocked`. A login that succeeded but
whose ticket could not be exchanged stops the chain with `Blocked` (or `RateLimited` when the
token host answered 429) instead of signing in again.

Differences from Python, all deliberate:
* Without impersonation the widget flow still runs over plain HTTPS (Python skips it without
  curl_cffi).
* A failed ticket exchange is `Blocked`, not an authentication error, because the password was
  accepted.
* Error messages never include the SSO response body (it can hold the email).

## MFA

Accounts with and without two-step verification both work.

* `login` returns `LoginOutcome::MfaRequired(MfaChallenge)`. The challenge is
  `Serialize + Deserialize`, so a UI can hold it between "enter password" and "enter code",
  even across processes. It contains the SSO session cookies: keep it in memory or private
  storage and drop it once used. `Debug` redacts it.
* `complete_mfa(challenge, code)` reuses the cookies and fingerprint of the login:
  * iOS / portal challenges post `{mfaMethod, mfaVerificationCode, rememberMyBrowser: true, reconsentList: [], mfaSetup: false}`
    to `/{mobile|portal}/api/mfa/verifyCode` and then to the other one (separate rate-limit
    buckets).
  * Widget challenges post the form `mfa-code, embed, _csrf, fromPage=setupEnterMfaCode` to
    `/sso/verifyMFA/loginEnterMfaCode`.
  * A rejected code is `BadCredentials`; 429 on every endpoint is `RateLimited`.
* `LoginOutcome::into_tokens()` turns an MFA prompt into `Error::MfaRequired` for callers that
  cannot ask for a code.

## Tokens

`Tokens` serializes exactly like python-garminconnect's `garmin_tokens.json`:

```json
{"di_token": "…", "di_refresh_token": "…", "di_client_id": "GARMIN_CONNECT_MOBILE_ANDROID_DI_…"}
```

Two optional fields are added only when set, and the Python loader ignores them:
`jwt_web` (fallback login) and `personal` (`{api_key, access_token, expires_at}`).
`Tokens::load` accepts a file or a directory (→ `garmin_tokens.json`), like Python.
`Tokens::save` writes atomically with mode 0600 (directories 0700). `Debug` redacts secrets.
Never log or commit a token file.

## Refresh

`Client` refreshes before each request when the access token's `exp` is within 15 minutes
(Python's margin), and once more after a 401:

`POST diauth…/oauth/token` form `grant_type=refresh_token, client_id, refresh_token` with
`Basic <client_id>:`. The new refresh token replaces the old one when Garmin sends one; the
client id is read from the new JWT. Each new token set goes to the `on_tokens_changed` callback.

* `SessionDead` only when Garmin proves the login dead: refresh answered 400/401, a second 401
  after a refresh, no refresh token, or a JWT_WEB-only login. Delete the tokens and sign in again.
* A network error, 403, 429 or 5xx during a proactive refresh keeps using the current token
  while it is still valid; the saved login stays usable.
* Concurrent requests share one refresh (the token lock is held during it, and a request that
  got a 401 skips the refresh when another task already replaced the token).

## Rate limits

| Event | Behaviour (defaults in `ClientConfig`) |
|-------|----------------------------------------|
| Any request | at least `min_gap` = 500 ms after the previous one from this client |
| 429 | wait `Retry-After` (seconds or HTTP date) or backoff, capped at 60 s; retried at most 2 times, then `RateLimited { retry_after }` |
| Network error / timeout | retried at most 3 times with `2 s · 2ⁿ` + up to 1 s jitter (capped at 60 s), then `Network` |
| 401 | one refresh and retry, then `SessionDead` |
| 403 | `Blocked` (keep the tokens, try later) |
| 204 / empty body | `Ok(Value::Null)` |
| other ≥ 400 | `Http { status, body }`, body = Garmin's `message`/`content`, redacted, ≤ 200 chars |

Per-request timeout is 30 s. Login uses the anti-WAF pauses from `AuthConfig` (widget 3–8 s,
portal 10–20 s); `AuthConfig::no_delays()` is for fake servers only.

## Endpoints

All return raw `serde_json::Value` (Garmin's JSON as-is) unless noted.

| Method | Path |
|--------|------|
| `social_profile`, `display_name` | `/userprofile-service/socialProfile` |
| `user_settings` | `/userprofile-service/userprofile/user-settings` |
| `daily_stats(dn, date)` | `/usersummary-service/usersummary/daily/{dn}?calendarDate=` |
| `resting_hr(dn, date)` | `/userstats-service/wellness/daily/{dn}?fromDate&untilDate&metricId=60` |
| `hrv(date)` | `/hrv-service/hrv/{date}` |
| `sleep(dn, date)` | `/wellness-service/wellness/dailySleepData/{dn}?date&nonSleepBufferMinutes=60` |
| `training_readiness(date)` | `/metrics-service/metrics/trainingreadiness/{date}` |
| `daily_steps(start, end)` | `/usersummary-service/stats/steps/daily/{s}/{e}` (split into 28-day requests) |
| `max_metrics(date)` | `/metrics-service/metrics/maxmet/daily/{d}/{d}` |
| `activities(start, limit)` | `/activitylist-service/activities/search/activities?start&limit` (limit ≤ 1000) |
| `activities_by_date(start, end, type)` | same path, `startDate/endDate/activityType`, pages of 20 until empty → `Vec<Value>` |
| `activity(id)` | `/activity-service/activity/{id}` (`summaryDTO`) |
| `activity_splits(id)` | `/activity-service/activity/{id}/splits` (`lapDTOs`) |
| `activity_hr_zones(id)` | `/activity-service/activity/{id}/hrTimeInZones` |
| `device_last_used` | `/device-service/deviceservice/mylastused` |
| `workouts(start, limit)`, `workout(id)` | `/workout-service/workouts`, `/workout-service/workout/{id}` |
| `upload_workout(&w)` → `UploadedWorkout { workout_id, response }` | `POST /workout-service/workout` |
| `delete_workout(id)` | `DELETE /workout-service/workout/{id}` |
| `scheduled_workouts(year, month)` | `/calendar-service/year/{y}/month/{month-1}` (Garmin months are 0-based) |
| `schedule_workout(id, date)` | `POST /workout-service/schedule/{id}` `{"date": "YYYY-MM-DD"}` |
| `unschedule_workout(schedule_id)` | `DELETE /workout-service/schedule/{schedule_id}` |

`garmin::workout` has typed workout payloads (`Workout`, `WorkoutStep`, `warmup`, `interval`,
`recovery`, `cooldown`, `repeat`, sport/step/condition/target IDs) that serialize like
Python's `workout.py`; extra Garmin fields go in each struct's `extra` map.

## Personal API key

Garmin's official, read-only Personal API needs no password and no MFA. Create a key at
<https://connect.garmin.com/app/settings/personalApiToken> (valid 30–365 days).

```rust
let personal = auth.exchange_api_key(&key).await?;   // 24 h access token
let client = Client::new(Tokens::from_personal(personal), save);
let rows = client.personal_daily_summaries(start, end).await?;
```

* Exchange: `POST https://personal.connectapi.garmin.com/personalapitoken-service/personal-api/personal-api-key/token`
  with `Authorization: ApiKey <key>`, `Accept: */*`; the answer is the bare JWT. There is no
  refresh token: the client re-exchanges the key when the access token expires or on 401.
  400/401 mean the key is wrong, expired or deleted (`SessionDead`).
* Reads go to `personal.connectapi.garmin.com` with `Bearer <access token>`; long ranges are
  split and the rows merged:

| Method | Path | Max days per request |
|--------|------|------|
| `personal_daily_summaries` | `/usersummary-service/v2/dailysummaries?startDate&endDate` → `{"data": [...]}` | 90 |
| `personal_sleep` | `/sleep-service/sleep/dailySleepSummariesByDate?startDate&endDate` → `[...]` | 31 |
| `personal_hrv` | `/hrv-service/hrv/daily/{start}/{end}` → `{"hrvSummaries": [...]}` | 90 |
| `personal_body_battery` | `/wellness-service/wellness/bodyBattery/reports/daily?startDate&endDate` → `[...]` | 31 |
| `personal_fitness_age(date)` | `/fitnessage-service/fitnessage/v2/{date}` | 1 |

The key cannot read training readiness, VO2 max, splits or the profile; keep a sign-in for
those. A `Tokens` value may hold both a DI login and a Personal API key.

## HTTP seam and TLS impersonation

All requests go through `trait Transport` (one request in, one response out, no redirects, no
cookies). Cookies and redirects for the SSO steps live in an internal session, so the MFA
state can be serialized. `Transports` maps a `Fingerprint` (`Plain`, `SafariIos`, `Safari`,
`Chrome`, `Edge`) to a transport; `Transports::custom` plugs in anything else.

* Default build: `Plain` = reqwest + rustls. Browser fingerprints are unavailable and those
  strategies are skipped, so the chain is mobile → widget → portal over plain HTTPS. Data
  calls work with plain reqwest (verified live on 2026-11-26: profile, daily summary, training
  readiness, activities, splits, HR zones, workouts). The DI refresh and the Personal API have
  only been tested against the fake server.
* `--features impersonate`: the browser fingerprints use [`wreq`](https://crates.io/crates/wreq)
  (BoringSSL) browser emulation — Safari iOS 26.2, Safari 26.4, Chrome 147, Edge 148 — the Rust
  counterpart of the `curl_cffi` profiles Python uses (`safari_ios`, `safari`, `chrome120`,
  `edge101`, `chrome`). It builds on macOS (needs `cmake`; BoringSSL is compiled from source).
  Python also sends the DI token exchange and refresh with curl_cffi Chrome; with the feature
  on, so does this crate. Data calls always use plain reqwest, like Python's `requests`.

Why it matters: Cloudflare in front of `sso.garmin.com` rate-limits and challenges by TLS
fingerprint, so a rustls ClientHello may get 403/429 on the login where a browser fingerprint
passes. The login could not be exercised live (it would count against the account's sign-in
limit), so if plain logins get blocked, enable `impersonate`.

## Tests

```sh
cargo test -p garmin                       # offline, wiremock fake Garmin on 127.0.0.1
PULSE_LIVE=1 cargo test -p garmin --test live -- --ignored --nocapture
```

The offline suite covers: login without MFA (mobile + DI client-id fallback), MFA via the
mobile flow (challenge serialized and restored) and via the widget flow, a wrong MFA code,
widget fallback when the mobile flow is blocked, portal fallback, JWT_WEB fallback, bad
password (chain stops), 429 on every strategy, 429 with `Retry-After` then success, bounded
429 retries, request pacing, refresh before expiry, refresh on 401, session dead (refresh
refused, or 401 after refresh), refresh failure with a still-valid token, 403/404 mapping,
workout upload/schedule/unschedule/delete, endpoint paths/params, and the Personal API key.

The live test is read-only: it loads tokens from `PULSE_GARMIN_TOKENS`,
`.secrets/garmin_tokens.json`, or the Python dashboard's token file, never logs in, never
writes to Garmin, prints only status and JSON shape, and writes refreshed tokens only to
`.secrets/garmin_tokens.json` (gitignored).
