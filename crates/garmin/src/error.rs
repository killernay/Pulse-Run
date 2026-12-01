use std::time::Duration;

use regex::Regex;
use std::sync::LazyLock;

/// Every failure this crate reports. Messages never contain passwords or tokens.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Garmin rejected the email/password, the account is locked, or the MFA code was wrong.
    #[error("Garmin rejected the credentials: {0}")]
    BadCredentials(String),
    /// The account needs a two-step verification code. Only returned by
    /// [`LoginOutcome::into_tokens`](crate::LoginOutcome::into_tokens); `Auth::login` hands back
    /// an [`MfaChallenge`](crate::MfaChallenge) instead.
    #[error("the account requires a two-step verification code")]
    MfaRequired,
    /// HTTP 429. `retry_after` is Garmin's `Retry-After` when it sent one.
    #[error("Garmin is rate limiting requests (HTTP 429){}", retry_suffix(.retry_after))]
    RateLimited { retry_after: Option<Duration> },
    /// HTTP 403, a Cloudflare page, a captcha, or every login strategy refused.
    /// Keep the saved tokens and try again later or from another network.
    #[error("Garmin refused the request: {0}")]
    Blocked(String),
    /// Garmin proved the login dead (refresh answered 400/401, or a second 401 after a
    /// refresh). Delete the saved tokens and sign in again.
    #[error("the Garmin session is no longer valid, sign in again: {0}")]
    SessionDead(String),
    /// Any other HTTP status. `body` is a short, redacted preview.
    #[error("Garmin answered HTTP {status}: {body}")]
    Http { status: u16, body: String },
    /// DNS, connect, TLS, or timeout, after the bounded retries.
    #[error("network error: {0}")]
    Network(String),
    /// The answer was not the expected JSON/HTML shape.
    #[error("unexpected answer from Garmin: {0}")]
    Decode(String),
    /// Reading or writing the token file failed.
    #[error("token file: {0}")]
    Io(#[from] std::io::Error),
    /// A caller-supplied argument is out of range (for example a month of 13).
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

fn retry_suffix(d: &Option<Duration>) -> String {
    match d {
        Some(d) => format!(", retry after {}s", d.as_secs()),
        None => String::new(),
    }
}

static JWT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+(\.[A-Za-z0-9_-]*)?").expect("valid regex"));
static BEARER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(bearer|basic|apikey)\s+[A-Za-z0-9._~+/=-]+").expect("valid regex"));
static SECRET_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)("?(?:access_token|refresh_token|password|ticket|serviceTicketId|jwt_web)"?\s*[:=]\s*"?)[^"&,\s}]+"#)
        .expect("valid regex")
});

/// Masks JWTs, auth header values and secret-looking key/value pairs, and trims to 200 chars.
pub(crate) fn redact_preview(text: &str) -> String {
    let t = JWT_RE.replace_all(text, "[redacted]");
    let t = BEARER_RE.replace_all(&t, "$1 [redacted]");
    let t = SECRET_KV_RE.replace_all(&t, "${1}[redacted]");
    let t = t.trim();
    let mut out: String = t.chars().take(200).collect();
    if t.chars().count() > 200 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::redact_preview;

    #[test]
    fn redacts_secrets() {
        let s = redact_preview(
            r#"{"access_token":"abc.def","x":1} Authorization: Bearer eyJhbGciOi.eyJzdWIi.sig ticket=ST-123"#,
        );
        assert!(!s.contains("abc.def"));
        assert!(!s.contains("eyJ"));
        assert!(!s.contains("ST-123"));
    }
}
