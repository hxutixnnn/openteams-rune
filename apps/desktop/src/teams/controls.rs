use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_i18n::t;
use rune::Tx;
use serde_json::Value;
use teams_core::client::{pins::{self, Pins}, search::Hit};
use teams_core::lanes::{ChatSetting, ChatSettings, ReadOutcome, chat_settings, set_chat_setting};

use super::{TEAMS, lanes::synthetic_teams_dir, util::{message_id_for, session_id_for}};
use crate::App;

enum Change {
    Order(Vec<String>),
    Muted(String, bool),
}

struct PinTask {
    writing: bool,
    rx: Receiver<Result<Pins, String>>,
}

#[derive(Default)]
pub(super) struct State {
    settings: ChatSettings,
    confirmed_mutes: HashMap<String, bool>,
    read: Option<Receiver<ChatSettings>>,
    write: Option<Receiver<Result<Change, String>>>,
    pins: Option<Pins>,
    thread: Option<PinTask>,
    refresh: Option<Instant>,
    mark_all: Option<Receiver<Vec<ReadOutcome>>>,
    pub incoming: Vec<(String, String, String, String, String, String)>,
    notified: HashMap<String, String>,
}

impl State {
    pub fn refresh_pins(&mut self) {
        self.refresh = None;
    }

    fn update_pins(&mut self, mut pins: Pins) {
        if let Some(previous) = &self.pins && previous.chat == pins.chat
            && previous.ids.first() == pins.ids.first() && pins.actor.is_none() {
            pins.actor.clone_from(&previous.actor);
        }
        self.pins = Some(pins);
    }
}

pub fn pin_rank(s: &App, sid: &str) -> Option<usize> {
    let slot = s.kernel.slots.get(&TEAMS);
    let chat = slot.chat_by_session.get(sid)?;
    slot.controls.settings.pinned.as_ref()?.iter().position(|id| id == chat)
}

pub fn is_chat_pinned(s: &App, sid: &str) -> bool {
    if s.kernel.slots.get(&TEAMS).controls.settings.pinned.is_some() { return pin_rank(s, sid).is_some(); }
    s.fixture_run.fixture["teams"]["chats"][sid]["pinned"] == true
}

pub fn is_chat_muted(s: &App, sid: &str) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    if let Some(chat) = slot.chat_by_session.get(sid) {
        if let Some(value) = slot.controls.confirmed_mutes.get(chat) { return *value; }
        if let Some(muted) = &slot.controls.settings.muted { return muted.contains(chat); }
    }
    s.fixture_run.fixture["teams"]["chats"][sid]["muted"] == true
}

pub fn neighbor(s: &App, sid: &str, up: bool) -> Option<String> {
    let index = pin_rank(s, sid)?;
    let slot = s.kernel.slots.get(&TEAMS);
    let pinned = slot.controls.settings.pinned.as_ref()?;
    let known = |chat: &&String| slot.chat_by_session.contains_key(&session_id_for(chat));
    if up { pinned[..index].iter().rev().find(known).cloned() }
    else { pinned[index + 1..].iter().find(known).cloned() }
}

pub fn move_chat(s: &mut App, sid: &str, up: bool) {
    if let Some(neighbor) = neighbor(s, sid, up) {
        change(s, sid, ChatSetting::Move { neighbor, up });
    }
}

pub fn toggle_chat_pin(s: &mut App, sid: &str) {
    change(s, sid, ChatSetting::Pin(!is_chat_pinned(s, sid)));
}

pub fn toggle_chat_mute(s: &mut App, sid: &str) {
    change(s, sid, ChatSetting::Mute(!is_chat_muted(s, sid)));
}

const MARK_ALL_FAILED: &str = "We couldn't mark all as read.";

