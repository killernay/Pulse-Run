//! Token persistence, JSON-compatible with python-garminconnect's `garmin_tokens.json`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// One Garmin login.
///
/// The three `di_*` fields are exactly what python-garminconnect 0.3.x writes, and are always
/// serialized (as `null` when absent) so either program can read the other's file. The two
/// extra fields are skipped when empty and ignored by the Python loader:
/// * `jwt_web` — the `JWT_WEB` cookie, only set when the DI token exchange failed after a
///   successful SSO login (Python's last-resort fallback). It cannot be refreshed.
/// * `personal` — an official Garmin Personal API key and its current 24 h access token.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    #[serde(default)]
    pub di_token: Option<String>,
    #[serde(default)]
    pub di_refresh_token: Option<String>,
    #[serde(default)]
    pub di_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jwt_web: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<PersonalApiToken>,
}

/// A Garmin Personal API key (created at connect.garmin.com/app/settings/personalApiToken,
/// valid 30–365 days) and the access token it last bought (valid 24 h, no refresh token).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalApiToken {
    pub api_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

impl Tokens {
    /// Reads a token file. Like the Python loader, a directory (or a path not ending in
    /// `.json`) means `<dir>/garmin_tokens.json`.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let p = resolve_path(path.as_ref());
        let text = std::fs::read_to_string(&p)?;
        let t: Tokens = serde_json::from_str(&text).map_err(|e| Error::Decode(format!("token file is not valid JSON: {e}")))?;
        if !t.has_login() {
            return Err(Error::SessionDead("the token file holds no login".into()));
        }
        Ok(t)
    }

    /// Writes the token file atomically with mode 0600, creating parent directories (0700).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let p = resolve_path(path.as_ref());
        if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            create_private_dir(dir)?;
        }
        let tmp = p.with_extension("json.tmp");
        let json = serde_json::to_vec(self).map_err(|e| Error::Decode(e.to_string()))?;
        write_private(&tmp, &json)?;
        std::fs::rename(&tmp, &p)?;
        Ok(())
    }

    /// Serializes like the Python `dumps()` (plus the optional extra fields).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("tokens serialize")
    }

    pub fn from_json(s: &str) -> Result<Self> {
        serde_json::from_str(s).map_err(|e| Error::Decode(format!("tokens are not valid JSON: {e}")))
    }

    /// A Tokens value holding only a Personal API key.
    pub fn from_personal(p: PersonalApiToken) -> Self {
        Self { personal: Some(p), ..Self::default() }
    }

    /// True when the tokens can call connectapi (DI bearer or JWT_WEB cookie).
    pub fn has_session(&self) -> bool {
        self.di_token.as_deref().is_some_and(|t| !t.is_empty()) || self.jwt_web.as_deref().is_some_and(|t| !t.is_empty())
    }

    pub fn has_personal(&self) -> bool {
        self.personal.as_ref().is_some_and(|p| !p.api_key.is_empty())
    }

    pub fn has_login(&self) -> bool {
        self.has_session() || self.has_personal()
    }

    /// `exp` of the connectapi token (DI first, then JWT_WEB), unix seconds.
    pub fn session_expires_at(&self) -> Option<i64> {
        self.di_token.as_deref().or(self.jwt_web.as_deref()).and_then(jwt_exp)
    }

    /// Expiry of the Personal API access token, unix seconds.
    pub fn personal_expires_at(&self) -> Option<i64> {
        let p = self.personal.as_ref()?;
        p.expires_at.or_else(|| p.access_token.as_deref().and_then(jwt_exp))
    }
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("di_token", &self.di_token.as_ref().map(|_| "[redacted]"))
            .field("di_refresh_token", &self.di_refresh_token.as_ref().map(|_| "[redacted]"))
            .field("di_client_id", &self.di_client_id)
            .field("jwt_web", &self.jwt_web.as_ref().map(|_| "[redacted]"))
            .field("personal", &self.personal)
            .finish()
    }
}

impl std::fmt::Debug for PersonalApiToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonalApiToken")
            .field("api_key", &"[redacted]")
            .field("access_token", &self.access_token.as_ref().map(|_| "[redacted]"))
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

fn resolve_path(p: &Path) -> PathBuf {
    if p.is_dir() || p.extension().is_none_or(|e| e != "json") { p.join("garmin_tokens.json") } else { p.to_path_buf() }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    // The mode above only applies to newly created files; force it for a leftover tmp file.
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// Decodes the payload of a JWT without verifying it.
pub(crate) fn jwt_claims(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn jwt_exp(token: &str) -> Option<i64> {
    jwt_claims(token)?.get("exp")?.as_i64()
}

/// `client_id` claim of a DI access token (Python `_extract_client_id_from_jwt`).
pub(crate) fn jwt_client_id(token: &str) -> Option<String> {
    match jwt_claims(token)?.get("client_id")? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    }
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_file_shape_roundtrips() {
        let py = r#"{"di_token": "a.b.c", "di_refresh_token": "r", "di_client_id": "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2"}"#;
        let t = Tokens::from_json(py).unwrap();
        assert!(t.has_session());
        let v: serde_json::Value = serde_json::from_str(&t.to_json()).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["di_client_id", "di_refresh_token", "di_token"]);
    }

    #[test]
    fn empty_tokens_serialize_python_nulls() {
        let v: serde_json::Value = serde_json::from_str(&Tokens::default().to_json()).unwrap();
        assert!(v["di_token"].is_null() && v["di_refresh_token"].is_null() && v["di_client_id"].is_null());
    }

    #[cfg(unix)]
    #[test]
    fn save_is_0600_and_loads_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("garmin_tokens.json");
        let t = Tokens { di_token: Some("x.eyJleHAiOjF9.y".into()), ..Default::default() };
        t.save(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Tokens::load(&path).unwrap(), t);
        // A directory path resolves to <dir>/garmin_tokens.json like the Python loader.
        assert_eq!(Tokens::load(path.parent().unwrap()).unwrap(), t);
        assert_eq!(t.session_expires_at(), Some(1));
    }

    #[test]
    fn debug_redacts() {
        let t = Tokens { di_token: Some("secret-token".into()), ..Default::default() };
        assert!(!format!("{t:?}").contains("secret-token"));
    }
}
