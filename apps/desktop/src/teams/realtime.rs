use std::collections::HashMap;
use std::time::{Duration, Instant};

use rune::Tx;
use teams_core::client::realtime::{Event, Listener, start};
use teams_core::domain::Session;

use super::lanes::synthetic_teams_dir;
use super::util::session_id_for;
use super::TeamsSlot;

#[derive(Default)]
pub(super) struct Realtime {
    listener: Option<Listener>,
    pub connected: bool,
    typing: HashMap<String, (String, Instant)>,
    read: HashMap<String, u64>,
}

impl Realtime {
    pub fn endpoint(&self) -> Option<String> {
        self.listener.as_ref().map(|listener| listener.endpoint.clone())
    }

    pub fn connect(&mut self, session: &Session) {
        self.listener = start(session.clone(), synthetic_teams_dir().as_deref());
        self.connected = false;
    }

    pub fn typing(&self, sid: &str) -> Option<&str> {
        self.typing.get(sid).map(|(name, _)| name.as_str())
    }

    pub fn seen(&self, sid: &str, at: u64) -> bool {
        at > 0 && self.read.get(sid).is_some_and(|through| *through >= at)
    }
}

pub(super) fn poll(slot: &mut TeamsSlot, tx: &mut Tx) -> bool {
    let live = &mut slot.realtime;
    let Some(listener) = &live.listener else { return false };
    tx.wake_after(Duration::from_millis(80));
    let before = live.typing.len();
    live.typing.retain(|_, (_, until)| *until > Instant::now());
    let mut changed = before != live.typing.len();
    for event in listener.events.try_iter().take(256) {
        let chat = match event {
            Event::Connected => {
                live.connected = true;
                slot.controls.refresh_pins();
                slot.schedule.refresh();
                None
            }
            Event::Drafts => {
                slot.schedule.refresh();
                continue;
            }
            Event::DeliveredDraft { chat, id } => {
                slot.schedule.delivered(&chat, &id);
                changed = true;
                Some(chat)
            }
            Event::Disconnected => {
                if !live.connected { continue; }
                live.connected = false;
                live.typing.clear();
                changed = true;
                None
            }
            Event::Typing { chat, who } => {
                let sid = session_id_for(&chat);
                if let Some(name) = who {
                    slot.typing_cleared.remove(&sid);
                    live.typing.insert(sid, (name, Instant::now() + Duration::from_secs(5)));
                } else {
                    live.typing.remove(&sid);
                }
                changed = true;
                continue;
            }
            Event::Read { chat, through } => {
                let current = live.read.entry(session_id_for(&chat)).or_default();
                if through > *current {
                    *current = through;
                    slot.reaction_version = slot.reaction_version.wrapping_add(1);
                    changed = true;
                }
                continue;
            }
            Event::Refresh(Some(id)) if id == teams_core::client::saved::STREAM => {
                slot.saved.refresh_due = None;
                continue;
            }
            Event::Settings => {
                slot.lanes.settings.force();
                continue;
            }
            Event::Thread(chat) => {
                slot.lanes.settings.force();
                if chat.is_none() || chat == slot.selected_chat { slot.controls.refresh_pins(); }
                chat
            }
            Event::Incoming { chat, id, sender, sender_id, preview, kind } => {
                if !id.is_empty() && slot.selected_chat.as_ref() != Some(&chat) {
                    slot.controls.incoming.push((chat.clone(), id, sender, sender_id, preview, kind));
                }
                Some(chat)
            }
            Event::Presence { person_id, availability } => {
                super::watch::presence_available(&mut slot.watch, &person_id, &availability);
                changed = true;
                continue;
            }
            Event::Urgent { chat, id, at } => {
                slot.importance.arrive(&chat, &id, at);
                Some(chat)
            }
            Event::ClearUrgent { chat, id } => {
                slot.importance.dismiss(&chat, &id);
                Some(chat)
            }
            Event::ReadByMe { chat, through } => {
                slot.importance.read(&chat, through);
                slot.lanes.sidebar.force();
                continue;
            }
            Event::Refresh(chat) => chat,
        };
        if let Some(id) = &chat {
            let sid = session_id_for(id);
            changed |= live.typing.remove(&sid).is_some();
            if slot.selected_chat.as_ref() != Some(id) {
                changed |= slot.unread_overrides.remove(&sid).is_some();
            }
        }
        slot.lanes.sidebar.force();
        if chat.is_none() || chat == slot.selected_chat {
            slot.lanes.messages.force();
            slot.lanes.reactions.force();
        }
    }
    if changed {
        slot.unread_version = slot.unread_version.wrapping_add(1);
    }
    changed
}
