use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, Tx, col, el, row, text};
use teams_core::client::links::TeamsLink;
use teams_core::client::search::{self, Hit};
use teams_core::domain::Message;

use crate::App;
use crate::palette::Pal;

use super::lanes::synthetic_teams_dir;
use super::util::session_id_for;
use super::{BODY, BODY_MED, CAPTION, TEAMS};

const WAIT: Duration = Duration::from_secs(10);

const TICK: Duration = Duration::from_millis(40);

pub(crate) const HANDOFF_OVERLAY_ID: &str = "dialog.teams_link_handoff";

struct Confirm {
    destination: &'static str,
    url: String,
}

enum Stage {
    Chat { chat_id: String, due: Instant },
    Channel { team_id: String, channel_id: String, due: Instant },
    Message { hit: Hit, rx: Receiver<Result<Message, String>>, due: Instant },
}

#[derive(Default)]
pub(super) struct Links {
    stage: Option<Stage>,
    confirm: Option<Confirm>,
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

fn handoff(s: &mut App, tx: &mut Tx, link: TeamsLink) {
    let Some(url) = link.handoff_url().map(str::to_owned) else { return };
    let was_open = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let was_open = slot.links.confirm.is_some();
        slot.links.confirm = Some(Confirm { destination: link.destination(), url });
        was_open
    };
    if !was_open {
        s.on_overlay_opened(HANDOFF_OVERLAY_ID, tx.focused().map(str::to_owned));
    }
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
        link @ (TeamsLink::MeetingJoin { .. } | TeamsLink::MeetingCreate { .. } | TeamsLink::App { .. }) => {
            handoff(s, tx, link);
        }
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

pub(crate) fn close_handoff(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).links.confirm = None;
    s.on_overlay_closed(HANDOFF_OVERLAY_ID);
    tx.instant();
}

fn confirm_open(s: &mut App, tx: &mut Tx) {
    let url = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.links.confirm.take().map(|confirm| confirm.url)
    };
    s.on_overlay_closed(HANDOFF_OVERLAY_ID);
    if let Some(url) = url {
        crate::open_in::open_external(tx, &url);
    }
    tx.instant();
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(28.0)
        .radius(6.0).px(9.0).fill(p.layer1).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub(crate) fn dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let Some(confirm) = &s.kernel.slots.get(&TEAMS).links.confirm else { return Vec::new() };
    let card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("teams-link-dialog").label(t!("rune.teams.openInTeamsTitle")).modal_tx(true, close_handoff)
        .padding(16.0).gap(12.0)
        .child(text(t!("rune.teams.openInTeamsTitle")).font(BODY_MED).color(p.text))
        .child(text(confirm.destination).key("teams-link-destination").font(CAPTION).color(p.muted))
        .child(text(confirm.url.clone()).key("teams-link-url").font(BODY).color(p.text).wrap())
        .child(row().w_full().gap(8.0).center_y().child(el().grow(1.0))
            .child(control(p, "teams-link-cancel", t!("common.cancel")).on_press(close_handoff))
            .child(control(p, "teams-link-open", t!("rune.teams.openInTeamsAction")).fill(p.info.alpha(0.2)).on_press(confirm_open)));
    widgets::sized_modal("teams-link-handoff", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
