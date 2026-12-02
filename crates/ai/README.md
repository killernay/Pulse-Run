# ai

Optional AI coach for Pulse Run, served through [OpenRouter](https://openrouter.ai) or a user-chosen OpenAI-compatible endpoint (the "custom" provider: base URL + API key + model, e.g. Gemini via Google AI Studio or a local 9router). The app works fully without it. The app crate (`src-tauri/src/ai_commands.rs`) exposes it as `ai_*` commands.

Deterministic code owns every safety number: HR caps, AF rules, readiness gating and plan values. The model only explains, summarizes, answers wellness questions and **proposes** plan changes. Code validates each proposal before the user can confirm it, and again before saving.

## Modules

| Module | What it does |
|---|---|
| `client` | `AiClient` (reqwest + rustls) for either `Provider`. For OpenRouter, `chat_body` always sets `provider.zdr = true`, `provider.data_collection = "deny"` and `max_tokens`; with a JSON schema it adds `response_format` (strict) and `provider.require_parameters = true`; `usage.cost` is the cost in USD. A custom endpoint never gets the `provider` object and reports token counts (`usage`) instead of a cost; when it answers a `json_schema` request with HTTP 4xx, the request is retried once with `response_format: {type: "json_object"}` and the schema written into the system message (`json_object_body`). `model_ids` lists `GET {base}/models`. `custom_base_url` requires `https://`, except `localhost`, `127.0.0.1` and `[::1]`, which may use `http://`. HTTP 401, 402 and 429 map to `Unauthorized`, `Credits` and `RateLimited`. |
| `context` | `CoachContext`, built from `pulse_core` payloads (`exercise::dashboard`, `Plan`, the `profile` and `primary_sport` settings). Contents: today's readiness, recovery, RHR, HRV and sleep; the last 7 days and their averages; the last 3 runs (`run_summary` plus the Garmin band of each form metric); WHO minutes for 4 weeks; plan adherence over 14 days; the plan for the next 7 days (kind and workout only); the primary Sport and that Sport's HR zones (`null` for Ride before the profile has ride zones; zone sources stay local); and the workout library with each workout's Sport. The `af`, `beta_blocker` and `anticoagulant` flags are included only with *share condition context*. The context never contains a name, birth date, condition or medication names, labs, ECG, GPS, activity names or ids, or plan titles and notes. |
| `guard` | A keyword and topic check that runs on every question before any model call. Thai terms match as substrings with spaces removed; English terms match with word boundaries. **Emergency** (chest pain or tightness, fainting, palpitations at rest) returns the fixed `EMERGENCY_TH`/`EMERGENCY_EN` text with the 1669 instruction. **Refuse** (ECG interpretation, medication or dose, symptom diagnosis, labs) returns the fixed `REFUSAL_TH`/`REFUSAL_EN`. |
| `prompts` | The system prompt (safety rules, reply language, context JSON) and the prompts for the weekly review and plan proposals. When the model refuses on its own, it starts its answer with `[[REFUSED]]`, and the app replaces the answer with the fixed refusal. |
| `proposal` | Holds the strict schema `{changes: [{date, from_kind, to_kind, workout_key, reason}]}`. `validate` rejects: extra fields (HR fields are reported as `hr_change`); reasons that quote an HR above the cap of the day's Sport; past dates, or dates more than 28 days ahead; days not in the plan; a `from_kind` that is out of date; unknown kinds or workout keys; a workout whose kind or Sport does not match; a day switched between Run and Ride (`sport_switch`; a rest/walk/strength day takes the Sport of the plan's next training day); a Ride without ride zones (`no_ride_zones`); and intense workouts (strides, or intervals above the Sport's watch alert) unless the profile's `allow_intensity` is `true`. It also allows at most 7 changes and no duplicate dates. `apply` validates again and saves through `Plan::save`. It returns the per-day diff and never pushes to Garmin. |
| `coach` | The `weekly_review`, `ask` and `propose` flows. Chat history is limited to the last 6 messages, and any turn the guard would stop is dropped. A JSON answer wrapped in a markdown code fence is accepted. `test_proposals` is the custom endpoint's connection test: one `propose` request built from made-up data only (an empty in-memory store with the AF Base plan); `supported` is true only when the answer passes `proposal::validate`. |
| `models` | `from_zdr_endpoints`: the chat models from `GET /endpoints/zdr` that have an endpoint without Safety Retention and that support `max_tokens` and structured outputs. The default is `anthropic/claude-haiku-4.5`. |
| `settings` | `ai_settings` (`provider`, OpenRouter `model`, `custom_base_url`, `custom_model`, `proposals_supported`, `share_conditions`, `consent`). `edited` applies a user edit: a new custom URL or model clears `proposals_supported` (re-test), and a new destination host (provider switch or another custom host) clears `consent`. On a custom endpoint, plan proposals are available only when `proposals_supported` is `true`. Also stores the OpenRouter model list (`ai_models_cache`, refreshed after 24 h). |
| `history` | The coach history in `store` (`ai_thread`, `ai_message`, `ai_review`; kept when a key is removed). `record_ask` / `record_proposal` save a question with its answer (guarded refusals and emergency answers too) or a pending proposal (a guarded request becomes a refused answer); `apply_proposal` / `cancel_proposal` settle a pending one, applying through `proposal::apply`. `model_history` rebuilds the chat history for the next question from the stored thread: question/answer pairs without refused answers, then `coach::sanitize_history`. `cached_review` serves the newest review for the same day, provider, model, sharing and language (no new cost); `store_review` adds each generated review, so regenerating keeps both. |
| `keyfile` | Stores each provider's key in its own file in the app data dir (`openrouter_key`, `custom_ai_key`; mode 0600), like the Garmin tokens; never logged. Switching provider keeps both keys. A key saved in the macOS Keychain by older versions is moved to the OpenRouter file once (`migrate_from_keychain`). The Keychain was dropped because the ad-hoc-signed app changes signature on every build, so macOS asked for the login password on every launch. |
| `lab_report` | `extract`: one strict structured-output request (`lab_report` schema: `collected_on` + rows `{key, name, value, unit, ref_low, ref_high, uncertain, reason}`) with a check-up report's results text, which `labscan::redact::results_only` already stripped of its header on the device. The prompt asks the model to mark rows uncertain when OCR damage shows (letters in numbers, a missing unit, `๔` for `<`). `normalize` then maps keys to `pulse_core::labs::key_for`, converts Buddhist-era dates, and marks rows with no value, no unit or a reversed range as uncertain. Nothing is saved; the user reviews every row. |

`Lang` (from the `ui_language` setting, `"th"` or `"en"`, Thai by default) selects the reply language, the fixed safety messages and the weekly-review prompt.

## Tests

```sh
cargo test -p ai
cargo clippy -p ai --all-targets -- -D warnings
```

Tests use a local wiremock and never call OpenRouter or any other AI endpoint. They cover:

- guard triggers in Thai and English
- every validator rule, plus `apply`
- the context leaking no personal data
- `provider.zdr` in every OpenRouter request, and no `provider` object in custom requests
- lab-report extraction: the schema and text in the request, parsed rows with their uncertain flags, code-side checks
- the weekly review, ask and propose flows
- the coach history: stored turns, server-side chat history without guarded turns, proposal apply/cancel once, the review cache
- the custom endpoint: base URL and key, the `json_schema` → `json_object` retry, token counts, `/models`, URL rules and the proposal connection test
- mapping of API errors
- the ZDR model filter
