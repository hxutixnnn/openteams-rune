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
    /// Chat ids in folder order.
    pub chat_ids: Vec<String>,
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
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Reaction {
    pub key: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub text: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    pub sender_name: String,
    pub sender_id: String,
    /// Raw Teams HTML. Parsed into blocks at render time by `html.rs`.
    pub html: String,
    /// Server arrival timestamp string, kept for mark-read and display.
    pub arrival: String,
    pub client_message_id: Option<String>,
    pub reactions: Vec<Reaction>,
    pub links: Vec<Link>,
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
    pub refresh_token: String,
    pub client_id: String,
}

impl Session {
    pub fn is_signed_in(&self) -> bool {
        !self.csa_base.is_empty() && !self.csa_token.is_empty()
    }
}
