//! The three coach flows (weekly review, ask, plan-change proposal) and the custom
//! endpoint's proposal test.

use chrono::{Days, NaiveDate, Utc};
use pulse_core::plan::Plan;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::Store;

use crate::Lang;
use crate::client::{AiClient, ChatOutput, ChatRequest, JsonSchema, Message, TokenUsage};
use crate::context::{self, CoachContext, plan_days};
use crate::guard::{self, Verdict, emergency_text, refusal_text};
use crate::prompts::{self, REFUSED_MARKER};
use crate::proposal::{self, Proposal, Violation};
use crate::{Error, Result};

// Caps include reasoning tokens: newer models (e.g. Claude Opus 5.5) reason on every call
// and cannot turn it off, so a 900-token cap cut the weekly review's JSON in half.
pub const WEEKLY_MAX_TOKENS: u32 = 2500;
pub const ASK_MAX_TOKENS: u32 = 2000;
pub const PROPOSE_MAX_TOKENS: u32 = 2000;
/// Chat history kept per question (messages, newest last).
pub const HISTORY_MESSAGES: usize = 6;
pub const QUESTION_MAX_CHARS: usize = 1000;
const HISTORY_MESSAGE_MAX_CHARS: usize = 2000;
/// Days ahead a proposal may see and change.
pub const PROPOSAL_WINDOW_DAYS: u64 = 14;

/// `ai_weekly_review` answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyReview {
    pub text_markdown: String,
    pub highlights: Vec<String>,
    pub model: String,
    pub cost_usd: Option<f64>,
    /// Token counts, shown instead of a cost for a custom endpoint (`None` for OpenRouter).
    #[serde(default)]
    pub tokens: Option<TokenUsage>,
    /// UTC ISO time the model answered.
    pub generated_at: String,
    /// True when served from today's cache (no new cost).
    #[serde(default)]
    pub cached: bool,
}

/// `ai_ask` answer. `refused` and `emergency` answers are fixed texts; `emergency` ones
/// never reach the model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    pub answer_markdown: String,
    pub refused: bool,
    pub emergency: bool,
    /// `None` when no model was called.
    pub model: Option<String>,
    pub cost_usd: Option<f64>,
    /// Token counts for a custom endpoint (`None` for OpenRouter or without a model call).
    pub tokens: Option<TokenUsage>,
}

/// `ai_propose_plan_change` answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposalOutcome {
    pub proposal: Proposal,
    pub valid: bool,
    pub violations: Vec<Violation>,
    /// Set when the guard stopped the request (no model call).
    pub refusal: Option<String>,
    pub emergency: bool,
    pub model: Option<String>,
    pub cost_usd: Option<f64>,
    /// Token counts for a custom endpoint (`None` for OpenRouter or without a model call).
    pub tokens: Option<TokenUsage>,
}

fn now_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn fixed(verdict: Verdict, lang: Lang) -> Option<Answer> {
    let (text, emergency) = match verdict {
        Verdict::Allow => return None,
        Verdict::Refuse => (refusal_text(lang), false),
        Verdict::Emergency => (emergency_text(lang), true),
    };
    Some(Answer {
        answer_markdown: text.to_owned(),
        refused: true,
        emergency,
        model: None,
        cost_usd: None,
        tokens: None,
    })
}

/// The answer the guard gives without a model call, if any.
pub fn guard_answer(question: &str, lang: Lang) -> Option<Answer> {
    fixed(guard::check(question), lang)
}

fn check_question(q: &str) -> Result<&str> {
    let q = q.trim();
    if q.is_empty() {
        return Err(Error::Invalid("empty question".into()));
    }
    if q.chars().count() > QUESTION_MAX_CHARS {
        return Err(Error::Invalid(format!(
            "question longer than {QUESTION_MAX_CHARS} characters"
        )));
    }
    Ok(q)
}

