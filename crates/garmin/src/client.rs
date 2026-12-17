//! Rate-limit aware, auto-refreshing connectapi / Personal API client.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

use crate::auth::{Auth, native_headers};
use crate::error::{Error, Result, redact_preview};
use crate::http::{Fingerprint, HttpRequest, HttpResponse, Method, Transport};
use crate::tokens::{Tokens, now_unix};

/// Pacing and retry limits.
#[derive(Clone, Debug)]
pub struct ClientConfig {
    /// Minimum time between two requests from this client (default 500 ms).
    pub min_gap: Duration,
    /// Upper bound for one `Retry-After` / backoff wait (default 60 s).
    pub max_retry_wait: Duration,
    /// How many times one request is retried after HTTP 429 (default 2).
    pub max_rate_limit_retries: u32,
    /// How many times one request is retried after a network error (default 3).
    pub max_network_retries: u32,
    /// First backoff after a network error or a 429 without `Retry-After`; doubles each
    /// time, plus up to 1 s of jitter (default 2 s).
    pub backoff_base: Duration,
    /// Per-request timeout (default 30 s).
    pub timeout: Duration,
    /// Refresh when the access token expires within this margin (default 15 min, as Python).
    pub refresh_margin: Duration,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            min_gap: Duration::from_millis(500),
            max_retry_wait: Duration::from_secs(60),
            max_rate_limit_retries: 2,
            max_network_retries: 3,
            backoff_base: Duration::from_secs(2),
            timeout: Duration::from_secs(30),
            refresh_margin: Duration::from_secs(15 * 60),
        }
    }
}

/// Which server a request goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Api {
    /// `connectapi.garmin.com` with the DI bearer (or JWT_WEB cookie).
    Connect,
    /// `personal.connectapi.garmin.com` with the Personal API access token.
    Personal,
    /// `ghs.garmin.com` (ECG service): the same DI bearer as [`Api::Connect`], another host.
    Ghs,
}

impl Api {
    /// Which login the requests are authenticated with.
    fn auth(self) -> Api {
        match self {
            Api::Ghs => Api::Connect,
            other => other,
        }
    }
}

type TokensCallback = dyn Fn(&Tokens) + Send + Sync;

/// A Garmin Connect API client. Share it behind an `Arc`; all methods take `&self`.
///
/// * Refreshes the access token when it expires within [`ClientConfig::refresh_margin`], and
///   once more after a 401; every new token set is passed to the `on_tokens_changed`
///   callback, which should persist it.
/// * Waits [`ClientConfig::min_gap`] between requests, honours `Retry-After` on 429, and
///   retries network errors a bounded number of times.
pub struct Client {
    auth: Auth,
    api: Arc<dyn Transport>,
    config: ClientConfig,
    tokens: Mutex<Tokens>,
    last_request: Mutex<Option<Instant>>,
    on_tokens_changed: Box<TokensCallback>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("hosts", self.auth.hosts())
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Real Garmin hosts and default limits.
    pub fn new(
        tokens: Tokens,
        on_tokens_changed: impl Fn(&Tokens) + Send + Sync + 'static,
    ) -> Self {
        Self::with_options(
            tokens,
            on_tokens_changed,
            Auth::new(),
            ClientConfig::default(),
        )
    }

    /// Custom hosts/transports (via `auth`) and limits.
    pub fn with_options(
        tokens: Tokens,
        on_tokens_changed: impl Fn(&Tokens) + Send + Sync + 'static,
        auth: Auth,
        config: ClientConfig,
    ) -> Self {
        // Data calls go over plain HTTPS like Python's `_run_request` (requests, no impersonation).
        let api = auth
            .transports()
            .get(Fingerprint::Plain)
            .unwrap_or_else(|| Arc::new(crate::http::ReqwestTransport::new()));
        Self {
            auth,
            api,
            config,
            tokens: Mutex::new(tokens),
            last_request: Mutex::new(None),
            on_tokens_changed: Box::new(on_tokens_changed),
        }
    }

    /// A copy of the current tokens.
    pub async fn tokens(&self) -> Tokens {
        self.tokens.lock().await.clone()
    }

    /// Forces a refresh of the connectapi login now.
    pub async fn refresh(&self) -> Result<()> {
        let mut guard = self.tokens.lock().await;
        self.refresh_locked(&mut guard, Api::Connect).await
    }

