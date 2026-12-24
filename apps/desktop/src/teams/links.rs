use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::Tx;
use teams_core::client::links::TeamsLink;
use teams_core::client::search::{self, Hit};
use teams_core::domain::Message;

use crate::App;

use super::lanes::synthetic_teams_dir;
use super::util::session_id_for;
use super::TEAMS;

const WAIT: Duration = Duration::from_secs(10);

const TICK: Duration = Duration::from_millis(40);

enum Stage {
    Chat { chat_id: String, due: Instant },
    Channel { team_id: String, channel_id: String, due: Instant },
    Message { hit: Hit, rx: Receiver<Result<Message, String>>, due: Instant },
}

#[derive(Default)]
pub(super) struct Links {
    stage: Option<Stage>,
}

fn open(s: &mut App, chat_id: &str, tx: &mut Tx) {
    let sid = session_id_for(chat_id);
    if !s.route.is_session(&sid) {
        s.open(&sid, tx);
    }
}

fn chat(s: &mut App, chat_id: &str, tx: &mut Tx) {
    if s.kernel.slots.get(&TEAMS).chat_by_session.values().any(|id| id == chat_id) {
        open(s, chat_id, tx);
        return;
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.lanes.sidebar.force();
    slot.links.stage = Some(Stage::Chat { chat_id: chat_id.to_string(), due: Instant::now() + WAIT });
}

fn message(s: &mut App, chat_id: &str, message_id: &str) {
    let session = s.kernel.slots.get(&TEAMS).session.clone();
    let Some(session) = session else {
        crate::status_toast::fail(s, "Sign in to open Teams links.", "");
        return;
    };
    let hit = Hit {
        chat: chat_id.to_string(),
        id: message_id.to_string(),
        title: String::new(),
        sender: String::new(),
        preview: String::new(),
    };
    let dir = synthetic_teams_dir();
    let (send, rx) = channel();
    let target = hit.clone();
    s.kernel.slots.get_mut(&TEAMS).links.stage = Some(Stage::Message { hit, rx, due: Instant::now() + WAIT });
    std::thread::spawn(move || {
        let _ = send.send(search::load_message(&session, &target, dir.as_deref()));
    });
}

fn channel_link(s: &mut App, team_id: &str, channel_id: &str, tx: &mut Tx) {
    if super::channels::open_by_id(s, tx, team_id, channel_id) {
        return;
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.channels.expanded = true;
    slot.links.stage = Some(Stage::Channel {
        team_id: team_id.to_string(),
        channel_id: channel_id.to_string(),
        due: Instant::now() + WAIT,
    });
    tx.wake_after(TICK);
}

pub(crate) fn inbound(s: &mut App, url: &str, tx: &mut Tx) -> bool {
    if !super::enabled() {
        return false;
    }
    let Some(link) = TeamsLink::parse(url) else {
        return false;
    };
    match link {
        TeamsLink::Chat { chat_id } => chat(s, &chat_id, tx),
        TeamsLink::Message { chat_id, message_id } => message(s, &chat_id, &message_id),
        TeamsLink::Channel { team_id, channel_id } => channel_link(s, &team_id, &channel_id, tx),
    }
    tx.instant();
    true
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let Some(stage) = s.kernel.slots.get_mut(&TEAMS).links.stage.take() else {
        return false;
    };
    match stage {
        Stage::Chat { chat_id, due } => {
            if s.kernel.slots.get(&TEAMS).chat_by_session.values().any(|id| id == &chat_id) {
                open(s, &chat_id, tx);
                tx.instant();
                return true;
            }
            if Instant::now() >= due {
                crate::status_toast::fail(s, "Could not open this chat.", "Teams has not listed it yet.");
                return true;
            }
            s.kernel.slots.get_mut(&TEAMS).links.stage = Some(Stage::Chat { chat_id, due });
            tx.wake_after(TICK);
            false
        }
        Stage::Channel { team_id, channel_id, due } => {
            if super::channels::open_by_id(s, tx, &team_id, &channel_id) {
                tx.instant();
                return true;
            }
            let loaded = s.kernel.slots.get(&TEAMS).channels.loaded;
            if loaded || Instant::now() >= due {
                crate::status_toast::fail(s, "Could not open this channel.", "Teams has not listed it.");
                return true;
            }
            s.kernel.slots.get_mut(&TEAMS).links.stage = Some(Stage::Channel { team_id, channel_id, due });
            tx.wake_after(TICK);
            false
        }
        Stage::Message { hit, rx, due } => match rx.try_recv() {
            Ok(Ok(message)) => {
                if let Err(error) = super::search::reveal(s, tx, &hit, message) {
                    crate::status_toast::fail(s, &error, "");
                }
                tx.instant();
                true
            }
            Ok(Err(error)) => {
                crate::status_toast::fail(s, &error, "");
                tx.instant();
                true
            }
            Err(TryRecvError::Empty) if Instant::now() < due => {
                s.kernel.slots.get_mut(&TEAMS).links.stage = Some(Stage::Message { hit, rx, due });
                tx.wake_after(TICK);
                false
            }
            Err(_) => {
                crate::status_toast::fail(s, "Could not open this message.", "");
                true
            }
        },
    }
}
