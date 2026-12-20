use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, TextEdit, Tx, col, row, text};
use rune_kit::{ScrollBar, TextInput};
use teams_core::client::{self, Recipient};
use teams_core::domain::{Chat, Person};

use super::composer::queue_send;
use super::fixture::fixture_from_cache;
use super::lanes::synthetic_teams_dir;
use super::sync::merge_chat;
use super::util::session_id_for;
use super::{BODY, BODY_MED, CAPTION, TEAMS, auth_ui_active, open_signin};
use crate::App;
use crate::palette::Pal;

pub const NEW_CHAT_OVERLAY_ID: &str = "dialog.teams_new_chat";

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Debounce(Instant),
    Searching(Receiver<Result<Vec<Recipient>, String>>),
    Results(Vec<Recipient>),
    Creating(Receiver<Result<String, String>>),
    Error(String),
}

#[derive(Default)]
pub(super) struct NewChat {
    query: TextEdit,
    message: TextEdit,
    selected: Vec<Recipient>,
    existing: Option<String>,
    stage: Stage,
}

impl NewChat {
    fn creating(&self) -> bool {
        matches!(self.stage, Stage::Creating(_))
    }

    fn can_submit(&self) -> bool {
        !self.creating() && self.query.text.trim().is_empty() && !self.selected.is_empty()
            && (self.existing.is_some() || !self.message.text.trim().is_empty())
    }
}

pub fn open_new_chat(s: &mut App, tx: &mut Tx) {
    if auth_ui_active(s) {
        return open_signin(s, tx);
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() || slot.new_chat.is_some() {
        return;
    }
    slot.new_chat = Some(NewChat::default());
    s.composer.focused = false;
    s.on_overlay_opened(NEW_CHAT_OVERLAY_ID, tx.focused().map(str::to_owned));
    tx.instant();
    tx.focus("new-chat-query", false);
}

pub fn close_new_chat(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.new_chat.as_ref().is_some_and(NewChat::creating) {
        return;
    }
    slot.new_chat = None;
    s.on_overlay_closed(NEW_CHAT_OVERLAY_ID);
    tx.instant();
}

pub(super) fn change_recipient(s: &mut App, tx: &mut Tx, person: &Recipient) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(draft) = slot.new_chat.as_mut() else { return };
    if draft.creating() {
        return;
    }
    if let Some(pos) = draft.selected.iter().position(|r| r.person.id == person.person.id) {
        draft.selected.remove(pos);
    } else {
        draft.selected.push(person.clone());
    }
    draft.existing = match (&draft.selected[..], &slot.cache) {
        ([recipient], Some(cache)) => cache.load_chats().into_iter().find(|chat| {
            chat.id.ends_with("@unq.gbl.spaces") && chat.members.iter().any(|member| {
                client::oid_of(&member.id).is_some_and(|oid| recipient.person.id == format!("8:orgid:{oid}"))
            })
        }).map(|chat| chat.id),
        _ => None,
    };
    draft.stage = Stage::Idle;
    draft.query.replace_text("");
    tx.instant();
    tx.focus("new-chat-query", false);
}

fn query_changed(s: &mut App, tx: &mut Tx) {
    let Some(draft) = s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut() else { return };
    if draft.creating() {
        return;
    }
    draft.stage = if draft.query.text.trim().is_empty() {
        Stage::Idle
    } else {
        let delay = Duration::from_millis(250);
        tx.wake_after(delay);
        Stage::Debounce(Instant::now() + delay)
    };
}

fn submit(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(draft), Some(session)) = (&mut slot.new_chat, slot.session.clone()) else { return };
    if !draft.can_submit() {
        return;
    }
    if draft.message.text.len() > 28_000 {
        draft.stage = Stage::Error("Message too long.".into());
        return;
    }
    if let Some(id) = draft.existing.clone() {
        return finish(s, tx, id);
    }
    let (sender, receiver) = channel();
    let recipients = draft.selected.clone();
    let synthetic = synthetic_teams_dir();
    draft.stage = Stage::Creating(receiver);
    std::thread::spawn(move || {
        let _ = sender.send(client::create_chat(&session, &recipients, synthetic.as_deref()));
    });
    tx.instant();
}

fn finish(s: &mut App, tx: &mut Tx, id: String) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(draft), Some(session), Some(cache)) = (&mut slot.new_chat, &slot.session, &slot.cache) else { return };
    draft.stage = Stage::Idle;
    draft.existing = Some(id.clone());
    let message = draft.message.text.clone();
    let mut chats = cache.load_chats();
    if !chats.iter().any(|c| c.id == id) {
        let mut members = vec![Person { id: format!("8:orgid:{}", session.account_id), name: session.display_name.clone() }];
        members.extend(draft.selected.iter().map(|r| r.person.clone()));
        chats.insert(0, Chat {
            id: id.clone(),
            title: draft.selected.iter().map(|r| r.person.name.as_str()).collect::<Vec<_>>().join(", "),
            members,
            ts: client::iso_now(),
            thread_type: "chat".into(),
            ..Chat::default()
        });
        if cache.save_chats(&chats).is_err() {
            draft.stage = Stage::Error("Could not save this chat. Try again.".into());
            return;
        }
    }
    let sid = session_id_for(&id);
    let fixture = fixture_from_cache(cache, Some(session), Some(&id));
    if !fixture.is_some_and(|(json, _)| merge_chat(s, &json, Some(&id), true))
        || (!message.trim().is_empty() && !queue_send(s, &sid, &message, None, Vec::new(), Vec::new()))
    {
        if let Some(draft) = s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut() {
            draft.stage = Stage::Error("Could not open this chat. Your message was not sent.".into());
        }
        return;
    }
    close_new_chat(s, tx);
    s.open(&sid, tx);
    tx.focus("prompt", false);
}