    async fn refresh_locked(&self, tokens: &mut Tokens, api: Api) -> Result<()> {
        let new = match api {
            Api::Connect | Api::Ghs => self.auth.refresh(tokens).await?,
            Api::Personal => {
                let key = tokens
                    .personal
                    .as_ref()
                    .map(|p| p.api_key.clone())
                    .ok_or_else(|| {
                        Error::InvalidInput("these tokens hold no Personal API key".into())
                    })?;
                let personal = self.auth.exchange_api_key(&key).await?;
                Tokens {
                    personal: Some(personal),
                    ..tokens.clone()
                }
            }
        };
        *tokens = new;
        (self.on_tokens_changed)(tokens);
        Ok(())
    }

    /// The base URL and auth headers for `api`, refreshing first when the token is about
    /// to expire. Returns the access token used so a later 401 can tell whether another
    /// task already refreshed it.
    async fn credentials(&self, api: Api) -> Result<(String, Vec<(String, String)>, String)> {
        let mut guard = self.tokens.lock().await;
        let margin = self.config.refresh_margin.as_secs() as i64;
        let now = now_unix();
        let exp = match api {
            Api::Connect | Api::Ghs => {
                if !guard.has_session() {
                    return Err(Error::SessionDead(
                        "these tokens hold no connectapi login".into(),
                    ));
                }
                guard.session_expires_at()
            }
            Api::Personal => {
                if !guard.has_personal() {
                    return Err(Error::InvalidInput(
                        "these tokens hold no Personal API key".into(),
                    ));
                }
                if guard
                    .personal
                    .as_ref()
                    .is_some_and(|p| p.access_token.is_none())
                {
                    Some(0)
                } else {
                    guard.personal_expires_at()
                }
            }
        };
        if let Some(exp) = exp
            && now > exp - margin
        {
            let can_refresh = match api {
                Api::Connect | Api::Ghs => guard.di_refresh_token.is_some(),
                Api::Personal => true,
            };
            if can_refresh {
                match self.refresh_locked(&mut guard, api).await {
                    Ok(()) => {}
                    // A dead login is final; anything else (network, 429, 5xx) only matters
                    // once the old token has really expired.
                    Err(e @ Error::SessionDead(_)) => return Err(e),
                    Err(e) if now >= exp => return Err(e),
                    Err(_) => {}
                }
            }
        }
        Ok(self.headers_for(&guard, api))
    }

    fn headers_for(&self, t: &Tokens, api: Api) -> (String, Vec<(String, String)>, String) {
        let hosts = self.auth.hosts();
        match api {
            Api::Personal => {
                let token = t
                    .personal
                    .as_ref()
                    .and_then(|p| p.access_token.clone())
                    .unwrap_or_default();
                let headers = vec![
                    ("Authorization".into(), format!("Bearer {token}")),
                    ("Accept".into(), "application/json".into()),
                ];
                (hosts.personal_api.clone(), headers, token)
            }
            Api::Connect | Api::Ghs => {
                if let Some(di) = t.di_token.as_deref() {
                    let mut headers: Vec<(String, String)> = native_headers()
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect();
                    headers.push(("Authorization".into(), format!("Bearer {di}")));
                    headers.push(("Accept".into(), "application/json".into()));
                    (hosts.connectapi.clone(), headers, di.to_string())
                } else {
                    // JWT_WEB fallback headers (Python `get_api_headers`).
                    let jwt = t.jwt_web.clone().unwrap_or_default();
                    let headers = vec![
                        ("Accept".into(), "application/json".into()),
                        ("NK".into(), "NT".into()),
                        ("Origin".into(), hosts.connect.clone()),
                        ("Referer".into(), format!("{}/modern/", hosts.connect)),
                        ("DI-Backend".into(), hosts.connectapi_host()),
                        ("Cookie".into(), format!("JWT_WEB={jwt}")),
                    ];
                    (hosts.connectapi.clone(), headers, jwt)
                }
            }
        }
    }

    /// After a 401: refresh unless another task already replaced `used_token`.
    async fn refresh_after_401(&self, api: Api, used_token: &str) -> Result<()> {
        let mut guard = self.tokens.lock().await;
        let current = match api {
            Api::Connect | Api::Ghs => guard.di_token.clone().or_else(|| guard.jwt_web.clone()),
            Api::Personal => guard.personal.as_ref().and_then(|p| p.access_token.clone()),
        };
        if current.as_deref() != Some(used_token) {
            return Ok(());
        }
        self.refresh_locked(&mut guard, api).await
    }

