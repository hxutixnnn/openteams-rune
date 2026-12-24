//! JSON envelope cache, mirroring the original app's ReadCache shape:
//! versioned envelopes partitioned by a digest of tenant plus account,
//! atomic writes, 0600 files under 0700 directories on Unix.
//!
//! `OPENTEAMS_RUNE_CACHE_DIR` overrides the partition directory. That is a
//! developer override for pointing a build at a chosen cache, nothing more.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::{Chat, Folder, Message};

pub fn digest_of(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            h.update(b"\n");
        }
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn override_dir() -> Option<PathBuf> {
    match std::env::var("OPENTEAMS_RUNE_CACHE_DIR") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => None,
    }
}

pub fn cache_root() -> PathBuf {
    if let Some(dir) = override_dir() {
        return dir;
    }
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Application Support/OpenTeamsRune/ReadCache")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home().join(".openteams-rune/ReadCache")
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    #[serde(rename = "accountID")]
    account_id: String,
    #[serde(rename = "tenantID")]
    tenant_id: String,
    payload: T,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PanePrefs {
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    pub inspector_width: f32,
    pub inspector_open: bool,
    #[serde(default)]
    pub pinned_chats: Vec<String>,
    #[serde(default)]
    pub collapsed_sections: Vec<String>,
    #[serde(default)]
    pub chat_order: Vec<String>,
    #[serde(default)]
    pub notifications_enabled: bool,
    #[serde(default)]
    pub inspector_tabs: Option<Vec<String>>,
    #[serde(default)]
    pub inspector_tab: String,
    #[serde(default)]
    pub view_sort: String,
    #[serde(default)]
    pub view_grouping: String,
    #[serde(default)]
    pub hide_muted: bool,
    #[serde(default)]
    pub hidden_chats: Vec<(String, String)>,
    #[serde(default)]
    pub archived_chats: Vec<String>,
    #[serde(default)]
    pub manual_unread: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    account_id: String,
    tenant_id: String,
}

impl Cache {
    pub fn for_session(account_id: &str, tenant_id: &str) -> Self {
        let dir = match override_dir() {
            Some(dir) => dir,
            None => cache_root().join(digest_of(&[tenant_id, account_id])),
        };
        Self {
            dir,
            account_id: account_id.to_string(),
            tenant_id: tenant_id.to_string(),
        }
    }

    /// Cache with no known account yet. Loads return empty until a session
    /// partition is chosen, so a signed-out start never shows stale strangers.
    pub fn unpartitioned() -> Self {
        Self {
            dir: match override_dir() {
                Some(dir) => dir,
                None => cache_root().join("unsigned"),
            },
            account_id: String::new(),
            tenant_id: String::new(),
        }
    }

    fn ensure_dir(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }

    fn write<T: Serialize>(&self, name: &str, payload: &T) -> Result<(), String> {
        self.ensure_dir()?;
        let env = Envelope {
            version: 1,
            account_id: self.account_id.clone(),
            tenant_id: self.tenant_id.clone(),
            payload,
        };
        let body = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
        let tmp = self.dir.join(format!("{name}.tmp"));
        let dst = self.dir.join(name);
        std::fs::write(&tmp, &body).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    }

    fn read<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Option<T> {
        let body = std::fs::read(self.dir.join(name)).ok()?;
        let env: Envelope<T> = serde_json::from_slice(&body).ok()?;
        if env.version != 1 {
            return None;
        }
        Some(env.payload)
    }

    pub fn save_chats(&self, chats: &[Chat]) -> Result<(), String> {
        self.write("chats.json", &chats.to_vec())
    }

    pub fn load_chats(&self) -> Vec<Chat> {
        self.read("chats.json").unwrap_or_default()
    }

    pub fn save_folders(&self, folders: &[Folder]) -> Result<(), String> {
        self.write("folders.json", &folders.to_vec())
    }

    pub fn load_folders(&self) -> Vec<Folder> {
        self.read("folders.json").unwrap_or_default()
    }

    fn messages_file(&self, chat_id: &str) -> String {
        format!("chat-{}.json", digest_of(&[chat_id]))
    }

    pub fn save_messages(&self, chat_id: &str, messages: &[Message]) -> Result<(), String> {
        self.write(&self.messages_file(chat_id), &messages.to_vec())
    }

    pub fn load_messages(&self, chat_id: &str) -> Vec<Message> {
        self.read(&self.messages_file(chat_id)).unwrap_or_default()
    }

    pub fn save_prefs(&self, prefs: &PanePrefs) -> Result<(), String> {
        self.write("prefs.json", prefs)
    }

    pub fn load_prefs(&self) -> Option<PanePrefs> {
        self.read("prefs.json")
    }

    pub fn save_json<T: Serialize>(&self, name: &str, payload: &T) -> Result<(), String> {
        self.write(name, payload)
    }

    pub fn load_json<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Option<T> {
        self.read(name)
    }

    fn images_dir(&self) -> PathBuf {
        self.dir.join("images")
    }

    pub fn image_path(&self, url: &str) -> PathBuf {
        self.images_dir().join(digest_of(&[url]))
    }

    pub fn load_image(&self, url: &str) -> Option<Vec<u8>> {
        std::fs::read(self.image_path(url)).ok()
    }

    pub fn save_image(&self, url: &str, bytes: &[u8]) -> Result<(), String> {
        let dir = self.images_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let tmp = dir.join(format!("{}.tmp", digest_of(&[url])));
        let dst = self.image_path(url);
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())
    }

    pub fn remove_image(&self, url: &str) {
        let _ = std::fs::remove_file(self.image_path(url));
    }
}
