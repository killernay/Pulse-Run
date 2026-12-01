//! OpenRouter (OpenAI-compatible) client: chat completions, key check, ZDR endpoint list.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::CONTENT_TYPE;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, Result};

/// The HTTP client type shared by every OpenRouter call (see [`http_client`]).
pub use reqwest::Client as HttpClient;

/// Production API root.
pub const BASE_URL: &str = "https://openrouter.ai/api/v1";
const TIMEOUT: Duration = Duration::from_secs(90);

/// One chat message (`system`, `user` or `assistant`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: content.into(),
        }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: content.into(),
        }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: content.into(),
        }
    }
}

/// A structured-output schema (`response_format.json_schema`, strict).
#[derive(Debug, Clone)]
pub struct JsonSchema {
    pub name: &'static str,
    pub schema: Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    /// Hard output cap; always sent.
    pub max_tokens: u32,
    pub schema: Option<JsonSchema>,
}

/// The request body for `POST /chat/completions`. Every body routes only to Zero Data
/// Retention endpoints (`provider.zdr`), denies providers that collect data, and carries
/// `max_tokens`. With a schema it also requires providers that support `response_format`.
/// No sampling parameters are sent: newer Claude models (e.g. Opus/Sonnet 5.5) reject
/// `temperature`, and with `require_parameters` that removes every endpoint.
pub fn chat_body(req: &ChatRequest) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": req.messages,
        "max_tokens": req.max_tokens,
        "provider": {
            "zdr": true,
            "data_collection": "deny",
            "require_parameters": req.schema.is_some(),
        },
    });
    if let Some(s) = &req.schema {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": s.name, "strict": true, "schema": s.schema },
        });
    }
    body
}

/// One completed answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatOutput {
    pub text: String,
    /// The model that actually answered (OpenRouter echoes it).
    pub model: String,
    /// Cost in USD (OpenRouter credits) from `usage.cost`, when reported.
    pub cost_usd: Option<f64>,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    /// `finish_reason` of the first choice (`stop`, `length`, …).
    pub finish_reason: Option<String>,
}

/// `GET /key` answer (only the fields the UI shows).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct KeyInfo {
    #[serde(default)]
    pub label: Option<String>,
    /// Remaining credit limit in USD; `None` = unlimited.
    #[serde(default)]
    pub limit_remaining: Option<f64>,
    #[serde(default)]
    pub is_free_tier: Option<bool>,
}

/// HTTP client shared by every OpenRouter call.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// An OpenRouter API client bound to one key. The key is only ever sent as a bearer token;
/// it is never logged or included in errors.
#[derive(Clone)]
pub struct OpenRouter {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl std::fmt::Debug for OpenRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenRouter")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl OpenRouter {
    pub fn new(http: reqwest::Client, key: impl Into<String>) -> Self {
        Self::with_base(http, BASE_URL, key)
    }

    /// A client for another API root (tests point this at a local mock).
    pub fn with_base(http: reqwest::Client, base: &str, key: impl Into<String>) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            key: key.into(),
        }
    }

    /// Validates the key (`GET /key`).
    pub async fn key_info(&self) -> Result<KeyInfo> {
        let resp = self
            .http
            .get(format!("{}/key", self.base))
            .bearer_auth(&self.key)
            .send()
            .await?;
        let v = read_json(resp).await?;
        Ok(
            serde_json::from_value(v.get("data").cloned().unwrap_or(Value::Null))
                .unwrap_or_default(),
        )
    }

    /// `POST /chat/completions` with [`chat_body`].
    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatOutput> {
        let body = serde_json::to_vec(&chat_body(req))?;
        let resp = self
            .http
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(&self.key)
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await?;
        parse_chat(&read_json(resp).await?, &req.model)
    }

    /// `GET /endpoints/zdr` (raw rows; see [`crate::models::from_zdr_endpoints`]).
    pub async fn zdr_endpoints(&self) -> Result<Value> {
        zdr_endpoints(&self.http, &self.base, Some(&self.key)).await
    }
}

/// `GET /endpoints/zdr`; the list is public, so `key` is optional.
pub async fn zdr_endpoints(http: &reqwest::Client, base: &str, key: Option<&str>) -> Result<Value> {
    let mut req = http.get(format!("{}/endpoints/zdr", base.trim_end_matches('/')));
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    read_json(req.send().await?).await
}

/// Maps HTTP status and OpenRouter `{"error": {...}}` bodies to [`Error`].
async fn read_json(resp: reqwest::Response) -> Result<Value> {
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let api_error = v.get("error").filter(|e| !e.is_null());
    if status.is_success() && api_error.is_none() {
        return if v.is_null() {
            Err(Error::Api {
                status: status.as_u16(),
                message: "response is not JSON".into(),
            })
        } else {
            Ok(v)
        };
    }
    let code = api_error
        .and_then(|e| e.get("code"))
        .and_then(Value::as_u64)
        .and_then(|c| u16::try_from(c).ok())
        .unwrap_or(status.as_u16());
    let message = api_error
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| status.canonical_reason().unwrap_or("error"))
        .chars()
        .take(300)
        .collect::<String>();
    Err(match StatusCode::from_u16(code).unwrap_or(status) {
        StatusCode::UNAUTHORIZED => Error::Unauthorized,
        StatusCode::PAYMENT_REQUIRED => Error::Credits,
        StatusCode::TOO_MANY_REQUESTS => Error::RateLimited,
        // Routing found no ZDR endpoint of this model that accepts the request's parameters.
        StatusCode::NOT_FOUND if message.starts_with("No endpoints found") => Error::NoEndpoint(message),
        s => Error::Api {
            status: s.as_u16(),
            message,
        },
    })
}

fn parse_chat(v: &Value, requested_model: &str) -> Result<ChatOutput> {
    let choice = v
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or_else(|| Error::BadOutput("no choices".into()))?;
    let text = choice
        .pointer("/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if text.is_empty() {
        return Err(Error::BadOutput(format!(
            "empty answer (finish_reason {})",
            finish_reason.as_deref().unwrap_or("unknown")
        )));
    }
    let usage = v.get("usage");
    let num = |k: &str| usage.and_then(|u| u.get(k));
    Ok(ChatOutput {
        text,
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(requested_model)
            .to_owned(),
        cost_usd: num("cost").and_then(Value::as_f64),
        prompt_tokens: num("prompt_tokens").and_then(Value::as_u64),
        completion_tokens: num("completion_tokens").and_then(Value::as_u64),
        finish_reason,
    })
}
