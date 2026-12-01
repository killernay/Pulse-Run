//! A browser-like session for the SSO login: a serializable cookie jar plus redirect
//! following (python `requests.Session` behaviour), on top of a single-shot [`Transport`].

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::http::{Fingerprint, HttpRequest, HttpResponse, Method, Transport, TransportError};

const MAX_REDIRECTS: usize = 10;

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct CookieJar {
    cookies: Vec<Cookie>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    host_only: bool,
    path: String,
}

impl CookieJar {
    pub(crate) fn store(&mut self, url: &Url, set_cookie: &str) {
        let Some(host) = url.host_str() else { return };
        let mut parts = set_cookie.split(';');
        let Some((name, value)) = parts.next().and_then(|nv| nv.split_once('=')) else { return };
        let (name, value) = (name.trim().to_string(), value.trim().trim_matches('"').to_string());
        if name.is_empty() {
            return;
        }
        let mut domain = host.to_ascii_lowercase();
        let mut host_only = true;
        let mut path = default_path(url);
        let mut delete = false;
        for attr in parts {
            let (k, v) = attr.split_once('=').map_or((attr.trim(), ""), |(k, v)| (k.trim(), v.trim()));
            match k.to_ascii_lowercase().as_str() {
                "domain" if !v.is_empty() => {
                    let d = v.trim_start_matches('.').to_ascii_lowercase();
                    // Reject a Domain the request host is not inside (RFC 6265 §5.3 step 6).
                    if domain_match(&domain, &d) {
                        domain = d;
                        host_only = false;
                    } else {
                        return;
                    }
                }
                "path" if v.starts_with('/') => path = v.to_string(),
                "max-age" => delete |= v.parse::<i64>().is_ok_and(|n| n <= 0),
                "expires" => {
                    delete |= chrono::DateTime::parse_from_rfc2822(v)
                        .or_else(|_| chrono::DateTime::parse_from_str(v, "%a, %d-%b-%Y %H:%M:%S GMT"))
                        .is_ok_and(|t| t.timestamp() <= crate::tokens::now_unix());
                }
                _ => {}
            }
        }
        self.cookies.retain(|c| !(c.name == name && c.domain == domain && c.path == path));
        if !delete {
            self.cookies.push(Cookie { name, value, domain, host_only, path });
        }
    }

    pub(crate) fn header_for(&self, url: &Url) -> Option<String> {
        let host = url.host_str()?.to_ascii_lowercase();
        let path = url.path();
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|c| if c.host_only { c.domain == host } else { domain_match(&host, &c.domain) })
            .filter(|c| path_match(path, &c.path))
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.cookies.iter().find(|c| c.name == name).map(|c| c.value.as_str())
    }
}

fn domain_match(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
}

fn path_match(req: &str, cookie: &str) -> bool {
    req == cookie || (req.starts_with(cookie) && (cookie.ends_with('/') || req[cookie.len()..].starts_with('/')))
}

fn default_path(url: &Url) -> String {
    let p = url.path();
    match p.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => p[..i].to_string(),
    }
}

/// Cookie jar + redirects over one transport.
pub(crate) struct Session {
    transport: Arc<dyn Transport>,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) jar: CookieJar,
}

impl Session {
    pub(crate) fn new(transport: Arc<dyn Transport>, fingerprint: Fingerprint) -> Self {
        Self { transport, fingerprint, jar: CookieJar::default() }
    }

    pub(crate) fn with_jar(transport: Arc<dyn Transport>, fingerprint: Fingerprint, jar: CookieJar) -> Self {
        Self { transport, fingerprint, jar }
    }

    /// Sends `req`, storing cookies and following up to 10 redirects like `requests`.
    pub(crate) async fn send(&mut self, mut req: HttpRequest) -> Result<HttpResponse, TransportError> {
        for _ in 0..=MAX_REDIRECTS {
            if let Some(c) = self.jar.header_for(&req.url) {
                req.set_header("Cookie", c);
            } else {
                req.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("cookie"));
            }
            let mut resp = self.transport.send(req.clone()).await?;
            resp.url = req.url.clone();
            for sc in resp.header_all("set-cookie").map(str::to_owned).collect::<Vec<_>>() {
                self.jar.store(&req.url, &sc);
            }
            let next = match resp.status {
                301 | 302 | 303 | 307 | 308 => resp.header("location").and_then(|l| req.url.join(l).ok()),
                _ => None,
            };
            let Some(next) = next else { return Ok(resp) };
            // requests: 303 always becomes GET; 301/302 turn POST into GET; 307/308 keep both.
            if resp.status == 303 || (matches!(resp.status, 301 | 302) && req.method == Method::Post) {
                req.method = Method::Get;
                req.body = None;
                req.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("content-type"));
            }
            req.url = next;
        }
        Err(TransportError(format!("more than {MAX_REDIRECTS} redirects")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jar_scopes_by_domain_and_path() {
        let mut jar = CookieJar::default();
        let u = Url::parse("https://sso.garmin.com/sso/signin").unwrap();
        jar.store(&u, "SESSION=abc; Path=/; HttpOnly");
        jar.store(&u, "GLOBAL=1; Domain=.garmin.com; Path=/");
        jar.store(&u, "EVIL=1; Domain=example.com");
        assert_eq!(jar.header_for(&u).as_deref(), Some("SESSION=abc; GLOBAL=1"));
        let other = Url::parse("https://connect.garmin.com/app").unwrap();
        assert_eq!(jar.header_for(&other).as_deref(), Some("GLOBAL=1"));
        jar.store(&u, "SESSION=gone; Path=/; Max-Age=0");
        assert_eq!(jar.header_for(&u).as_deref(), Some("GLOBAL=1"));
    }
}
