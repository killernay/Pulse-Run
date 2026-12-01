# ai

Optional AI coach for Pulse Run, served through [OpenRouter](https://openrouter.ai) (OpenAI-compatible chat completions). The app works fully without it. The app crate (`src-tauri/src/ai_commands.rs`) exposes it as `ai_*` commands.

Deterministic code owns every safety number: HR caps, AF rules, readiness gating and plan values. The model only explains, summarizes, answers wellness questions and **proposes** plan changes. Code validates each proposal before the user can confirm it, and again before saving.

## Modules

| Module | What it does |
|---|---|
| `client` | `OpenRouter` (reqwest + rustls). `chat_body` always sets `provider.zdr = true`, `provider.data_collection = "deny"` and `max_tokens`. With a JSON schema it adds `response_format` (strict) and `provider.require_parameters = true`. `usage.cost` is the cost in USD. HTTP 401, 402 and 429 map to `Unauthorized`, `Credits` and `RateLimited`. |
| `context` | `CoachContext`, built from `pulse_core` payloads (`exercise::dashboard`, `Plan`, the `profile` setting). Contents: today's readiness, recovery, RHR, HRV and sleep; the last 7 days and their averages; the last 3 runs (`run_summary` plus the Garmin band of each form metric); WHO minutes for 4 weeks; plan adherence over 14 days; the plan for the next 7 days (kind and workout only); HR zones; and the workout library. The `af`, `beta_blocker` and `anticoagulant` flags are included only with *share condition context*. The context never contains a name, birth date, condition or medication names, labs, ECG, GPS, activity names or ids, or plan titles and notes. |
| `guard` | A keyword and topic check that runs on every question before any model call. Thai terms match as substrings with spaces removed; English terms match with word boundaries. **Emergency** (chest pain or tightness, fainting, palpitations at rest) returns the fixed `EMERGENCY_TH`/`EMERGENCY_EN` text with the 1669 instruction. **Refuse** (ECG interpretation, medication or dose, symptom diagnosis, labs) returns the fixed `REFUSAL_TH`/`REFUSAL_EN`. |
| `prompts` | The system prompt (safety rules, reply language, context JSON) and the prompts for the weekly review and plan proposals. When the model refuses on its own, it starts its answer with `[[REFUSED]]`, and the app replaces the answer with the fixed refusal. |
| `proposal` | Holds the strict schema `{changes: [{date, from_kind, to_kind, workout_key, reason}]}`. `validate` rejects: extra fields (HR fields are reported as `hr_change`); reasons that quote an HR above the cap; past dates, or dates more than 28 days ahead; days not in the plan; a `from_kind` that is out of date; unknown kinds or workout keys; a workout whose kind does not match; and intense workouts (strides, or intervals without an easy HR target) unless the profile's `allow_intensity` is `true`. It also allows at most 7 changes and no duplicate dates. `apply` validates again and saves through `Plan::save`. It returns the per-day diff and never pushes to Garmin. |
| `coach` | The `weekly_review`, `ask` and `propose` flows. Chat history is limited to the last 6 messages, and any turn the guard would stop is dropped. |
| `models` | `from_zdr_endpoints`: the chat models from `GET /endpoints/zdr` that have an endpoint without Safety Retention and that support `max_tokens` and structured outputs. The default is `anthropic/claude-haiku-4.5`. |
| `settings` | `ai_settings` (`model`, `share_conditions`, `consent`). Also stores the weekly review for the day (`ai_weekly_review`, keyed by date, model, sharing and language) and the model list (`ai_models_cache`, refreshed after 24 h). |
| `keyfile` | Stores the OpenRouter key in `openrouter_key` in the app data dir (mode 0600), like the Garmin tokens; never logged. A key saved in the macOS Keychain by older versions is moved to the file once (`migrate_from_keychain`). The Keychain was dropped because the ad-hoc-signed app changes signature on every build, so macOS asked for the login password on every launch. |

`Lang` (from the `ui_language` setting, `"th"` or `"en"`, Thai by default) selects the reply language, the fixed safety messages and the weekly-review prompt.

## Tests

```sh
cargo test -p ai
cargo clippy -p ai --all-targets -- -D warnings
```

Tests use a local wiremock and never call OpenRouter. They cover:

- guard triggers in Thai and English
- every validator rule, plus `apply`
- the context leaking no personal data
- `provider.zdr` in every request
- the weekly review, ask and propose flows
- mapping of API errors
- the ZDR model filter
