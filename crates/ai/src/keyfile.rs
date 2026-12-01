//! The OpenRouter API key, stored like the Garmin tokens: a file in the app data dir with
//! mode 0600 (owner read/write only). The key is never logged.
//!
//! It used to live in the macOS Keychain. An unsigned (ad-hoc signed) app gets a new code
//! signature on every build, so macOS asked for the login password on every launch;
//! [`migrate_from_keychain`] moves an old Keychain entry to the file once.

use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::{Error, Result};

/// The legacy Keychain item (service, account).
const KEYCHAIN_SERVICE: &str = "th.pulserun.desktop";
const KEYCHAIN_ACCOUNT: &str = "openrouter";

fn io(e: std::io::Error) -> Error {
    Error::KeyFile(e.to_string())
}

/// The stored key, or `None` when there is none.
pub fn load(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(k) if !k.trim().is_empty() => Ok(Some(k.trim().to_owned())),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

/// Writes the key atomically with mode 0600.
pub fn save(path: &Path, key: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(io)?;
    f.write_all(key.as_bytes()).map_err(io)?;
    f.sync_all().map_err(io)?;
    fs::rename(&tmp, path).map_err(io)
}

/// Deletes the key; a missing key is not an error.
pub fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
        _ => Ok(()),
    }
}

/// One-time move of a key saved by an earlier version in the Keychain: only runs when the
/// file does not exist yet, so macOS asks for access at most this once. The Keychain item is
/// deleted afterwards (best effort).
pub fn migrate_from_keychain(path: &Path) -> Result<Option<String>> {
    if path.exists() {
        return load(path);
    }
    let Ok(entry) = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT) else {
        return Ok(None);
    };
    match entry.get_password() {
        Ok(k) if !k.trim().is_empty() => {
            save(path, k.trim())?;
            let _ = entry.delete_credential();
            Ok(Some(k.trim().to_owned()))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn save_load_delete_with_owner_only_mode() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("openrouter_key");
        assert_eq!(load(&p).unwrap(), None);
        save(&p, "sk-or-v1-abc").unwrap();
        assert_eq!(load(&p).unwrap().as_deref(), Some("sk-or-v1-abc"));
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        delete(&p).unwrap();
        delete(&p).unwrap();
        assert_eq!(load(&p).unwrap(), None);
    }
}
