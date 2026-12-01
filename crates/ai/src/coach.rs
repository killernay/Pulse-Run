//! The three coach flows: weekly review, ask, and plan-change proposal.

use chrono::{Days, NaiveDate, Utc};
use pulse_core::plan::Plan;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Lang;
use crate::client::{ChatOutput, ChatRequest, JsonSchema, Message, OpenRouter};
use crate::context::{CoachContext, plan_days};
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

/// Weekly summary as markdown plus highlights.
pub async fn weekly_review(
    client: &OpenRouter,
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
    let (text_markdown, highlights) = match serde_json::from_str::<Shape>(&out.text) {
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
        model: out.model,
        cost_usd: out.cost_usd,
        generated_at: now_iso(),
        cached: false,
    })
}

fn bad_output(out: &ChatOutput) -> Error {
    Error::BadOutput(match out.finish_reason.as_deref() {
        Some("length") => "answer cut off at max_tokens".into(),
        _ => "answer is not the requested JSON".into(),
    })
}

/// Answers a wellness/training question. The guard runs first; medical questions get the
/// fixed refusal and emergencies the fixed safety message, both without a model call.
pub async fn ask(
    client: &OpenRouter,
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
/// code-owned limits (`ctx.hr_zones`). Nothing is saved here.
pub async fn propose(
    client: &OpenRouter,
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
    let v: Value = serde_json::from_str(&out.text).map_err(|_| bad_output(&out))?;
    let (proposal, violations) = proposal::validate(&v, plan, today, &ctx.hr_zones, lang);
    Ok(ProposalOutcome {
        valid: violations.is_empty(),
        proposal,
        violations,
        refusal: None,
        emergency: false,
        model: Some(out.model),
        cost_usd: out.cost_usd,
    })
}
