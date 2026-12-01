//! Lab values from a check-up report's text. The text was read on the device and stripped of
//! its header (`labscan::redact::results_only`) before it reaches this module; the UI shows
//! that exact text before the user sends it. The model returns structured rows; code then
//! normalizes keys and dates and flags rows it can see are incomplete. Nothing is saved
//! here: the user confirms every row in the review table first.

use chrono::{Datelike, NaiveDate};
use pulse_core::labs::{KNOWN_TESTS, REVIEWED_MAX_ROWS, key_for};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::{AiClient, ChatRequest, JsonSchema, Message, TokenUsage};
use crate::coach::{bad_output, unfenced};
use crate::{Error, Lang, Result};

/// Output cap (rows plus any reasoning the model cannot turn off).
pub const LAB_MAX_TOKENS: u32 = 6000;
/// Longest text accepted (a few pages of results).
pub const LAB_TEXT_MAX_CHARS: usize = 12_000;
/// Name of the structured-output schema.
pub const SCHEMA_NAME: &str = "lab_report";

/// One extracted result, as the review table edits it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedRow {
    pub key: String,
    pub name: String,
    pub value: Option<f64>,
    pub unit: String,
    pub ref_low: Option<f64>,
    pub ref_high: Option<f64>,
    /// The value, unit or range may be misread; the user must confirm the row.
    pub uncertain: bool,
    /// Why the row is uncertain (empty otherwise).
    pub reason: String,
}

/// `lab_report_extract` answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabExtraction {
    /// `YYYY-MM-DD` (Gregorian), when the report states a date.
    pub collected_on: Option<String>,
    pub rows: Vec<ExtractedRow>,
    pub model: String,
    pub cost_usd: Option<f64>,
    pub tokens: Option<TokenUsage>,
}

/// The structured-output schema (strict: every property required, nullable via `null`).
pub fn schema() -> Value {
    let num = json!({ "type": ["number", "null"] });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["collected_on", "rows"],
        "properties": {
            "collected_on": { "type": ["string", "null"], "description": "YYYY-MM-DD, Gregorian" },
            "rows": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["key", "name", "value", "unit", "ref_low", "ref_high", "uncertain", "reason"],
                    "properties": {
                        "key": { "type": "string" },
                        "name": { "type": "string" },
                        "value": num,
                        "unit": { "type": "string" },
                        "ref_low": num,
                        "ref_high": num,
                        "uncertain": { "type": "boolean" },
                        "reason": { "type": "string" }
                    }
                }
            }
        }
    })
}

/// The system message.
pub fn system_prompt(lang: Lang) -> String {
    let keys = KNOWN_TESTS
        .iter()
        .map(|t| format!("{} ({})", t.key, t.name))
        .collect::<Vec<_>>()
        .join(", ");
    let language = match lang {
        Lang::Th => "Thai",
        Lang::En => "English",
    };
    format!(
        "You extract laboratory results from the text of a Thai or English check-up report. \
The text was read on the user's device by OCR or from a PDF, and its header (patient, hospital) was removed. \
Each line is a table row; cells are separated by tabs.

Return:
- collected_on: the date the samples were collected (or the report date when it is the only date) as YYYY-MM-DD in the Gregorian calendar. \
Thai Buddhist-era years are 543 more than Gregorian (2569 → 2026). null when the text has no date.
- rows: one per numeric result, in report order. Skip qualitative results (Negative, Normal, ปกติ), headings and notes.
  - key: one of these when the row is that test: {keys}. Otherwise a short snake_case English key.
  - name: the test name as printed (the English part when both Thai and English are printed).
  - value: the number. When OCR damaged it (letters inside a number such as 1l8 or O for 0, Thai digits, a misplaced decimal point), give your best reading and mark the row uncertain. null when unreadable.
  - unit: as printed; an empty string when the row has none.
  - ref_low, ref_high: the reference range. \"< 130\" → ref_low null, ref_high 130; \"> 40\" → ref_low 40, ref_high null; both null when absent.
  - uncertain: true when the value, unit or range looks damaged or you had to guess: letters inside numbers, a missing unit, the Thai digit ๔ where \"<\" belongs (OCR often reads \"<125\" as \"๔125\"), a decimal point that seems lost, a value that cannot belong to that test.
  - reason: when uncertain, one short sentence in {language} saying what looked wrong (for example: OCR read \"1l8\"); otherwise an empty string.
Never add rows or values that are not in the text."
    )
}

/// Reasons added by code (not the model).
fn code_reason(what: &str, lang: Lang) -> &'static str {
    match (what, lang) {
        ("value", Lang::Th) => "อ่านค่าไม่ได้",
        ("value", Lang::En) => "No value could be read",
        ("unit", Lang::Th) => "ไม่พบหน่วย",
        ("unit", Lang::En) => "No unit found",
        ("range", Lang::Th) => "ช่วงอ้างอิงกลับด้าน",
        ("range", Lang::En) => "The reference range looks reversed",
        (_, Lang::Th) => "ตรวจกับใบผลตรวจ",
        (_, Lang::En) => "Check against the report",
    }
}

