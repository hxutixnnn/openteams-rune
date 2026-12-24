//! Domain types. Wire shapes from Microsoft Teams are parsed into these at
//! the client boundary (`client.rs`) and never reach the views.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default, rename = "folderType")]
    pub folder_type: String,
    #[serde(default, rename = "isDeleted")]
    pub is_deleted: bool,
    /// Chat ids in folder order.
    pub chat_ids: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Importance {
    #[default]
    #[serde(rename = "")]
    Standard,
    #[serde(rename = "high")]
    Important,
    #[serde(rename = "urgent")]
    Urgent,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub unread: bool,
    #[serde(default)]
    pub unread_count: u32,
    /// Server timestamp string from the last message, shown as-is.
    pub ts: String,
    pub folder_id: Option<String>,
    pub members: Vec<Person>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub thread_type: String,
    #[serde(default)]
    pub team_name: String,
    #[serde(default)]
    pub last_id: String,
    #[serde(default)]
    pub last_sender: String,
    #[serde(default)]
    pub importance: Importance,
    #[serde(default)]
    pub unread_importance: Importance,
    #[serde(default)]
    pub last_urgent_acknowledged: bool,
    #[serde(default)]
    pub presence: String,
    #[serde(default)]
    pub typing: Option<String>,
    #[serde(default)]
    pub read_horizon: String,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Reaction {
    pub key: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SharedItem {
    pub kind: String,
    pub title: String,
    pub url: String,
    pub shared_by: String,
    pub shared_date: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub text: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Mention {
    pub name: String,
    pub mri: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ReplyRef {
    pub message_id: String,
    pub sender_id: String,
    pub time_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub url: String,
    pub kind: String,
    pub size: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Translation {
    pub body: String,
    pub subject: String,
    pub title: String,
    pub toggled: bool,
    pub detected_language_code: String,
    pub target_language_code: String,
    pub version: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_type: Option<String>,
    pub sender_name: String,
    pub sender_id: String,
    /// Raw Teams HTML. Parsed into blocks at render time by `html.rs`.
    pub html: String,
    /// Server arrival timestamp string, kept for mark-read and display.
    pub arrival: String,
    pub client_message_id: Option<String>,
    pub reactions: Vec<Reaction>,
    pub links: Vec<Link>,
    #[serde(default)]
    pub mentions_me: bool,
    #[serde(default)]
    pub mentions: Vec<Mention>,
    #[serde(default)]
    pub reply_to: Option<ReplyRef>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub delivery: String,
    #[serde(default)]
    pub compose_time: String,
    #[serde(default)]
    pub properties: Option<String>,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<Translation>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ChannelRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TeamSection {
    pub id: String,
    pub name: String,
    pub channels: Vec<ChannelRef>,
}


/// A signed-in Teams session, as handed off from the web sign-in page.
/// Stored as JSON in this app's own macOS Keychain item (unit 4).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub account_id: String,
    pub tenant_id: String,
    pub display_name: String,
    /// CSA base, validated as https://teams.cloud.microsoft/api/csa/{region}.
    pub csa_base: String,
    pub csa_token: String,
    pub csa_expiry: Option<String>,
    pub messaging_base: String,
    pub messaging_token: String,
    #[serde(default)]
    pub search_token: String,
    #[serde(default)]
    pub search_expiry: Option<String>,
    #[serde(default)]
    pub directory_token: String,
    #[serde(default)]
    pub directory_expiry: Option<String>,
    #[serde(default)]
    pub directory_base: String,
    #[serde(default)]
    pub graph_token: String,
    #[serde(default)]
    pub graph_expiry: Option<String>,
    pub refresh_token: String,
    pub client_id: String,
}

impl Session {
    pub fn is_signed_in(&self) -> bool {
        !self.csa_base.is_empty() && !self.csa_token.is_empty()
    }
}
