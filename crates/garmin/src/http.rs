//! The HTTP seam.
//!
//! Every request this crate sends goes through [`Transport`], a one-method trait that sends
//! exactly one request and never follows redirects or stores cookies. Cookies and redirects
//! for the SSO login are handled one level up (see `session.rs`), so a transport stays
//! trivial to implement and the login state can be serialized between two user actions.
//!
//! [`Transports`] picks a transport per [`Fingerprint`]. The default build only has
//! [`Fingerprint::Plain`] (reqwest + rustls). With the `impersonate` cargo feature the
//! browser fingerprints are served by `wreq`, which emulates the TLS/HTTP2 handshake of
//! real browsers the way Python's `curl_cffi` does for python-garminconnect.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

/// A boxed future, so [`Transport`] stays object safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// HTTP method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
        }
    }
}

/// One outgoing request.
#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub method: Method,
    pub url: Url,
    /// Header name/value pairs, sent in order.
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub timeout: Duration,
}

impl HttpRequest {
    pub fn new(method: Method, url: Url) -> Self {
        Self { method, url, headers: Vec::new(), body: None, timeout: Duration::from_secs(30) }
    }

    /// Sets a header, replacing any earlier value with the same (case-insensitive) name.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_header(name, value);
        self
    }

    pub fn set_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        self.headers.push((name, value.into()));
    }

    pub fn headers<I, K, V>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        for (k, v) in headers {
            self.set_header(k, v);
        }
        self
    }

    /// Appends query pairs to the URL.
    pub fn query<I, K, V>(mut self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        {
            let mut q = self.url.query_pairs_mut();
            for (k, v) in pairs {
                q.append_pair(k.as_ref(), v.as_ref());
            }
        }
        self
    }

    /// JSON body; sets `Content-Type: application/json` unless already set.
    pub fn json<T: Serialize + ?Sized>(mut self, body: &T) -> Self {
        // Serializing an in-memory value to a Vec cannot fail for the types used here
        // (maps with string keys); an error would be a programming bug.
        self.body = Some(serde_json::to_vec(body).expect("JSON body serializes"));
        if self.header_value("content-type").is_none() {
            self.set_header("Content-Type", "application/json");
        }
        self
    }

    /// `application/x-www-form-urlencoded` body.
    pub fn form<I, K, V>(mut self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        let mut s = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            s.append_pair(k.as_ref(), v.as_ref());
        }
        self.body = Some(s.finish().into_bytes());
        if self.header_value("content-type").is_none() {
            self.set_header("Content-Type", "application/x-www-form-urlencoded");
        }
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// One response. Header names are lower case.
#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The URL that produced this response (after redirects when a session followed them).
    pub url: Url,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn header_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.body)
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// A transport-level failure: DNS, connect, TLS, timeout, broken body.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

/// Sends exactly one request. Implementations must not follow redirects and must not keep
/// cookies; both are handled by the caller.
pub trait Transport: Send + Sync {
    fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>>;
}

/// The client fingerprint a login step asks for. Python's garminconnect rotates curl_cffi
/// impersonation profiles because Cloudflare puts each TLS fingerprint in its own
/// rate-limit bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Fingerprint {
    /// No impersonation (reqwest + rustls).
    Plain,
    SafariIos,
    Safari,
    Chrome,
    Edge,
}

type Factory = dyn Fn(Fingerprint) -> Option<Arc<dyn Transport>> + Send + Sync;

/// Chooses a [`Transport`] for each [`Fingerprint`]; `None` means "not available in this
/// build", and login strategies that need it are skipped.
#[derive(Clone)]
pub struct Transports(Arc<Factory>);

impl Transports {
    /// reqwest for `Plain`; `wreq` browser emulation for the others when the `impersonate`
    /// feature is enabled.
    pub fn platform_default() -> Self {
        let plain: Arc<dyn Transport> = Arc::new(ReqwestTransport::new());
        Self(Arc::new(move |fp| match fp {
            Fingerprint::Plain => Some(plain.clone()),
            #[cfg(feature = "impersonate")]
            other => crate::impersonate::WreqTransport::new(other).map(|t| Arc::new(t) as Arc<dyn Transport>),
            #[cfg(not(feature = "impersonate"))]
            _ => None,
        }))
    }

    /// Plain reqwest only, even when `impersonate` is compiled in (used by tests).
    pub fn plain_only() -> Self {
        let plain: Arc<dyn Transport> = Arc::new(ReqwestTransport::new());
        Self(Arc::new(move |fp| (fp == Fingerprint::Plain).then(|| plain.clone())))
    }

    /// A custom factory, e.g. a recording fake in tests.
    pub fn custom(f: impl Fn(Fingerprint) -> Option<Arc<dyn Transport>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub fn get(&self, fp: Fingerprint) -> Option<Arc<dyn Transport>> {
        (self.0)(fp)
    }

    /// The requested fingerprint, or plain when the build lacks it.
    pub(crate) fn get_or_plain(&self, fp: Fingerprint) -> Option<(Fingerprint, Arc<dyn Transport>)> {
        self.get(fp).map(|t| (fp, t)).or_else(|| self.get(Fingerprint::Plain).map(|t| (Fingerprint::Plain, t)))
    }
}

impl Default for Transports {
    fn default() -> Self {
        Self::platform_default()
    }
}

impl std::fmt::Debug for Transports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Transports(..)")
    }
}

/// reqwest + rustls, no redirects, no cookie store.
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            // Only fails when the TLS backend cannot initialise, which is unrecoverable.
            .expect("reqwest client builds");
        Self { client }
    }
}

impl Default for ReqwestTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for ReqwestTransport {
    fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let method = match req.method {
                Method::Get => reqwest::Method::GET,
                Method::Post => reqwest::Method::POST,
                Method::Put => reqwest::Method::PUT,
                Method::Delete => reqwest::Method::DELETE,
            };
            let mut rb = self.client.request(method, req.url.clone()).timeout(req.timeout);
            for (k, v) in &req.headers {
                rb = rb.header(k.as_str(), v.as_str());
            }
            if let Some(body) = req.body {
                rb = rb.body(body);
            }
            let resp = rb.send().await.map_err(|e| TransportError(describe_reqwest(&e)))?;
            let status = resp.status().as_u16();
            let url = resp.url().clone();
            let headers = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_ascii_lowercase(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                .collect();
            let body = resp.bytes().await.map_err(|e| TransportError(describe_reqwest(&e)))?.to_vec();
            Ok(HttpResponse { status, headers, body, url })
        })
    }
}

/// reqwest errors print the URL, which may carry a service ticket; keep only the kind.
fn describe_reqwest(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connection failed"
    } else if e.is_body() || e.is_decode() {
        "broken response body"
    } else if e.is_request() {
        "request failed"
    } else {
        "HTTP error"
    };
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
    let mut detail = String::new();
    while let Some(s) = src {
        detail = s.to_string();
        src = s.source();
    }
    if detail.is_empty() { kind.to_string() } else { format!("{kind}: {detail}") }
}
