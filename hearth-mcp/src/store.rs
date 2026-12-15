//! Sign-ins, kept in the macOS Keychain. One item per connector.

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const SERVICE: &str = "Hearth connectors";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    pub server_url: String,
    /// The `resource` the tokens were issued for (RFC 8707).
    pub resource: Option<String>,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: Option<u64>,
}

impl Credential {
    pub fn expires_soon(&self) -> bool {
        self.expires_at.map(|t| t <= now() + 60).unwrap_or(false)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load(id: &str) -> Result<Option<Credential>, String> {
    match security_framework::passwords::get_generic_password(SERVICE, id) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("The saved sign-in for {id} is unreadable: {e}")),
        Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
        Err(e) => Err(format!("Could not read the Keychain: {e}")),
    }
}

pub fn save(id: &str, cred: &Credential) -> Result<(), String> {
    let bytes = serde_json::to_vec(cred).map_err(|e| e.to_string())?;
    security_framework::passwords::set_generic_password(SERVICE, id, &bytes)
        .map_err(|e| format!("Could not save to the Keychain: {e}"))
}

pub fn delete(id: &str) -> Result<(), String> {
    match security_framework::passwords::delete_generic_password(SERVICE, id) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == -25300 => Ok(()),
        Err(e) => Err(format!(
            "Could not remove the sign-in from the Keychain: {e}"
        )),
    }
}

/// Held while refreshing, so two agents using the same connector don't both
/// refresh and invalidate each other's token.
pub fn lock(id: &str) -> Result<File, String> {
    let dir = hearth_home().join("locks");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = File::create(dir.join(format!("{id}.lock"))).map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}

pub fn hearth_home() -> PathBuf {
    if let Some(dir) = std::env::var_os("HEARTH_HOME") {
        return PathBuf::from(dir);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
        .join("Hearth")
}

/// Connector ids become Keychain account names and file names.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}
