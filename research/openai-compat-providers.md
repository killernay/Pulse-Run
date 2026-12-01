# OpenAI-compatible AI providers: JSON schema, data terms, Thai

Ticket: [#16](https://github.com/killernay/Pulse-Run/issues/16) · Map: [#1](https://github.com/killernay/Pulse-Run/issues/1) · Sources read 2026-12-01.

## Question

If Pulse Run lets the user type a Base URL + API key + model for any OpenAI-compatible provider (besides OpenRouter), what do the likely providers support (`/v1/chat/completions`, `response_format` `json_schema` strict vs `json_object`, `/v1/models`, token/cost data in responses), what are their data-use terms and medical-use rules, and how well do they answer in Thai for the AI coach? Covered: Google Gemini (free and paid), OpenAI, Groq, DeepSeek, Mistral, and a local router (9router).

## Short answer

- **All five cloud providers speak `/chat/completions` and `/models` and return token counts in `usage`. None returns a cost**, so Pulse Run must price tokens itself or show tokens only.
- **Strict `json_schema` works on OpenAI, Gemini, Mistral, and only some Groq models. DeepSeek offers only `json_object`.** It can't hold Pulse Run's proposal schema, so `proposal.rs` validation stays the real guard.
- **Data terms vary a lot.** The safe defaults are paid Gemini, OpenAI, and Groq: no training, ≤30-day abuse logs. Mistral keeps no inference logs only under ZDR, which needs approval; Mistral's free mode trains on your data unless you opt out.
  - **Free Gemini:** Google trains on your data, human reviewers may read it, and Google says not to send personal info.
  - **DeepSeek:** its privacy policy covers training on user input and storage in the PRC, and says not to send health data.
  - None of these gives OpenRouter's per-request ZDR guarantee (`provider.zdr: true`).
- **Medical use:** Gemini's terms forbid using the API "to provide medical advice". OpenAI forbids licensed advice "without appropriate involvement by a licensed professional". Mistral forbids "health-related guidance". Groq forbids unsupervised automated decisions in healthcare. DeepSeek says its output is not medical advice.
- **9router** (local proxy, `http://localhost:20128/v1`) passes data to whichever upstream it routes to. Live test: a schema request to Claude models came back as valid JSON that passed the schema. A request to Codex/GPT models came back as **prose: 9router silently drops `response_format` on that path**. The app cannot trust `response_format` through a router; it must check the reply itself.
- **Thai:** on SEA-HELM, the top models from Google, OpenAI, Anthropic, Qwen and DeepSeek all score in the 72–77 range in Thai. Mistral's best scores 62, and much lower on Thai culture. In the small live test, GPT and Claude wrote natural Thai summaries (subjective).

## Provider comparison

| | Gemini (AI Studio key) | OpenAI | Groq | DeepSeek | Mistral |
|---|---|---|---|---|---|
| Base URL | `https://generativelanguage.googleapis.com/v1beta/openai/` | `https://api.openai.com/v1` | `https://api.groq.com/openai/v1` | `https://api.deepseek.com` | `https://api.mistral.ai/v1` |
| `/chat/completions` | yes ([1]) | yes ([8]) | yes ([12]) | yes ([16]) | yes ([20]) |
| `json_schema` strict | yes; JSON-Schema subset, `anyOf` + `null` OK ([1],[2]) | yes, GPT-4o and later ([8]) | **some models only** (gpt-oss-20b/120b, qwen3.8-27b, muse-spark-open); others need `json_object` ([13]) | **no**: `text` or `json_object` only ([16],[17]) | yes, all current models except codestral-mamba ([20]) |
| `json_object` | yes ([1]) [INFERENCE: standard OpenAI field; doc example uses `json_schema`] | yes ([8]) | yes ([13],[14]) | yes; prompt must say "json"; bad JSON comes back as spaces ([17]) | yes ([20]) |
| `/models` | yes ([1]) | yes ([9]) | yes ([14]) | yes, with capability metadata ([18]) | yes ([21]) |
| `usage` tokens | yes [UNVERIFIED for compat layer: docs show `include_usage` only] | yes | yes, plus timing fields ([14]) | yes, plus cache hit/miss ([16]) | yes [UNVERIFIED in docs read] |
| Cost in response | no | no | no | no | no |
| Trains on API data | **free tier: yes; paid: no** ([3]) | no, unless opted in ([10]) | not stated; no inference retention by default ([15]) | **policy lists training on user input** ([19]) | free mode: yes unless opted out; pay-as-you-go: may opt out ([22],[23]); Labs/Preview always ([24]) |
| Retention | paid: "limited period" for abuse ([3]) | 30-day abuse logs; ZDR by approval ([10]) | none by default; up to 30 days for abuse/debugging; **ZDR self-serve** ([15]) | "as long as necessary"; stored in PRC ([19]) | ZDR on approval, pay-as-you-go only ([25]); default period not found [UNVERIFIED] |
| Human review | **free: yes** ([3]) | abuse review [INFERENCE from abuse monitoring] | not stated | not stated | not stated |
| Medical-use rule | **no medical advice / clinical use** ([3]) | no licensed advice without a professional; no unsupervised high-stakes medical automation ([11]) | no unsupervised automated decisions in healthcare ([15b]) | output "does not constitute any advice" on medical issues ([19b]) | **no "health-related guidance"** ([26]) |
| Thai (SEA-HELM TH, best model from that company) | 77.0 (Gemini 4 Carbon) | 76.8 (GPT 6 Astra) | hosts open models; Qwen 3.5 family 74.0 | 72.4 (DeepSeek V4 Pro) | 61.8 (Mistral Medium 3.5) |

Thai scores come from [27] (overall TH score, best model per company). The Groq row is the score of a model family Groq hosts, not of Groq itself.

## Provider details

### Google Gemini via OpenAI compatibility (AI Studio key)

- **An AI Studio key works with the compat URL.** The doc's three-line change is: an API key "which you can get in Google AI Studio", plus `base_url="https://generativelanguage.googleapis.com/v1beta/openai/"`, plus the model name. It shows `chat/completions`, `GET .../openai/models` and `models/{id}`, and structured output through `response_format` (Pydantic/Zod helpers that send `json_schema`) ([1]). The compat layer is still "in beta" ([1]).
- **Schema support:** Gemini accepts a JSON-Schema subset ([2]):
  - supported: `type` (including `null`), `properties`, `required`, `additionalProperties`, string `enum`/`format`, and array `items`;
  - accepted but not enforced: `minLength`/`maxLength`, `minProperties`/`maxProperties`, `uniqueItems`;
  - `anyOf` appears in the doc's examples ([2]).

  So Pulse Run's schema (`enum`, `anyOf: [string, null]`, `additionalProperties: false`) is within the subset. [UNVERIFIED live: no Gemini key used.]
- **Free vs paid is decided by the key's Cloud project, not by the key itself.**
  - Every Gemini API key belongs to a Google Cloud project. New users get a default project and key from AI Studio ([4]).
  - "Your access to Gemini API is a 'Paid Service' only when accessing the API through a Cloud Project associated with an active billing account" ([3]). "New accounts begin on the Free Tier" ([5]).
  - **How a user can tell:** the AI Studio **Projects** page ([aistudio.google.com/projects](https://aistudio.google.com/projects)) shows each project's tier in the *Billing Tier* column. A project without billing shows "Set up billing". Billing status is on the AI Studio Billing page ([5]). Usage tiers are Free → Tier 1 (billing linked) → Tier 2 → Tier 3 ([6]).
  - Paid status is "dynamic": requests are served only with a positive Prepay balance ([5]). [INFERENCE: the API does not report the tier, so Pulse Run cannot detect free vs paid from a request. It has to ask the user.]
- **Free-tier data use** ([3], "Unpaid Services"):
  - Google uses prompts and responses "to provide, improve, and develop Google products and services and machine learning technologies".
  - "Human reviewers may read, annotate, and process your API input and output."
  - "**Do not submit sensitive, confidential, or personal information to the Unpaid Services.**"
  - Exception: in the EEA, Switzerland and the UK, the paid-service data terms apply even to free use ([3]).
- **Paid data use** ([3]): Google does not use prompts or responses to improve products. It logs them "for a limited period of time, solely for detecting and preventing violations" and for legal disclosures, and processes them under the Data Processing Addendum. Data may be cached "in any country".
- **Other terms** ([3]):
  - Use is "for developers building with Google AI models for professional or business purposes, not for consumer use".
  - Users must be 18 or older.
  - "**You may not use the Services in clinical practice, to provide medical advice**, or in any manner that is overseen by or requires clearance or approval from a medical device regulatory agency."
  - [INFERENCE: a Pulse Run user who brings their own AI Studio key is the "developer" here. These clauses are a real risk for a health app and should be shown to the user, not hidden.]
- **Free-tier rate limits:** the docs give no per-model numbers for text models. They say limits "can be viewed in Google AI Studio" ([aistudio.google.com/rate-limit](https://aistudio.google.com/rate-limit)), apply "per project, not per API key", and RPD resets "at midnight Pacific time" ([6]).
  - Models listed with a free tier ("Free of charge" input and output) on the pricing page ([7]): Gemini 4 Hydrogen, Gemini 3.8 Flash, Gemini 3.6 Flash, Gemini 3.5 Flash-Lite, Gemini 3.1 Flash-Lite, Gemini 3 Flash Preview, Gemini 2.5 Pro, 2.5 Flash, 2.5 Flash-Lite, and Gemma 4.
  - Paid-only models: Gemini 4 Carbon, Argon and Neon, and Gemini 3.1 Pro Preview ([7]).
  - Exact RPM/RPD numbers: [UNVERIFIED, AI Studio only].

### OpenAI

- Structured Outputs (`json_schema`, `strict: true`) is "available in our latest large language models … starting with GPT-4o". Older models use JSON mode. Both work in Chat Completions ([8]).
- Strict-mode rules: the root must be an object, not `anyOf`; every field must be `required`; optional fields are written as a union with `null`; some keywords are not supported ([8]). Pulse Run's schema already follows these rules (it was written for OpenRouter's strict mode).
- `/v1/chat/completions` data: "Data used for training: No". Abuse-monitoring retention is 30 days. Application state: none ([10]). ZDR and Modified Abuse Monitoring are "subject to prior approval" ([10]).
- Usage policies forbid "building or offering AI tools that provide others with tailored advice that requires a license, without appropriate involvement by a licensed professional". They also forbid "automation of high-stakes actions … medical … without human review" ([11]).

### Groq

- Endpoint: `https://api.groq.com/openai/v1`, "mostly compatible". `logprobs`, `logit_bias`, `top_logprobs` and `messages[].name` cause a 400 ([12]).
- `json_schema` with `strict: true` (constrained decoding) works only on openai/gpt-oss-20b, gpt-oss-120b, qwen/qwen3.8-27b and meta-models/muse-spark-open. Best-effort `strict: false` works on a few more. "For all other models, you can use JSON Object Mode … though it may not match your schema." Streaming and tools are not supported together with Structured Outputs ([13]).
- `GET /openai/v1/models` exists. Responses include `usage` with `queue_time` and `total_time` ([14]).
- Data ([15]): "By default, Groq does not retain customer data for inference requests." Inputs and outputs may be logged for up to 30 days only for troubleshooting or abuse investigation. **Any customer can turn on ZDR themselves** in Data Controls. Data is stored in GCP in the US.
- Acceptable-use policy ([15b]): no automated decisions with "material detrimental impact … without human supervision in high-risk domains, such as … healthcare".
- Free plan limits are on the account's limits page ([12b]); there is a paid Developer plan.

### DeepSeek

- `response_format.type` "Must be one of `text` or `json_object`". There is **no `json_schema`** ([16]).
- JSON Output requires the word "json" in the prompt. If the output can't be parsed, "the API replaces the non-JSON content with spaces", so the content may be blank even when `finish_reason` is `stop` ([17]).
- `GET /models` returns capability metadata such as context window, output limit and effort levels ([18]). `usage` has `prompt_cache_hit_tokens` and `prompt_cache_miss_tokens` ([16]).
- The Open Platform terms (§5.5) point to the DeepSeek Privacy Policy ([19b]). That policy ([19]):
  - lists, among its uses of data, "to train and improve our technology, such as our machine learning models", for categories that include "User Input Personal Data";
  - says data is stored "in People's Republic of China";
  - keeps data "as long as necessary";
  - says "The Services are not designed or intended to process sensitive Personal Data (e.g. … **health** …). We do not ask for, and you should not provide sensitive Personal Data".
- Terms ([19b]): output on "medical, legal, financial" topics "does not constitute any advice". Governing law is PRC.

### Mistral

- `response_format: {type: "json_schema", json_schema: {…, strict: true}}`. "All currently available models except for `codestral-mamba` are supported." Mistral always adds the schema to the system prompt ([20]). JSON mode (`json_object`) also exists ([20]). `GET /v1/models` exists ([21]).
- Training ([22],[23],[24]):
  - Studio **Free mode**: "we may use your data (input and output) to train", with opt-out in Admin → Privacy.
  - Pay-as-you-go: "right to opt out at any time".
  - The commercial terms (§4.2) say Mistral won't train on customer data unless the product is opt-out-by-default and you haven't opted out, or you use Labs/Preview models, which are always used for training.
- ZDR covers `/v1/chat/completions` but is available "only with pay-as-you-go", is "reviewed … approve or deny", and excludes Labs/Preview models ([25]).
- Usage policy ([26]): no "medical diagnoses, treatment suggestions, or **any form of health-related guidance**" as professional advice "without proper qualification".

## 9router (local router)

What it is ([28]): a Next.js app that runs on the user's machine and exposes an OpenAI-compatible API at **`http://localhost:20128/v1`**, with a dashboard at `http://localhost:20128/dashboard`. It forwards each request to upstream accounts the user has connected: subscription OAuth (Claude Code, Codex), free tiers (OpenCode, OpenRouter `:free`) and API keys. It translates formats (OpenAI ↔ Claude ↔ Responses) and can fall back between "combos" ("Subscription → Cheap → Free").

- **Auth:**
  - `REQUIRE_API_KEY` "Enforce Bearer API key on `/v1/*` routes". The README lists the env default as `false` ([28] README env table).
  - The stored setting `requireApiKey` defaults to `true` (`src/lib/db/repos/settingsRepo.js`).
  - Keys are generated in the dashboard and are HMAC'd with `API_KEY_SECRET` ([28]).
  - Live: `GET /v1/models` answered **without** a key. `POST /v1/chat/completions` without a key returned `401 {"error":{"message":"Missing API key",…}}`, and with a wrong key returned `401 Invalid API key`.
- **Data terms are the upstream's.** 9router only forwards. The prompt reaches whichever provider and account the chosen model id (or its fallback) maps to, under that provider's terms.
  - [UNVERIFIED: whether using a personal Claude/ChatGPT subscription through a proxy for a third-party app is allowed by those consumer terms; not checked.]
- **It also stores data locally:** request "observability" is on unless `OBSERVABILITY_ENABLED=false` or the UI turns it off. It saves the request config, including `messages`, for the last 200 requests in its local DB (`src/lib/db/repos/requestDetailsRepo.js` lines 17–35 and 143–147, `open-sse/handlers/chatCore/requestDetail.js` lines 5–21). Health data sent through 9router therefore stays on disk in 9router's DB.
- **It changes the request:**
  - **Claude upstreams:** 9router injects `"You are Claude Code, Anthropic's official CLI for Claude."` and turns `json_schema` into a system-prompt instruction ("You must respond with valid JSON that strictly follows this JSON schema … Respond ONLY with the JSON object") (`open-sse/translator/request/openai-to-claude.js` lines 121–134). That is prompt-following, not constrained decoding.
  - **Generic `openai-compatible-*` upstreams:** it downgrades `json_schema` to `json_object` plus the same prompt (`open-sse/executors/default.js` lines 154–172).
  - **Codex (Responses API) path:** the chat→Responses translator has no `response_format` mapping, so it is dropped (`open-sse/translator/request/openai-responses.js`, no `response_format` handling).
  - **OpenCode Go `deepseek*` models:** `response_format` is stripped (`open-sse/translator/concerns/paramSupport.js` lines 50–58).
- **`/v1/models` on this instance** listed 50 ids with `owned_by` `cc` (Claude Code, 6), `cx` (Codex, 19), `oc` (OpenCode free, 8) and `openrouter` (17 `:free`). Each id comes with a `capabilities` object (tools, reasoning, contextWindow, maxOutput). **There is no flag for structured-output support.**

### Live test (2026-12-01, made-up data only)

Requests went to `http://localhost:20128/v1/chat/completions` with a 9router key taken from the shell environment (never printed). The prompt used made-up plan days, and the response format was Pulse Run's `proposal::schema()`, rebuilt exactly with kinds `rest, walk, strength, run, long, test`.

| Model id | Plain "pong" | `json_schema` strict | `json_object` | Thai weekly summary |
|---|---|---|---|---|
| `cc/claude-haiku-4-5-20251001` | 200, `usage` 2868/5 tok | **valid JSON, passes schema** (2 changes, Thai reasons) | valid JSON, **own shape** (fails schema) | fluent, friendly; small typo in another reply ("นักวิ่ย") |
| `cc/claude-sonnet-5` | — | **valid JSON, passes schema** | — | — |
| `cx/gpt-5.6-luna` | 200, `usage` 790/5 tok | **prose list, not JSON** (twice) | valid JSON, **own shape with Thai keys** | fluent, natural, 4 sentences as asked |
| `cx/gpt-6-luna` | — | **prose, not JSON** | — | — |
| `oc/big-pickle` | 429 "Free usage limit reached" | — | — | — |
| `oc/mimo-v2.5-free`, `oc/nemotron-3-ultra-free` | 400 "Model is unavailable" | — | — | — |
| `openrouter/thinkingmachines/inkling:free` | 503 (upstream key expired) | — | — | — |

What the test shows:
- Every successful response had OpenAI-shaped `usage` (`prompt_tokens`, `completion_tokens`, `total_tokens`) and **no cost**.
- The prompt-token counts are inflated by 9router's injected system prompts: 790 and 2868 tokens for a one-word prompt.
- Whether a schema is honoured depends on the route, and nothing in the HTTP response signals that it was ignored. Every call returned 200.

## Thai quality

- **Benchmark:** SEA-HELM Thai, data of 2026-11-24, best model per company with closed and reasoning models included ([27]). Overall TH score:
  - Gemini 4 Carbon 77.03
  - GPT 6 Astra 76.77
  - SEA-LION v5 (Qwen) 75.61
  - Claude Opus 4.8 74.44
  - Qwen 3.5 397B 74.01
  - DeepSeek V4 Pro 72.36
  - GLM 5.2 72.29
  - Nemotron 3.5 Super 70.53
  - Mistral Medium 3.5 61.76

  On "Multi-Turn Chat", the coach's Q&A case, every model except Mistral scores 83–87; Mistral scores 78.37. Its Thai "Cultural" score is 36.32, against 71–92 for the others. Gemma 4 31B, an open model on Gemini's free tier, scored about 74.3 on Thai in the 2026-09 SEA view ([27b]; seen in a search snippet, not re-read).
- **Caveat:** these are the *top* models of each company. The cheaper or free models users are likely to pick (Flash/Flash-Lite, small gpt-oss) are not on that view and should be expected to score lower [INFERENCE].
- **Live test (subjective, one prompt each):**
  - GPT-5.6 Luna and Claude Haiku 4.5 both wrote natural, correct Thai weekly summaries that used the numbers they were given.
  - In the JSON proposal, Claude's Thai `reason` strings were short and on-topic.
  - Claude Haiku had one typo in a longer free-form JSON reply.
- **Assessment (subjective):** Gemini, OpenAI, Claude, Qwen and DeepSeek families are good enough for the Thai weekly summary and Q&A. Mistral is noticeably weaker in Thai.

## Implications for Pulse Run

1. **Probe JSON-schema capability; don't assume it.** Before turning on plan proposals for a custom endpoint, run a one-time capability check with made-up data:
   - send `proposal::schema()` with `strict: true`;
   - parse the reply and run it through `proposal.rs` validation;
   - record pass/fail per (base URL, model).

   Failure modes to handle:
   - 400 on `json_schema` (DeepSeek, most Groq models) → retry with `json_object` plus the schema in the prompt, and mark the endpoint "best effort";
   - 200 with prose (9router → Codex) → treat as unsupported;
   - blank content (DeepSeek JSON mode).

   `proposal.rs` must stay the final check on every proposal, whatever the probe said.
2. **There is no ZDR guarantee outside OpenRouter.** Pulse Run can't enforce `provider.zdr` on these endpoints.
   - Don't send the OpenRouter-only `provider` object to them. [INFERENCE: strict validators such as Mistral and Groq may reject unknown fields; not tested.]
   - Show a per-provider data notice, and ask the user to confirm before sending health data. Flag the following as "your data may be used for training or read by people":
     - Gemini on the free tier;
     - DeepSeek (PRC storage, training, told not to send health data);
     - Mistral free mode;
     - any router.
   - Groq can get ZDR (user flips it in Data Controls); OpenAI and Mistral need an approved application.
3. **Ask, don't detect, the Gemini tier.** The API doesn't say whether the project is paid. Ask "Does this key's project have billing set up? (check aistudio.google.com/projects → Billing Tier)". Treat "don't know" as free.
4. **No cost data.** `usage.cost` will be missing; `cost_usd: None` is already handled.
   - Show tokens only, or let the user enter a price per million tokens.
   - Through a router, token counts include its own injected prompts and overstate the app's use.
5. **Models list:** use `GET {base}/models` for the picker. Its shape varies: DeepSeek and 9router add capability metadata; the others give ids only.
   - Don't filter it by "ZDR"; that concept is OpenRouter-only.
   - Let the user type a model id when listing fails.
6. **Medical-use wording.** Google, Mistral and OpenAI restrict medical advice, and Gemini forbids it outright.
   - The coach must keep presenting itself as training-load guidance within the doctor-set HR cap. It must not diagnose or advise on treatment. Its replies should keep the "not medical advice; follow your doctor" framing.
   - The app should warn that Gemini's and Mistral's terms may not allow health-related use at all.
7. **Local routers (9router)** need no extra endpoint code: they are just another base URL. The app should still:
   - note that the real data terms are the upstream's, and that the router keeps the last 200 requests (including messages) on disk by default;
   - treat schema support as unknown until probed.

## Sources

- [1] Gemini API, OpenAI compatibility: https://ai.google.dev/gemini-api/docs/openai (served at https://aistudio.google.com/docs/openai)
- [2] Gemini API, Structured output, JSON schema support and limitations: https://ai.google.dev/gemini-api/docs/structured-output#json-schema-support
- [3] Gemini API Additional Terms of Service (effective 2026-03-23): https://aistudio.google.com/docs/terms (= https://ai.google.dev/gemini-api/terms)
- [4] Gemini API, API keys / Google Cloud projects: https://ai.google.dev/gemini-api/docs/api-key#google-cloud-projects
- [5] Gemini API, Billing (Free Tier, Billing Tier column, Prepay): https://ai.google.dev/gemini-api/docs/billing#verify-billing
- [6] Gemini API, Rate limits and usage tiers: https://ai.google.dev/gemini-api/docs/rate-limits
- [7] Gemini API, Pricing (Free Tier columns): https://ai.google.dev/gemini-api/docs/pricing
- [8] OpenAI, Structured model outputs: https://developers.openai.com/api/docs/guides/structured-outputs
- [9] OpenAI API reference, Models: https://developers.openai.com/api/reference/resources/models [not fetched; standard endpoint]
- [10] OpenAI, Data controls in the OpenAI platform: https://developers.openai.com/api/docs/guides/your-data
- [11] OpenAI, Usage policies (effective 2026-11-20): https://openai.com/policies/usage-policies/
- [12] Groq, OpenAI compatibility: https://console.groq.com/docs/openai · [12b] Groq, Rate limits: https://console.groq.com/docs/rate-limits
- [13] Groq, Structured outputs: https://console.groq.com/docs/structured-outputs
- [14] Groq, API reference (response_format, usage, models): https://console.groq.com/docs/api-reference
- [15] Groq, Your data in GroqCloud: https://console.groq.com/docs/your-data · [15b] Groq, Acceptable Use & Responsible AI Policy: https://console.groq.com/docs/legal/ai-policy
- [16] DeepSeek API, Create chat completion: https://api-docs.deepseek.com/api/create-chat-completion
- [17] DeepSeek API, JSON Output: https://api-docs.deepseek.com/guides/json_mode
- [18] DeepSeek API, Lists models: https://api-docs.deepseek.com/api/list-models
- [19] DeepSeek Privacy Policy (last update 2026-02-10): https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html · [19b] DeepSeek Open Platform Terms of Service (effective 2026-04-29): https://cdn.deepseek.com/policies/en-US/deepseek-open-platform-terms-of-service.html
- [20] Mistral, Custom structured outputs: https://docs.mistral.ai/llms/inference/conversations/structured-output/custom/llms.txt (human page: https://docs.mistral.ai/capabilities/structured-output/custom_structured_output)
- [21] Mistral API, Models endpoint: https://docs.mistral.ai/llms/api/endpoint/models/llms.txt
- [22] Mistral Help, Do you use my user data to train…: https://help.mistral.ai/en/articles/347617-do-you-use-my-user-data-to-train-your-artificial-intelligence-models
- [23] Mistral Help, Opt out of training: https://help.mistral.ai/en/articles/455207-can-i-opt-out-of-my-input-or-output-data-being-used-for-training
- [24] Mistral Commercial Terms of Service §4: https://legal.mistral.ai/terms/commercial-terms-of-service
- [25] Mistral, Zero data retention: https://docs.mistral.ai/llms/admin/monitor-comply/zero-data-retention/llms.txt and https://help.mistral.ai/en/articles/347612-can-i-activate-zero-data-retention-zdr
- [26] Mistral Usage Policy: https://legal.mistral.ai/terms/usage-policy
- [27] SEA-HELM leaderboard, Thai, all model sizes, closed + reasoning: https://leaderboard.sea-lion.ai/detailed/TH?showClosedSourceModels=true&showQuantizedModels=true&showReasoningModels=true&maxSize=1000000 · [27b] SEA view: https://leaderboard.sea-lion.ai/detailed/SEA
- [28] 9router source, commit `5ae63d22847e07042e235b40e1d926b65e509013` (2026-11-23): https://github.com/decolua/9router. File paths and line numbers above refer to this commit; README env table: https://github.com/decolua/9router/blob/5ae63d22847e07042e235b40e1d926b65e509013/README.md
