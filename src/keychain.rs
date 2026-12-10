//! Session storage in this app's own macOS Keychain item. The session JSON
//! is the only secret stored; cache files never hold tokens.

use crate::domain::Session;

const SERVICE: &str = "OpenTeamsRune";
const ACCOUNT: &str = "session";

pub fn load_session() -> Option<Session> {
    #[cfg(target_os = "macos")]
    {
        let entry = keyring::Entry::new(SERVICE, ACCOUNT).ok()?;
        let text = entry.get_password().ok()?;
        serde_json::from_str(&text).ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn save_session(session: &Session) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let text = serde_json::to_string(session).map_err(|e| e.to_string())?;
        let entry = keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())?;
        entry.set_password(&text).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = session;
        Err("Keychain storage is macOS only in version 1".to_string())
    }
}

pub fn delete_session() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let entry = keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}