/// Keeps the last [`HISTORY_MESSAGES`] user/assistant messages, dropping any user turn the
/// guard would stop (and the reply that followed it) so earlier medical questions never
/// reach the model.
pub fn sanitize_history(history: &[Message]) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let mut skip_reply = false;
    for m in history {
        match m.role.as_str() {
            "user" => {
                skip_reply = guard::check(&m.content) != Verdict::Allow;
                if !skip_reply {
                    out.push(Message::user(truncate(&m.content)));
                }
            }
            "assistant" if !skip_reply && !m.content.contains(REFUSED_MARKER) => {
                out.push(Message::assistant(truncate(&m.content)));
            }
            _ => {}
        }
    }
    let start = out.len().saturating_sub(HISTORY_MESSAGES);
    out.split_off(start)
}

fn truncate(s: &str) -> String {
    s.chars().take(HISTORY_MESSAGE_MAX_CHARS).collect()
}

/// The answer without a surrounding markdown code fence (```` ```json … ``` ````), which
/// some OpenAI-compatible models add around JSON.
pub(crate) fn unfenced(text: &str) -> &str {
    let t = text.trim();
    let Some(inner) = t.strip_prefix("```").and_then(|s| s.strip_suffix("```")) else {
        return t;
    };
    inner
        .strip_prefix("json")
        .unwrap_or(inner)
        .trim()
}

/// Weekly summary as markdown plus highlights.
pub async fn weekly_review(
    client: &AiClient,
    model: &str,
    ctx: &CoachContext,
    lang: Lang,
) -> Result<WeeklyReview> {
    let out = client
        .chat(&ChatRequest {
            model: model.to_owned(),
            messages: vec![
                Message::system(prompts::system(ctx, lang)),
                Message::user(prompts::weekly_review(lang)),
            ],
            max_tokens: WEEKLY_MAX_TOKENS,
            schema: Some(JsonSchema {
                name: "weekly_review",
                schema: prompts::weekly_schema(),
            }),
        })
        .await?;
    #[derive(Deserialize)]
    struct Shape {
        text_markdown: String,
        #[serde(default)]
        highlights: Vec<String>,
    }
    let (text_markdown, highlights) = match serde_json::from_str::<Shape>(unfenced(&out.text)) {
        Ok(s) if !s.text_markdown.trim().is_empty() => (s.text_markdown, s.highlights),
        // A model that ignored the schema but answered in markdown is still usable.
        _ if !out.text.trim_start().starts_with('{') => (out.text.clone(), Vec::new()),
        _ => return Err(bad_output(&out)),
    };
    Ok(WeeklyReview {
        text_markdown,
        highlights: highlights
            .into_iter()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
            .take(5)
            .collect(),
        tokens: out.tokens(),
        model: out.model,
        cost_usd: out.cost_usd,
        generated_at: now_iso(),
        cached: false,
    })
}

pub(crate) fn bad_output(out: &ChatOutput) -> Error {
    Error::BadOutput(match out.finish_reason.as_deref() {
        Some("length") => "answer cut off at max_tokens".into(),
        _ => "answer is not the requested JSON".into(),
    })
}

/// Answers a wellness/training question. The guard runs first; medical questions get the
/// fixed refusal and emergencies the fixed safety message, both without a model call.
pub async fn ask(
    client: &AiClient,
    model: &str,
    ctx: &CoachContext,
    question: &str,
    history: &[Message],
    lang: Lang,
) -> Result<Answer> {
    let question = check_question(question)?;
    if let Some(a) = guard_answer(question, lang) {
        return Ok(a);
    }
    let mut messages = vec![Message::system(prompts::system(ctx, lang))];
    messages.extend(sanitize_history(history));
    messages.push(Message::user(question));
    let out = client
        .chat(&ChatRequest {
            model: model.to_owned(),
            messages,
            max_tokens: ASK_MAX_TOKENS,
            schema: None,
        })
        .await?;
    let refused = out.text.contains(REFUSED_MARKER);
    Ok(Answer {
        tokens: out.tokens(),
        answer_markdown: if refused {
            refusal_text(lang).to_owned()
        } else {
            out.text
        },
        refused,
        emergency: false,
        model: Some(out.model),
        cost_usd: out.cost_usd,
    })
}

