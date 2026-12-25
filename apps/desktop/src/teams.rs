use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use opencode_kernel::Slot;
use rune::TextStyle;
use rune::{NativeView, Tx};

use teams_core::cache::Cache;
use teams_core::client::SkypeCred;
use teams_core::domain::Session;

use crate::App;

mod util;
mod images;
mod content;
mod message;
mod fixture;
mod lanes;
mod sync;
mod realtime;
mod controls;
mod chat_delete;
mod sections;
mod importance;
pub(crate) mod gif;
pub(crate) mod schedule;
pub(crate) mod reminders;
mod sidebar;
mod composer;
pub(crate) mod slash;
pub(crate) mod shortcuts;
pub(crate) mod formatting;
mod previews;
mod new_chat;
mod search;
mod saved;
mod translate;
mod own_status;
mod profile_card;
pub(crate) mod uploads;
mod inspector;
mod auth;
pub(crate) mod links;
mod watch;
mod priority;
mod block_contacts;
mod contacts;
mod activity;
mod calls;
mod chat_tabs;
mod profile_photo;
mod file_preview;
mod auto_start;
pub(crate) mod channels;
pub(crate) mod custom_emoji;

pub use util::*;
pub use images::*;
pub use content::*;
pub use message::*;
pub use fixture::*;
pub use lanes::*;
pub use sync::*;
pub use sidebar::*;
pub use controls::{is_chat_muted, is_chat_pinned, move_chat, neighbor, pin_rank, toggle_chat_mute, toggle_chat_pin};
pub use chat_delete::delete_chat;
pub(crate) use chat_delete::poll as delete_chat_poll;
pub(crate) use sections::{folder_id_for_session, move_chat_to_section, new_section_button, section_folders, section_header, section_menu};
pub use importance::{delivery_options, sidebar_importance};
pub use composer::*;
pub use new_chat::*;
pub use saved::{SAVED_OVERLAY_ID, close_saved, saved_dialog};
pub use contacts::{CONTACTS_OVERLAY_ID, close_contacts, contacts_dialog};
pub use activity::{ACTIVITY_OVERLAY_ID, close_activity, activity_dialog};
pub use calls::{CALLS_OVERLAY_ID, close_calls, calls_dialog};
pub use chat_tabs::{CHAT_TABS_OVERLAY_ID, chat_tabs_dialog, close_chat_tabs, header_add_tab};
pub use file_preview::{FILE_PREVIEW_OVERLAY_ID, close_file_preview, file_preview_dialog};
pub use channels::{CHANNEL_OVERLAY_ID, close_channel, channel_dialog};
pub use own_status::{STATUS_OVERLAY_ID, close_status, profile_button, status_dialog, status_banner};
pub use profile_card::{PROFILE_CARD_OVERLAY_ID, close_profile_card, profile_card_dialog};
pub use reminders::due_section as reminder_due_section;
pub use inspector::*;
pub use auth::*;
pub(crate) use links::inbound;

const BODY: TextStyle = TextStyle::new(13.0, 440.0).lh(16.0);

const BODY_MED: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);

const CAPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);