    async fn pace(&self) {
        let mut last = self.last_request.lock().await;
        if let Some(prev) = *last {
            let ready = prev + self.config.min_gap;
            if ready > Instant::now() {
                tokio::time::sleep_until(ready).await;
            }
        }
        *last = Some(Instant::now());
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let exp = self
            .config
            .backoff_base
            .saturating_mul(1u32 << attempt.min(16));
        let jitter = if self.config.backoff_base.is_zero() {
            Duration::ZERO
        } else {
            Duration::from_millis(fastrand::u64(0..1000))
        };
        (exp + jitter).min(self.config.max_retry_wait)
    }

    /// Sends one API request and decodes the JSON answer (`Value::Null` for 204 / empty).
    ///
    /// `path` starts with `/` and may contain a query string; `query` is appended.
    pub(crate) async fn request(
        &self,
        api: Api,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Value> {
        let login = api.auth();
        let (mut base, mut auth_headers, mut used_token) = self.credentials(login).await?;
        if api == Api::Ghs {
            base = self.auth.hosts().ghs.clone();
        }
        let mut refreshed = false;
        let mut rate_limited = 0u32;
        let mut network_errors = 0u32;

        loop {
            let mut url = Url::parse(&format!("{base}{path}"))
                .map_err(|e| Error::InvalidInput(format!("bad URL path: {e}")))?;
            if !query.is_empty() {
                let mut q = url.query_pairs_mut();
                for (k, v) in query {
                    q.append_pair(k, v);
                }
            }
            let mut req = HttpRequest::new(method, url)
                .headers(auth_headers.clone())
                .timeout(self.config.timeout);
            if let Some(b) = body {
                req = req.json(b);
            }

            self.pace().await;
            let resp = match self.api.send(req).await {
                Ok(r) => r,
                Err(e) => {
                    if network_errors >= self.config.max_network_retries {
                        return Err(Error::Network(e.0));
                    }
                    tokio::time::sleep(self.backoff(network_errors)).await;
                    network_errors += 1;
                    continue;
                }
            };

            match resp.status {
                429 => {
                    if rate_limited >= self.config.max_rate_limit_retries {
                        return Err(Error::RateLimited {
                            retry_after: retry_after(&resp),
                        });
                    }
                    let wait = retry_after(&resp)
                        .unwrap_or_else(|| self.backoff(rate_limited))
                        .min(self.config.max_retry_wait);
                    tokio::time::sleep(wait).await;
                    rate_limited += 1;
                }
                401 => {
                    if refreshed {
                        return Err(Error::SessionDead(format!(
                            "HTTP 401 on {path} after a token refresh"
                        )));
                    }
                    refreshed = true;
                    self.refresh_after_401(login, &used_token).await?;
                    let guard = self.tokens.lock().await;
                    (base, auth_headers, used_token) = self.headers_for(&guard, login);
                    if api == Api::Ghs {
                        base = self.auth.hosts().ghs.clone();
                    }
                }
                403 => return Err(Error::Blocked(format!("HTTP 403 on {path}"))),
                204 => return Ok(Value::Null),
                s if (200..300).contains(&s) => {
                    if resp.body.iter().all(u8::is_ascii_whitespace) {
                        return Ok(Value::Null);
                    }
                    return serde_json::from_slice(&resp.body)
                        .map_err(|e| Error::Decode(format!("{path}: answer is not JSON ({e})")));
                }
                s => {
                    return Err(Error::Http {
                        status: s,
                        body: error_message(&resp),
                    });
                }
            }
        }
    }

    pub(crate) async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        self.request(Api::Connect, Method::Get, path, query, None)
            .await
    }
}

/// Python `_run_request` error text: `message`, `content`, or the first import failure.
fn error_message(resp: &HttpResponse) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(&resp.body) {
        let msg = v
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| v.get("content").and_then(Value::as_str))
            .or_else(|| {
                v.pointer("/detailedImportResult/failures/0/messages/0")
                    .and_then(Value::as_str)
            });
        if let Some(m) = msg {
            return redact_preview(m);
        }
    }
    redact_preview(&resp.text())
}

/// `Retry-After` as seconds or an HTTP date.
pub(crate) fn retry_after(resp: &HttpResponse) -> Option<Duration> {
    let v = resp.header("retry-after")?.trim();
    if let Ok(secs) = v.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = chrono::DateTime::parse_from_rfc2822(v).ok()?.timestamp();
    Some(Duration::from_secs((at - now_unix()).max(0) as u64))
}