pub fn mark_all_read(s: &mut App) {
    if s.kernel.slots.get(&TEAMS).controls.mark_all.is_some() {
        crate::status_toast::fail(s, "Wait for the previous mark all as read to finish.", "");
        return;
    }
    let send_receipts = s.settings.teams_read_receipts;
    let Some(session) = s.kernel.slots.get(&TEAMS).session.clone() else { return };
    let Some(cache) = s.kernel.slots.get(&TEAMS).cache.clone() else { return };
    let chats: Vec<String> = s.sessions.iter()
        .filter(|info| super::sidebar::unread_count(s, &info.id.to_string()) > 0)
        .filter_map(|info| s.kernel.slots.get(&TEAMS).chat_by_session.get(&info.id.to_string()).cloned())
        .collect();
    if chats.is_empty() { return; }
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    s.kernel.slots.get_mut(&TEAMS).controls.mark_all = Some(rx);
    std::thread::spawn(move || {
        let _ = send.send(teams_core::lanes::mark_all_read(&session, &cache, &chats, dir.as_deref(), send_receipts));
    });
}

fn change(s: &mut App, sid: &str, setting: ChatSetting) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(session), Some(chat)) = (slot.session.clone(), slot.chat_by_session.get(sid).cloned()) else { return };
    if slot.controls.write.is_some() {
        crate::status_toast::fail(s, "Wait for the previous chat change to finish.", "");
        return;
    }
    if slot.controls.read.take().is_some() {
        slot.lanes.settings.finish();
        slot.lanes.settings.force();
    }
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    slot.controls.write = Some(rx);
    std::thread::spawn(move || {
        let result = set_chat_setting(&session, &chat, &setting, dir.as_deref()).and_then(|order| match (setting, order) {
            (ChatSetting::Mute(value), _) => Ok(Change::Muted(chat, value)),
            (_, Some(ids)) => Ok(Change::Order(ids)),
            _ => Err("Missing pinned order".into()),
        });
        let _ = send.send(result);
    });
}

pub(super) fn is_message_pinned(s: &App, meta: &Value) -> bool {
    if let Some(pins) = &s.kernel.slots.get(&TEAMS).controls.pins && meta["chatId"] == pins.chat {
        return pins.ids.iter().any(|id| meta["messageId"] == *id);
    }
    meta["pinned"] == true
}

fn start_pins(slot: &mut super::TeamsSlot, chat: String, action: Option<(String, bool)>) {
    let (Some(session), Some(cache)) = (slot.session.clone(), slot.cache.clone()) else { return };
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    let state = &mut slot.controls;
    state.refresh = Some(Instant::now() + Duration::from_secs(90));
    if action.is_none() && dir.as_ref().is_some_and(|d| !d.join("thread-pins.json").exists()) { return; }
    state.thread = Some(PinTask { writing: action.is_some(), rx });
    std::thread::spawn(move || {
        let change = action.as_ref().map(|(id, pin)| (id.as_str(), *pin));
        let _ = send.send(pins::sync(&session, &chat, &cache, change, dir.as_deref()));
    });
}

pub(super) fn set_pin(s: &mut App, sid: &str, id: String, pin: bool) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(chat) = slot.chat_by_session.get(sid).cloned() else { return };
    if slot.controls.thread.as_ref().is_some_and(|task| task.writing) {
        crate::status_toast::fail(s, "Wait for the previous pin change to finish.", "");
        return;
    }
    start_pins(slot, chat, Some((id, pin)));
}

