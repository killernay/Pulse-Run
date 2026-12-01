//! The ZDR-compatible model list (from `GET /endpoints/zdr`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Default model: cheap, good Thai, structured outputs, served by strict-ZDR endpoints
/// (Amazon Bedrock and Google Vertex, no Safety Retention) and not a reasoning model, so
/// the `max_tokens` cap is spent on the answer.
pub const DEFAULT_MODEL: &str = "anthropic/claude-haiku-4.5";

/// A model the coach can use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    /// Cheapest qualifying endpoint, USD per million tokens.
    pub prompt_usd_per_mtok: f64,
    pub completion_usd_per_mtok: f64,
    pub context_length: Option<u64>,
}

const NOT_CHAT: &[&str] = &[
    "embedding",
    "tts",
    "asr",
    "rerank",
    "transcribe",
    "voice",
    "image",
    "audio",
    "-vl",
    "vision",
    "guard",
    "decider",
];

fn price(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

/// Chat models with at least one endpoint that keeps zero data (no Safety Retention), takes
/// `max_tokens` and supports structured outputs. Sorted by id.
pub fn from_zdr_endpoints(v: &Value) -> Vec<ModelInfo> {
    let mut out: BTreeMap<String, ModelInfo> = BTreeMap::new();
    let rows = v
        .get("data")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for e in rows {
        let Some(id) = e.get("model_id").and_then(Value::as_str) else {
            continue;
        };
        let params: Vec<&str> = e
            .get("supported_parameters")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let structured =
            params.contains(&"response_format") || params.contains(&"structured_outputs");
        if e.get("safety_retention").and_then(Value::as_bool) == Some(true)
            || !params.contains(&"max_tokens")
            || !structured
            || NOT_CHAT.iter().any(|w| id.contains(w))
        {
            continue;
        }
        let (Some(p), Some(c)) = (
            price(e.pointer("/pricing/prompt")),
            price(e.pointer("/pricing/completion")),
        ) else {
            continue;
        };
        let info = ModelInfo {
            id: id.to_owned(),
            name: e
                .get("model_name")
                .or_else(|| e.get("name"))
                .and_then(Value::as_str)
                .unwrap_or(id)
                .to_owned(),
            prompt_usd_per_mtok: p * 1e6,
            completion_usd_per_mtok: c * 1e6,
            context_length: e.get("context_length").and_then(Value::as_u64),
        };
        out.entry(id.to_owned())
            .and_modify(|m| {
                if p * 1e6 + c * 1e6 < m.prompt_usd_per_mtok + m.completion_usd_per_mtok {
                    m.prompt_usd_per_mtok = info.prompt_usd_per_mtok;
                    m.completion_usd_per_mtok = info.completion_usd_per_mtok;
                }
            })
            .or_insert(info);
    }
    out.into_values().collect()
}
