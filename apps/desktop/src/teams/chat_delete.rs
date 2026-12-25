use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_i18n::t;
use rune::Tx;

use super::lanes::synthetic_teams_dir;
use super::util::session_id_for;
use super::composer::active_session_id;
use super::TEAMS;
use crate::App;

pub fn delete_chat(s: &mut App, sid: &str, _tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(session), Some(chat_id), Some(cache)) = (slot.session.clone(), slot.chat_by_session.get(sid).cloned(), slot.cache.clone()) else { return };
    if slot.delete_chat.is_some() {
        crate::status_toast::fail(s, t!("rune.teams.deleteChatBusy"), "");
        return;
    }
    let (send, rx): (_, Receiver<Result<(), String>>) = channel();
    slot.delete_chat = Some((sid.to_string(), rx));
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let result = teams_core::client::chat_delete::delete_chat(&session, &chat_id, dir.as_deref());
        if result.is_ok() {
            let mut chats = cache.load_chats();
            chats.retain(|chat| chat.id != chat_id);
            let _ = cache.save_chats(&chats);
        }
        let _ = send.send(result);
    });
}

pub(crate) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let ready = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let Some((sid, rx)) = slot.delete_chat.as_ref() else { return false };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => {
                tx.wake_after(Duration::from_millis(40));
                return false;
            }
            Err(TryRecvError::Disconnected) => {
                let sid = sid.clone();
                slot.delete_chat = None;
                (sid, Err("Teams request interrupted.".to_string()))
            }
            Ok(result) => {
                let sid = sid.clone();
                slot.delete_chat = None;
                (sid, result)
            }
        }
    };
    let (sid, result) = ready;
    match result {
        Ok(()) => {
            let (next_sid, session) = {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                let chat_id = slot.chat_by_session.remove(&sid);
                slot.left_chats.insert(sid.clone());
                slot.history = None;
                slot.generation += 1;
                slot.unread_version = slot.unread_version.wrapping_add(1);
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                let mut chats = slot.cache.as_ref().map(|cache| cache.load_chats()).unwrap_or_default();
                if let Some(id) = chat_id {
                    chats.retain(|chat| chat.id != id);
                    if let Some(cache) = &slot.cache { let _ = cache.save_chats(&chats); }
                }
                let next = chats.first().map(|chat| session_id_for(&chat.id));
                (next, slot.session.clone())
            };
            let selected = active_session_id(s) == Some(sid.as_str());
            s.sessions.retain(|info| info.id.as_str() != sid);
            s.close_tab(&sid, tx);
            if selected && let Some(next) = next_sid {
                s.open(&next, tx);
            }
            if let Some(session) = session
                && let Some(cache) = s.kernel.slots.get(&TEAMS).cache.clone()
                && let Some((json, _)) = super::fixture::fixture_from_cache(&cache, Some(&session), None)
            {
                super::sync::merge_chat(s, &json, None, true);
            }
            crate::status_toast::succeed(s, t!("rune.teams.deleteChatDone"), "");
            tx.instant();
        }
        Err(error) => {
            crate::status_toast::fail(s, t!("rune.teams.deleteChatFailed"), &error);
            tx.instant();
        }
    }
    true
}