pub(super) fn pinned_message(s: &App, sid: &str) -> Option<(Hit, String)> {
    let slot = s.kernel.slots.get(&TEAMS);
    let chat = slot.chat_by_session.get(sid)?;
    let pins = slot.controls.pins.as_ref().filter(|pins| &pins.chat == chat);
    let ids = if let Some(pins) = pins {
        pins.ids.clone()
    } else {
        s.transcripts.get(sid)?.messages.iter().rev().filter_map(|item| {
            let row = match item {
                opencode_kit::model::Message::User { id, .. } => id.as_str(),
                opencode_kit::model::Message::Assistant(a) => a.id.as_str(),
                _ => return None,
            };
            let meta = &s.fixture_run.fixture["teams"]["messages"][row];
            (meta["pinned"] == true).then(|| meta["messageId"].as_str().map(str::to_owned)).flatten()
        }).collect()
    };
    let valid = |id: &&String| !slot.message_deleted(&s.fixture_run.fixture["teams"]["messages"][message_id_for(chat, id)]);
    let mut visible = ids.iter().filter(valid);
    let id = visible.next()?;
    let count = visible.count() + 1;
    let meta = &s.fixture_run.fixture["teams"]["messages"][message_id_for(chat, id)];
    let target = pins.and_then(|p| p.target.as_ref()).filter(|m| &m.id == id);
    let actor = pins.filter(|p| p.ids.first() == Some(id)).and_then(|p| p.actor.as_deref()).or_else(|| meta["pinActor"].as_str());
    let sender = meta["sender"].as_str().or_else(|| target.map(|m| m.sender_name.as_str())).unwrap_or_default();
    let preview = meta["preview"].as_str().map(str::to_owned).or_else(|| target.map(super::util::message_text))
        .unwrap_or_else(|| t!("rune.teams.jumpToPinned").into());
    let attribution = actor.map(|who| format!(" · {}", t!("rune.teams.pinnedBy", name = who))).unwrap_or_default();
    let label = format!("Pinned ({count}){attribution} · {sender}: {preview}");
    let hit = Hit { chat: chat.clone(), id: id.clone(), title: String::new(), sender: sender.into(), preview };
    Some((hit, label))
}

pub(super) fn jump(s: &mut App, tx: &mut Tx, hit: &Hit) {
    let sid = session_id_for(&hit.chat);
    if s.active_session_id() != Some(&sid) { return; }
    let mid = message_id_for(&hit.chat, &hit.id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if s.transcripts.get(&sid).is_some_and(|t| t.messages.iter().any(|item| match item {
        opencode_kit::model::Message::User { id, .. } => id.as_str() == mid,
        opencode_kit::model::Message::Assistant(a) => a.id.as_str() == mid,
        _ => false,
    })) {
        slot.highlighted_message = Some(mid.clone());
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        crate::plugin_host::services::timeline::scroll_to_message(s, sid, mid, true, tx);
    } else if let Some(message) = slot.controls.pins.as_ref().and_then(|pins| pins.target.clone())
        .filter(|m| m.chat_id == hit.chat && m.id == hit.id) {
        if let Err(error) = super::search::reveal(s, tx, hit, message) { crate::status_toast::fail(s, &error, ""); }
    } else {
        slot.controls.refresh_pins();
        crate::status_toast::fail(s, "Could not open this pinned message.", "");
    }
}

fn notify(s: &mut App) {
    let incoming = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if slot.controls.incoming.is_empty() { return; }
        let incoming = std::mem::take(&mut slot.controls.incoming);
        if slot.controls.read.is_some() || slot.controls.write.is_some() || slot.controls.settings.muted.is_none() { return; }
        incoming
    };
    for (chat, id, mut sender, sender_id, mut preview, kind) in incoming {
        let sid = session_id_for(&chat);
        if is_chat_muted(s, &sid) || !s.settings.teams_notify { continue; }
        let allowed = match kind.as_str() {
            "mention" | "reply" => s.settings.teams_notify_mentions,
            "reaction" => s.settings.teams_notify_reactions,
            "channel" => s.settings.teams_notify_channels,
            _ => true,
        };
        if !allowed { continue; }
        if super::block_contacts::is_blocked(s, &sender_id) { continue; }
        if super::own_status::is_dnd(s) && !super::priority::is_priority(s, &sender_id) { continue; }
        if s.kernel.slots.get_mut(&TEAMS).controls.notified.insert(chat.clone(), id.clone()).as_ref() == Some(&id) { continue; }
        let mid = message_id_for(&chat, &id);
        if sender.is_empty() || preview.is_empty() {
            let meta = &s.fixture_run.fixture["teams"]["messages"][&mid];
            if sender.is_empty() { sender = meta["sender"].as_str().unwrap_or(t!("rune.teams.someone")).to_owned(); }
            if preview.is_empty() { preview = meta["preview"].as_str().unwrap_or_default().to_owned(); }
        }
        let chat_title = s.sessions.iter().find(|info| info.id.as_str() == sid)
            .map_or_else(|| "Teams".to_owned(), |info| info.title.to_string());
        let title = format!("Teams · {chat_title}");
        let body = if s.settings.teams_notify_preview && !preview.is_empty() {
            format!("{sender}: {preview}")
        } else {
            t!("rune.teams.newMessage").into()
        };
        let sound = s.settings.teams_notify_sound;
        if synthetic_teams_dir().is_some() {
            if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
                teams_core::client::record_notification(&path, &chat, &id, &title, &body, sound);
            }
        } else if !crate::windows::app_focused(s) {
            teams_core::notify::post(&title, &body, &chat, &mid, sound);
        }
    }
}

