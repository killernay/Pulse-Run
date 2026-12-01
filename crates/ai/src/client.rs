//! OpenAI-compatible chat client for OpenRouter and for a user-chosen ("custom") endpoint:
//! chat completions, OpenRouter's key check and ZDR endpoint list, and a custom endpoint's
//! `/models` list.

use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Error, Result};

/// The HTTP client type shared by every AI call (see [`http_client`]).
pub use reqwest::Client as HttpClient;

/// Production API root.
pub const BASE_URL: &str = "https://openrouter.ai/api/v1";
const TIMEOUT: Duration = Duration::from_secs(90);

/// Who serves the coach's requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// OpenRouter, with Zero Data Retention routing and USD costs.
    #[default]
    OpenRouter,
    /// Any OpenAI-compatible endpoint the user configured (base URL + key + model). Its data
    /// terms are the user's responsibility; the app reports token counts, not costs.
    Custom,
}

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

/// The request body for `POST /chat/completions`, always with `max_tokens` and, with a
/// schema, a strict `json_schema` `response_format`.
///
/// For OpenRouter every body routes only to Zero Data Retention endpoints (`provider.zdr`)
/// and denies providers that collect data; with a schema it also requires providers that
/// support `response_format`. A custom endpoint never gets the OpenRouter-only `provider`
/// object. No sampling parameters are sent: newer Claude models (e.g. Opus/Sonnet 5.5)
/// reject `temperature`, and with `require_parameters` that removes every endpoint.
pub fn chat_body(req: &ChatRequest, provider: Provider) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": req.messages,
        "max_tokens": req.max_tokens,
    });
    if provider == Provider::OpenRouter {
        body["provider"] = json!({
            "zdr": true,
            "data_collection": "deny",
            "require_parameters": req.schema.is_some(),
        });
    }
    if let Some(s) = &req.schema {
        body["response_format"] = json!({
            "type": "json_schema",
            "json_schema": { "name": s.name, "strict": true, "schema": s.schema },
        });
    }
    body
}

/// The custom-endpoint retry body after the endpoint rejected `json_schema`: plain JSON
/// mode (`{"type": "json_object"}`), with the schema spelled out in the system message
/// because JSON mode does not carry it. The caller still validates the answer.
pub fn json_object_body(req: &ChatRequest) -> Value {
    let mut messages = req.messages.clone();
    if let Some(s) = &req.schema {
        let rule = format!(
            "Reply with exactly one JSON object and nothing else. It must match this JSON schema:\n{}",
            s.schema
        );
        match messages.first_mut() {
            Some(m) if m.role == "system" => m.content = format!("{}\n\n{rule}", m.content),
            _ => messages.insert(0, Message::system(rule)),
        }
    }
    let mut body = chat_body(
        &ChatRequest {
            messages,
            schema: None,
            ..req.clone()
        },
        Provider::Custom,
    );
    body["response_format"] = json!({ "type": "json_object" });
    body
}

/// Token counts of one answer (from `usage`, when the endpoint reports them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt: Option<u64>,
    pub completion: Option<u64>,
}

/// One completed answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatOutput {
    pub text: String,
    /// The model that actually answered (as echoed by the endpoint).
    pub model: String,
    /// Who answered.
    pub provider: Provider,
    /// Cost in USD (OpenRouter credits) from `usage.cost`, when reported. Always `None`
    /// for a custom endpoint.
    pub cost_usd: Option<f64>,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    /// `finish_reason` of the first choice (`stop`, `length`, …).
    pub finish_reason: Option<String>,
}