pub(super) fn poll_new_chat(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(draft), Some(session)) = (&mut slot.new_chat, &slot.session) else { return false };
    match &draft.stage {
        Stage::Debounce(due) if Instant::now() >= *due => {
            let query = draft.query.text.trim().to_owned();
            let session = session.clone();
            let synthetic = synthetic_teams_dir();
            let (sender, receiver) = channel();
            draft.stage = Stage::Searching(receiver);
            std::thread::spawn(move || {
                let _ = sender.send(client::search_people(&session, &query, synthetic.as_deref()));
            });
        }
        Stage::Searching(rx) => match rx.try_recv() {
            Ok(Ok(mut results)) => {
                results.retain(|r| !draft.selected.iter().any(|other| other.person.id == r.person.id));
                draft.stage = Stage::Results(results);
                return true;
            }
            Ok(Err(error)) => { draft.stage = Stage::Error(error); return true; }
            Err(TryRecvError::Disconnected) => { draft.stage = Stage::Error("Search interrupted.".into()); return true; }
            Err(TryRecvError::Empty) => {}
        },
        Stage::Creating(rx) => match rx.try_recv() {
            Ok(Ok(id)) => { finish(s, tx, id); return true; }
            Ok(Err(error)) => { draft.stage = Stage::Error(error); return true; }
            Err(TryRecvError::Disconnected) => { draft.stage = Stage::Error("Chat creation interrupted.".into()); return true; }
            Err(TryRecvError::Empty) => {}
        },
        Stage::Debounce(_) => {}
        _ => return false,
    }
    tx.wake_after(Duration::from_millis(40));
    false
}

pub fn new_chat_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let Some(draft) = &s.kernel.slots.get(&TEAMS).new_chat else { return Vec::new() };
    let kit = opencode_ui::palette::kit(p);
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("new-chat-card").label("New chat").modal_tx(true, close_new_chat)
        .padding(18.0).gap(12.0)
        .child(text("New chat").font(BODY_MED).color(p.text));
    if !draft.selected.is_empty() {
        let mut chips = row().w_full().wrap().gap(6.0);
        for person in &draft.selected {
            let recipient = person.clone();
            let chip = row().key(format!("new-chat-remove-{}", person.person.id))
                .role("button").label(format!("Remove {}", person.person.name))
                .radius(12.0).fill(p.info.alpha(0.14)).hover(p.hover).px(10.0).py(5.0)
                .child(text(format!("{}  ×", person.person.name)).font(CAPTION).color(p.text));
            chips = chips.child(if draft.creating() { chip } else {
                chip.on_press(move |s: &mut App, tx: &mut Tx| change_recipient(s, tx, &recipient))
            });
        }
        card = card.child(chips);
    }
    card = card.child(TextInput::new(&draft.query).width(None).large()
        .label("To").placeholder("Type a name or email").disabled(draft.creating())
        .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut()?.query))
        .on_change(query_changed)
        .build(&kit).key("new-chat-query"));
    match &draft.stage {
        Stage::Results(results) if results.is_empty() => {
            card = card.child(text("No people found").font(BODY).color(p.muted));
        }
        Stage::Results(results) => {
            let mut list = col().w_full().gap(2.0);
            for person in results {
                let recipient = person.clone();
                list = list.child(row().key(format!("new-chat-person-{}", person.person.id))
                    .role("button").label(format!("Add {}", person.person.name))
                    .px(10.0).h(36.0).gap(8.0).center_y().radius(6.0).hover(p.hover)
                    .child(text(person.person.name.clone()).font(BODY_MED).color(p.text).shrink().truncate())
                    .child(text(person.email.clone()).font(CAPTION).color(p.muted).shrink().truncate())
                    .on_press(move |s: &mut App, tx: &mut Tx| change_recipient(s, tx, &recipient)));
            }
            card = card.child(list.max_h(220.0).shrink().scroll_bar_hover("new-chat-results"));
        }
        Stage::Debounce(_) | Stage::Searching(_) => card = card.child(text("Searching…").font(BODY).color(p.muted)),
        Stage::Error(error) => card = card.child(text(error.clone()).font(BODY).color(p.danger).wrap()),
        _ => {}
    }
    card = card.child(TextInput::new(&draft.message).width(None).large()
        .label("First message").placeholder("Type a message").disabled(draft.creating())
        .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut()?.message))
        .on_submit(submit).build(&kit).key("new-chat-message"));
    let mut actions = row().w_full().justify_end().gap(8.0);
    if !draft.creating() {
        actions = actions.child(row().key("new-chat-cancel").role("button").label("Cancel")
            .px(14.0).h(32.0).center().radius(6.0).hover(p.hover)
            .on_press(close_new_chat).child(text("Cancel").font(BODY).color(p.text)));
    }
    let label = if draft.creating() { "Starting…" } else if draft.existing.is_some() && draft.message.text.trim().is_empty() {
        "Open chat"
    } else { "Send" };
    let button = row().key("new-chat-submit").role("button").label(label)
        .px(14.0).h(32.0).center().radius(6.0).fill(p.text)
        .child(text(label).font(BODY_MED).color(p.bg_base));
    actions = actions.child(if draft.can_submit() { button.on_press(submit) } else { button.opacity(0.45) });
    widgets::sized_modal("new-chat", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card.child(actions))
}