/// A `YYYY-MM-DD` date, with a Buddhist-era year converted to Gregorian.
fn gregorian(date: &str) -> Option<String> {
    let d = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let d = if d.year() > 2400 {
        d.with_year(d.year() - 543)?
    } else {
        d
    };
    (1900..=2100)
        .contains(&d.year())
        .then(|| d.format("%Y-%m-%d").to_string())
}

/// Code-side checks after the model: keys, dates and rows that are visibly incomplete.
pub fn normalize(collected_on: Option<String>, rows: Vec<ExtractedRow>, lang: Lang) -> (Option<String>, Vec<ExtractedRow>) {
    let finite = |v: Option<f64>| v.filter(|x| x.is_finite());
    let rows = rows
        .into_iter()
        .filter(|r| !r.name.trim().is_empty())
        .take(REVIEWED_MAX_ROWS)
        .map(|r| {
            let mut row = ExtractedRow {
                key: key_for(&r.key, r.name.trim()),
                name: r.name.trim().to_owned(),
                value: finite(r.value),
                unit: r.unit.trim().to_owned(),
                ref_low: finite(r.ref_low),
                ref_high: finite(r.ref_high),
                uncertain: r.uncertain,
                reason: r.reason.trim().to_owned(),
            };
            let problem = if row.value.is_none() {
                Some("value")
            } else if row.unit.is_empty() {
                Some("unit")
            } else if matches!((row.ref_low, row.ref_high), (Some(l), Some(h)) if l > h) {
                Some("range")
            } else {
                None
            };
            if let Some(p) = problem {
                row.uncertain = true;
                if row.reason.is_empty() {
                    row.reason = code_reason(p, lang).to_owned();
                }
            }
            if row.uncertain && row.reason.is_empty() {
                row.reason = code_reason("", lang).to_owned();
            }
            if !row.uncertain {
                row.reason.clear();
            }
            row
        })
        .collect();
    (collected_on.as_deref().and_then(gregorian), rows)
}

/// Sends `text` (already reduced to the results table) and returns the rows to review.
pub async fn extract(client: &AiClient, model: &str, text: &str, lang: Lang) -> Result<LabExtraction> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::Invalid("no result lines to send".into()));
    }
    if text.chars().count() > LAB_TEXT_MAX_CHARS {
        return Err(Error::Invalid(format!(
            "report text longer than {LAB_TEXT_MAX_CHARS} characters"
        )));
    }
    let out = client
        .chat(&ChatRequest {
            model: model.to_owned(),
            messages: vec![Message::system(system_prompt(lang)), Message::user(text)],
            max_tokens: LAB_MAX_TOKENS,
            schema: Some(JsonSchema {
                name: SCHEMA_NAME,
                schema: schema(),
            }),
        })
        .await?;
    #[derive(Deserialize)]
    struct Shape {
        collected_on: Option<String>,
        rows: Vec<ExtractedRow>,
    }
    let shape: Shape = serde_json::from_str(unfenced(&out.text)).map_err(|_| bad_output(&out))?;
    let (collected_on, rows) = normalize(shape.collected_on, shape.rows, lang);
    Ok(LabExtraction {
        collected_on,
        rows,
        tokens: out.tokens(),
        model: out.model,
        cost_usd: out.cost_usd,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, name: &str, value: Option<f64>, unit: &str, lo: Option<f64>, hi: Option<f64>) -> ExtractedRow {
        ExtractedRow {
            key: key.into(),
            name: name.into(),
            value,
            unit: unit.into(),
            ref_low: lo,
            ref_high: hi,
            uncertain: false,
            reason: "stray".into(),
        }
    }

    #[test]
    fn dates_become_gregorian() {
        assert_eq!(gregorian("2569-11-15").as_deref(), Some("2026-11-15"));
        assert_eq!(gregorian("2026-11-15").as_deref(), Some("2026-11-15"));
        assert_eq!(gregorian("15/11/2026"), None);
        assert_eq!(gregorian("0001-01-01"), None);
    }

    #[test]
    fn code_flags_incomplete_rows() {
        let (_, rows) = normalize(
            None,
            vec![
                row("ldl_c", "LDL-C", Some(131.0), "mg/dL", None, Some(130.0)),
                row("", "HbA1c", Some(5.6), "", Some(4.0), Some(6.0)),
                row("", "TSH", None, "uIU/mL", None, None),
                row("", "K", Some(4.1), "mmol/L", Some(5.1), Some(3.5)),
                row("", " ", Some(1.0), "", None, None),
            ],
            Lang::En,
        );
        assert_eq!(rows.len(), 4);
        assert_eq!((rows[0].key.as_str(), rows[0].uncertain, rows[0].reason.as_str()), ("ldl", false, ""));
        assert_eq!((rows[1].key.as_str(), rows[1].uncertain, rows[1].reason.as_str()), ("hba1c", true, "stray"));
        assert!(rows[2].uncertain && rows[3].uncertain);
        let mut no_unit = row("", "TSH", Some(2.0), "", None, None);
        no_unit.reason.clear();
        let (_, th) = normalize(None, vec![no_unit], Lang::Th);
        assert_eq!((th[0].uncertain, th[0].reason.as_str()), (true, "ไม่พบหน่วย"));
    }
}