fn completed<T>(rx: &Receiver<T>) -> Option<Result<T, String>> {
    match rx.try_recv() {
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("Teams request interrupted.".into())),
        Ok(value) => Some(Ok(value)),
    }
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() { return false; }
    let state = &mut slot.controls;
    let mut changed = false;
    let mut error = None;
    if let Some(result) = state.read.as_ref().and_then(completed) {
        state.read = None;
        slot.lanes.settings.finish();
        if let Ok(settings) = result {
            if settings.muted.is_some() {
                state.settings.muted = settings.muted;
                state.confirmed_mutes.clear();
                changed = true;
            }
            if settings.pinned.is_some() { state.settings.pinned = settings.pinned; changed = true; }
        }
    }
    if let Some(result) = state.write.as_ref().and_then(completed) {
        state.write = None;
        match result.and_then(|r| r) {
            Ok(Change::Order(ids)) => state.settings.pinned = Some(ids),
            Ok(Change::Muted(chat, value)) => { state.confirmed_mutes.insert(chat, value); }
            Err(_) => error = Some("Teams did not confirm the chat change.".to_string()),
        }
        changed = true;
    }
    if let Some(result) = state.mark_all.as_ref().and_then(completed) {
        state.mark_all = None;
        match result {
            Ok(outcomes) => {
                let mut cleared = false;
                let mut failed = false;
                for outcome in outcomes {
                    match outcome {
                        ReadOutcome::Read(chat) => {
                            slot.unread_overrides.insert(session_id_for(&chat), 0);
                            slot.importance.read(&chat, super::importance::now());
                            cleared = true;
                        }
                        ReadOutcome::Skipped(_) | ReadOutcome::Failed(_) => failed = true,
                    }
                }
                if failed { error = Some(MARK_ALL_FAILED.to_string()); }
                if cleared { changed = true; }
            }
            Err(_) => error = Some(MARK_ALL_FAILED.to_string()),
        }
    }
    if let Some(task) = &state.thread && let Some(result) = completed(&task.rx) {
        let writing = task.writing;
        state.thread = None;
        match result.and_then(|r| r) {
            Ok(pins) if Some(&pins.chat) == slot.selected_chat.as_ref() => {
                state.update_pins(pins);
                changed = true;
            }
            Err(e) if writing => error = Some(e),
            _ => {}
        }
    }
    if state.write.is_none() && slot.lanes.settings.due(true) && let Some(session) = slot.session.clone() {
        slot.lanes.settings.start();
        let dir = synthetic_teams_dir();
        let (send, rx) = channel();
        state.read = Some(rx);
        std::thread::spawn(move || { let _ = send.send(chat_settings(&session, dir.as_deref())); });
    }
    if state.thread.is_none() && state.refresh.is_none_or(|t| t <= Instant::now())
        && let Some(chat) = slot.selected_chat.clone() {
        start_pins(slot, chat, None);
    }
    if slot.controls.write.is_some() || slot.controls.read.is_some() || slot.controls.thread.is_some()
        || slot.controls.mark_all.is_some() {
        tx.wake_after(Duration::from_millis(40));
    }
    if changed {
        slot.unread_version = slot.unread_version.wrapping_add(1);
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
    if let Some(error) = &error { crate::status_toast::fail(s, error, ""); }
    notify(s);
    changed || error.is_some()
}