impl ChatOutput {
    /// What the UI shows instead of a cost: token counts for a custom endpoint (`None` for
    /// OpenRouter, which reports USD).
    pub fn tokens(&self) -> Option<TokenUsage> {
        (self.provider == Provider::Custom).then_some(TokenUsage {
            prompt: self.prompt_tokens,
            completion: self.completion_tokens,
        })
    }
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

/// HTTP client shared by every AI call.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Hosts that may use plain `http://`: the endpoint runs on this machine (e.g. 9router).
const LOOPBACK_HOSTS: &[&str] = &["localhost", "127.0.0.1", "[::1]"];

/// Checks a custom endpoint's base URL and returns it normalized (no trailing `/`).
/// `https://` is required, except `localhost`, `127.0.0.1` and `[::1]`, which may use
/// `http://`. Credentials, queries and fragments are refused.
pub fn custom_base_url(input: &str) -> Result<String> {
    let bad = |why: &str| Error::Invalid(format!("base URL: {why}"));
    let url = Url::parse(input.trim()).map_err(|_| bad("not a URL"))?;
    let host = url.host_str().filter(|h| !h.is_empty()).ok_or_else(|| bad("no host"))?;
    match url.scheme() {
        "https" => {}
        "http" if LOOPBACK_HOSTS.contains(&host) => {}
        "http" => return Err(bad("https:// is required (http:// only for localhost)")),
        _ => return Err(bad("must start with https://")),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("must not contain a user name or password"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(bad("must not contain ? or #"));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// An AI API client bound to one endpoint and key. The key is only ever sent as a bearer
/// token; it is never logged or included in errors.
#[derive(Clone)]
pub struct AiClient {
    http: reqwest::Client,
    base: String,
    key: String,
    provider: Provider,
}

impl std::fmt::Debug for AiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiClient")
            .field("provider", &self.provider)
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl AiClient {
    /// OpenRouter at its production root.
    pub fn openrouter(http: reqwest::Client, key: impl Into<String>) -> Self {
        Self::openrouter_at(http, BASE_URL, key)
    }

    /// OpenRouter at another API root (tests point this at a local mock).
    pub fn openrouter_at(http: reqwest::Client, base: &str, key: impl Into<String>) -> Self {
        Self::build(http, base, key, Provider::OpenRouter)
    }

    /// A custom OpenAI-compatible endpoint; `base` should come from [`custom_base_url`].
    pub fn custom(http: reqwest::Client, base: &str, key: impl Into<String>) -> Self {
        Self::build(http, base, key, Provider::Custom)
    }

    fn build(http: reqwest::Client, base: &str, key: impl Into<String>, provider: Provider) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_owned(),
            key: key.into(),
            provider,
        }
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    /// Validates an OpenRouter key (`GET /key`).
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

    /// `POST /chat/completions` with [`chat_body`]. When a custom endpoint rejects the
    /// `json_schema` request with an HTTP 4xx, it is retried once with
    /// [`json_object_body`].
    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatOutput> {
        let v = match self.post_chat(&chat_body(req, self.provider)).await {
            Err(Error::Api { status: 400..=499, .. } | Error::NoEndpoint(_))
                if self.provider == Provider::Custom && req.schema.is_some() =>
            {
                self.post_chat(&json_object_body(req)).await?
            }
            r => r?,
        };
        parse_chat(&v, &req.model, self.provider)
    }

    async fn post_chat(&self, body: &Value) -> Result<Value> {
        let resp = self
            .http
            .post(format!("{}/chat/completions", self.base))
            .bearer_auth(&self.key)
            .header(CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(body)?)
            .send()
            .await?;
        read_json(resp).await
    }

    /// `GET /endpoints/zdr` (raw rows; see [`crate::models::from_zdr_endpoints`]).
    pub async fn zdr_endpoints(&self) -> Result<Value> {
        zdr_endpoints(&self.http, &self.base, Some(&self.key)).await
    }

    /// `GET /models`: the endpoint's model ids, sorted and deduplicated.
    pub async fn model_ids(&self) -> Result<Vec<String>> {
        let resp = self
            .http
            .get(format!("{}/models", self.base))
            .bearer_auth(&self.key)
            .send()
            .await?;
        let v = read_json(resp).await?;
        let mut ids: Vec<String> = v
            .get("data")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str))
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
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

/// Maps HTTP status and OpenAI-style `{"error": {...}}` bodies to [`Error`].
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

fn parse_chat(v: &Value, requested_model: &str, provider: Provider) -> Result<ChatOutput> {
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
        provider,
        cost_usd: match provider {
            Provider::OpenRouter => num("cost").and_then(Value::as_f64),
            Provider::Custom => None,
        },
        prompt_tokens: num("prompt_tokens").and_then(Value::as_u64),
        completion_tokens: num("completion_tokens").and_then(Value::as_u64),
        finish_reason,
    })
}
