use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_i18n::t;
use rune::Tx;
use teams_core::client::translate;

use super::TEAMS;
use super::lanes::{push_transcript, synthetic_teams_dir};
use crate::App;

#[derive(Default)]
pub(super) struct State {
    task: Option<Receiver<Result<(String, String), String>>>,
}

pub(super) fn reset(s: &mut App) {
    s.kernel.slots.get_mut(&TEAMS).translate = Default::default();
}

pub(super) fn change(s: &mut App, tx: &mut Tx, sid: &str, mid: &str) {
    let (chat, message_id, has_translation) = {
        let slot = s.kernel.slots.get(&TEAMS);
        let meta = &s.fixture_run.fixture["teams"]["messages"][mid];
        let Some(chat) = slot.chat_by_session.get(sid).cloned() else { return };
        let Some(message_id) = meta["messageId"].as_str().filter(|v| !v.is_empty()) else { return };
        (chat, message_id.to_owned(), meta["hasTranslation"] == true)
    };
    if s.kernel.slots.get(&TEAMS).translate.task.is_some() {
        crate::status_toast::fail(s, "Wait for the current translation to finish.", "");
        return;
    }
    if has_translation {
        let cache = s.kernel.slots.get(&TEAMS).cache.clone();
        if let Some(cache) = cache
            && translate::toggle(&cache, &chat, &message_id).is_some()
        {
            push_transcript(s, &chat);
            tx.instant();
        }
        return;
    }
    let (session, cache) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.session.clone(), slot.cache.clone())
    };
    let (Some(session), Some(cache)) = (session, cache) else { return };
    let Some(language) = translate::target_language(opencode_i18n::locale().tag()) else {
        crate::status_toast::fail(s, "Teams cannot translate into this app language.", "");
        return;
    };
    let (send, recv) = channel();
    s.kernel.slots.get_mut(&TEAMS).translate.task = Some(recv);
    let chat_key = chat.clone();
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let result = translate::translate(&session, &cache, &chat, &message_id, &language, dir.as_deref())
            .map(|()| (chat_key, message_id));
        let _ = send.send(result);
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let Some(rx) = s.kernel.slots.get_mut(&TEAMS).translate.task.take() else { return false };
    let result = match rx.try_recv() {
        Err(TryRecvError::Empty) => {
            s.kernel.slots.get_mut(&TEAMS).translate.task = Some(rx);
            tx.wake_after(Duration::from_millis(40));
            return false;
        }
        Err(TryRecvError::Disconnected) => Err("Could not translate this message.".to_string()),
        Ok(result) => result,
    };
    match result {
        Ok((chat, _)) => {
            push_transcript(s, &chat);
            crate::status_toast::succeed(s, t!("rune.teams.messageTranslated"), "");
        }
        Err(error) => crate::status_toast::fail(s, &error, ""),
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    true
}
