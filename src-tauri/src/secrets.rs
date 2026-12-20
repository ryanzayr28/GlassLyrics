//! The Spicy Lyrics API key lives in the Windows Credential Manager, never in settings.json, the cache or logs.

#[cfg(windows)]
mod imp {
    const SERVICE: &str = "GlassLyrics";
    const USER: &str = "spicy-lyrics-secret-key";

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, USER).map_err(|e| e.to_string())
    }
    pub fn load() -> Option<String> {
        entry().ok()?.get_password().ok().filter(|k| !k.trim().is_empty())
    }
    pub fn save(key: &str) -> Result<(), String> {
        entry()?.set_password(key).map_err(|e| format!("Could not store the key in Windows Credential Manager: {e}"))
    }
    pub fn delete() -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not remove the key from Windows Credential Manager: {e}")),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn load() -> Option<String> { None }
    pub fn save(_: &str) -> Result<(), String> { Err("Secure key storage is only available on Windows.".into()) }
    pub fn delete() -> Result<(), String> { Ok(()) }
}

pub use imp::{delete, load, save};