/// Asks the model for a plan change and validates it against `plan` and the context's
/// code-owned limits (`ctx.limits`). Nothing is saved here.
pub async fn propose(
    client: &AiClient,
    model: &str,
    ctx: &CoachContext,
    plan: &Plan,
    today: NaiveDate,
    request: &str,
    lang: Lang,
) -> Result<ProposalOutcome> {
    let request = check_question(request)?;
    if let Some(a) = guard_answer(request, lang) {
        return Ok(ProposalOutcome {
            proposal: Proposal::default(),
            valid: false,
            violations: Vec::new(),
            refusal: Some(a.answer_markdown),
            emergency: a.emergency,
            model: None,
            cost_usd: None,
            tokens: None,
        });
    }
    let end = today
        .checked_add_days(Days::new(PROPOSAL_WINDOW_DAYS))
        .unwrap_or(today);
    let window = serde_json::to_value(plan_days(
        plan,
        &today.format("%Y-%m-%d").to_string(),
        &end.format("%Y-%m-%d").to_string(),
    ))?;
    let out = client
        .chat(&ChatRequest {
            model: model.to_owned(),
            messages: vec![
                Message::system(prompts::system(ctx, lang)),
                Message::user(prompts::propose(request, &window, lang)),
            ],
            max_tokens: PROPOSE_MAX_TOKENS,
            schema: Some(JsonSchema {
                name: "plan_proposal",
                schema: proposal::schema(),
            }),
        })
        .await?;
    let v: Value = serde_json::from_str(unfenced(&out.text)).map_err(|_| bad_output(&out))?;
    let (proposal, violations) = proposal::validate(&v, plan, today, &ctx.limits, lang);
    Ok(ProposalOutcome {
        valid: violations.is_empty(),
        proposal,
        violations,
        refusal: None,
        emergency: false,
        tokens: out.tokens(),
        model: Some(out.model),
        cost_usd: out.cost_usd,
    })
}

/// Result of [`test_proposals`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposalTest {
    /// The endpoint answered a plan proposal that passed [`proposal::validate`].
    pub supported: bool,
    pub model: String,
    pub tokens: Option<TokenUsage>,
}

/// Made-up data for the proposal test: the AF Base plan from this start, "today" and a
/// request that a valid answer can satisfy (the 28th is a walk day in that plan).
const TEST_PLAN_START: (i32, u32, u32) = (2026, 11, 14);
const TEST_TODAY: (i32, u32, u32) = (2026, 11, 27);
const TEST_REQUEST: &str = "I feel drained this week. Make 2026-11-28 a rest day.";

fn date((y, m, d): (i32, u32, u32)) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
}

/// The custom endpoint's connection test: one plan-proposal request built only from
/// made-up data (an empty in-memory store with the AF Base plan; no user data), through the
/// same [`propose`] flow and validation as real requests. An answer that is not usable
/// JSON or fails validation means plan proposals are not supported; transport and API
/// errors are returned as errors.
pub async fn test_proposals(client: &AiClient, model: &str) -> Result<ProposalTest> {
    let today = date(TEST_TODAY);
    let (ctx, plan) = {
        let store = Store::open_in_memory()?;
        let plan = Plan::af_base(date(TEST_PLAN_START));
        plan.save(&store)?;
        (context::build(&store, today, false)?, plan)
    };
    match propose(client, model, &ctx, &plan, today, TEST_REQUEST, Lang::En).await {
        Ok(o) => Ok(ProposalTest {
            supported: o.valid && o.refusal.is_none(),
            model: o.model.unwrap_or_else(|| model.to_owned()),
            tokens: o.tokens,
        }),
        Err(Error::BadOutput(_)) => Ok(ProposalTest {
            supported: false,
            model: model.to_owned(),
            tokens: None,
        }),
        Err(e) => Err(e),
    }
}