#[derive(Default)]
pub struct TeamsSlot {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub tx: Option<Sender<TeamsUpdate>>,
    pub rx: Option<Receiver<TeamsUpdate>>,
    pub inspector_tab: String,
    pub chat_by_session: HashMap<String, String>,
    selected_chat: Option<String>,
    generation: u64,
    history: Option<Receiver<String>>,
    pub shared_lines: HashMap<String, Vec<String>>,
    pub native: NativeView,
    pub next_renew_at: Option<Instant>,
    pub renewing: bool,
    pub auth_failed: bool,
    pub silent_tried: bool,
    pub silent_running: bool,
    pub signin_sheet: bool,
    pub signin_started: Option<Instant>,
    pub signin_timed_out: bool,
    pub just_signed_in: bool,
    pub image_state: Option<Arc<Mutex<ImageFetchState>>>,
    pub image_fetch_installed: bool,
    pub avatars_pumping: bool,
    pub recent_emoji: Vec<teams_core::recent_emoji::Entry>,
    pub lanes: teams_core::lanes::Lanes,
    realtime: realtime::Realtime,
    pub emoji_page: (String, usize),
    pub reply_to: Option<(String, teams_core::client::ReplyQuote)>,
    pub local_reactions: HashMap<(String, String), bool>,
    pub reaction_version: u64,
    pub editing: Option<(String, String, String, String)>,
    pub edited_text: HashMap<String, String>,
    pub deleted_ids: std::collections::HashSet<String>,
    pub restored_ids: std::collections::HashSet<String>,
    pub mention_index: usize,
    pub mention_dismissed: Option<usize>,
    pub search_query: rune::TextEdit,
    search: search::Search,
    links: links::Links,
    saved: saved::Saved,
    translate: translate::State,
    pub highlighted_message: Option<String>,
    pub unread_overrides: HashMap<String, usize>,
    pub unread_only: bool,
    pub unread_version: u64,
    pub inspector_visible: Option<bool>,
    controls: controls::State,
    sections: sections::State,
    importance: importance::State,
    gif: gif::State,
    schedule: schedule::State,
    reminders: reminders::State,
    drafts: HashMap<String, formatting::Draft>,
    formatting: formatting::State,
    slash: slash::State,
    previews: previews::State,
    pub active_draft_session: Option<String>,
    pub typing_cleared: std::collections::HashSet<String>,
    pub compact_density: bool,
    pub copied_message: Option<String>,
    pub sidebar_filter: rune::TextEdit,
    new_chat: Option<new_chat::NewChat>,
    status: own_status::State,
    profile_card: profile_card::State,
    left_chats: std::collections::HashSet<String>,
    hidden_chats: std::collections::HashSet<String>,
    pub badge_count: Option<usize>,
    watch: watch::State,
    priority: priority::State,
    blocked_contacts: block_contacts::State,
    contacts: contacts::State,
    activity: activity::State,
    calls: calls::State,
    chat_tabs: chat_tabs::State,
    profile_photo: profile_photo::State,
    file_preview: file_preview::State,
    auto_start_applied: Option<bool>,
    pub(super) channels: channels::State,
    custom_emoji: custom_emoji::State,
    uploads: HashMap<String, Vec<uploads::Upload>>,
    pub delete_chat: Option<(String, std::sync::mpsc::Receiver<Result<(), String>>)>,
}

impl TeamsSlot {
    pub fn message_deleted(&self, meta: &serde_json::Value) -> bool {
        let id = meta["messageId"].as_str().unwrap_or_default();
        (meta["deleted"] == true || self.deleted_ids.contains(id)) && !self.restored_ids.contains(id)
    }
}

pub struct ImageFetchState {
    pub session: Option<Session>,
    pub cache: Option<Cache>,
    pub cred: Option<SkypeCred>,
    pub scope: String,
    pub index: teams_core::avatars::AvatarIndex,
    pub claims: teams_core::avatars::Claims,
    pub queue: Vec<String>,
}

pub(crate) static TEAMS: Slot<TeamsSlot> = Slot::new();

pub const SIGNIN_OVERLAY_ID: &str = "dialog.teams_signin";

#[derive(Default)]
pub struct TeamsUpdate {
    generation: Option<u64>,
    target: Option<String>,
    pub json: String,
    pub shared: Option<(String, Vec<String>)>,
    pub session: Option<Session>,
    pub renew_failed: bool,
    pub avatars: Option<Vec<String>>,
    pub lane: Option<LaneKind>,
    pub catalog: bool,
    pub revert: Option<(String, teams_core::outbox::OutboxKind)>,
    pub confirmed: Option<(String, teams_core::outbox::OutboxKind)>,
    pub completed_write: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LaneKind {
    Sidebar,
    Messages,
    Reactions,
}

static ENABLED: OnceLock<bool> = OnceLock::new();

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        if crate::flag("--no-teams") {
            return false;
        }
        if crate::flag("--teams") {
            return true;
        }
        if let Ok(v) = std::env::var("OPENTEAMS_TEAMS") {
            if v == "1" || v.eq_ignore_ascii_case("true") {
                return true;
            }
        }
        std::env::args().next().is_some_and(|a| a.contains("openteams-rune"))
    })
}

pub fn inspector_open(s: &App) -> bool {
    enabled() && s.kernel.slots.get(&TEAMS).inspector_visible.unwrap_or_else(|| !crate::flag("--no-teams-inspector"))
}

pub fn toggle_inspector(s: &mut App, _tx: &mut Tx) {
    let open = inspector_open(s);
    s.kernel.slots.get_mut(&TEAMS).inspector_visible = Some(!open);
}
