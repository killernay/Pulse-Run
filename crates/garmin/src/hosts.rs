/// Base URLs. [`Hosts::garmin_com`] is the real service; [`Hosts::local`] points every host
/// at one fake server for tests.
#[derive(Clone, Debug)]
pub struct Hosts {
    /// `https://sso.garmin.com`
    pub sso: String,
    /// `https://connect.garmin.com`
    pub connect: String,
    /// `https://connectapi.garmin.com`
    pub connectapi: String,
    /// Full DI OAuth2 token URL (`https://diauth.garmin.com/di-oauth2-service/oauth/token`).
    pub di_token_url: String,
    /// `https://personal.connectapi.garmin.com`
    pub personal_api: String,
    /// `https://ghs.garmin.com` (the ECG service).
    pub ghs: String,
}

/// Python `DI_TOKEN_URL`.
pub const DI_TOKEN_URL: &str = "https://diauth.garmin.com/di-oauth2-service/oauth/token";

impl Hosts {
    pub fn garmin_com() -> Self {
        Self::for_domain("garmin.com")
    }

    /// Garmin China. As in python-garminconnect, the DI token host stays `diauth.garmin.com`.
    pub fn garmin_cn() -> Self {
        Self::for_domain("garmin.cn")
    }

    fn for_domain(domain: &str) -> Self {
        Self {
            sso: format!("https://sso.{domain}"),
            connect: format!("https://connect.{domain}"),
            connectapi: format!("https://connectapi.{domain}"),
            di_token_url: DI_TOKEN_URL.into(),
            personal_api: "https://personal.connectapi.garmin.com".into(),
            ghs: format!("https://ghs.{domain}"),
        }
    }

    /// Every host on one base URL (e.g. a wiremock server).
    pub fn local(base: &str) -> Self {
        let b = base.trim_end_matches('/');
        Self {
            sso: b.into(),
            connect: b.into(),
            connectapi: b.into(),
            di_token_url: format!("{b}/di-oauth2-service/oauth/token"),
            personal_api: b.into(),
            ghs: b.into(),
        }
    }

    /// `connectapi.<domain>` for the `DI-Backend` header of JWT_WEB requests.
    pub(crate) fn connectapi_host(&self) -> String {
        url::Url::parse(&self.connectapi)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| "connectapi.garmin.com".into())
    }
}

impl Default for Hosts {
    fn default() -> Self {
        Self::garmin_com()
    }
}
