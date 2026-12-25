use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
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

mod forward;
mod group;
pub(super) use forward::{can_forward, open_forward};
pub use group::{can_manage_group, leave_group, rename_group};
pub(super) use group::{add_people, remove_person};

pub const NEW_CHAT_OVERLAY_ID: &str = "dialog.teams_new_chat";

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Debounce(Instant),
    Searching(Receiver<Result<Vec<Recipient>, String>>),
    Results(Vec<Recipient>),
    Creating(Receiver<Result<String, String>>),
    Forwarding(Receiver<forward::Outcome>),
    Updating(Receiver<Result<client::group::Outcome, String>>),
    Error(String),
}

#[derive(Default)]
pub(super) struct NewChat {
    query: TextEdit,
    message: TextEdit,
    selected: Vec<Recipient>,
    existing: Option<String>,
    forward: Option<forward::Draft>,
    group: Option<group::Draft>,
    stage: Stage,
}

impl NewChat {
    fn creating(&self) -> bool {
        matches!(self.stage, Stage::Creating(_) | Stage::Forwarding(_) | Stage::Updating(_))
    }

    fn can_submit(&self) -> bool {
        if let Some(group) = &self.group {
            return !self.creating() && group.ready(self);
        }
        !self.creating() && self.query.text.trim().is_empty() && match &self.forward {
            Some(f) => !self.selected.is_empty() || !f.chats.is_empty(),
            None => !self.selected.is_empty() && (self.existing.is_some() || !self.message.text.trim().is_empty()),
        }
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
    show(s, tx, NewChat::default());
}

fn show(s: &mut App, tx: &mut Tx, draft: NewChat) {
    s.kernel.slots.get_mut(&TEAMS).new_chat = Some(draft);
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
    if draft.creating() || draft.forward.as_ref().is_some_and(|f| !f.chats.is_empty())
        || draft.group.as_ref().is_some_and(|group| group.has(&person.person.id)) {
        return;
    }
    if let Some(pos) = draft.selected.iter().position(|r| r.person.id == person.person.id) {
        draft.selected.remove(pos);
    } else {
        draft.selected.push(person.clone());
    }
    if let Some(f) = &mut draft.forward {
        f.people_id = client::new_client_message_id();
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
    draft.stage = if draft.query.text.trim().is_empty() || draft.forward.as_ref().is_some_and(|f| !f.chats.is_empty()) {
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
    if draft.forward.is_some() {
        return forward::submit(draft, session, tx);
    }
    if draft.group.is_some() {
        return group::submit(draft, session, tx);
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
        || (!message.trim().is_empty() && !queue_send(s, &sid, &message, None, Vec::new(), Vec::new(), None, None, Default::default(), None))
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
            let picker = if draft.group.is_some() { client::Picker::AddToChat }
                else if draft.forward.is_some() { client::Picker::Forward } else { client::Picker::NewChat };
            let (sender, receiver) = channel();
            draft.stage = Stage::Searching(receiver);
            std::thread::spawn(move || {
                let _ = sender.send(client::search_recipients(&session, &query, synthetic.as_deref(), picker));
            });
        }
        Stage::Searching(rx) => match rx.try_recv() {
            Ok(Ok(mut results)) => {
                results.retain(|r| !draft.selected.iter().any(|other| other.person.id == r.person.id));
                if let Some(group) = &draft.group { results.retain(|r| !group.has(&r.person.id)); }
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
        Stage::Forwarding(rx) => match rx.try_recv() {
            Ok(outcome) => { forward::finish(s, tx, outcome); return true; }
            Err(TryRecvError::Disconnected) => { draft.stage = Stage::Error("Forward interrupted.".into()); return true; }
            Err(TryRecvError::Empty) => {}
        },
        Stage::Updating(rx) => match rx.try_recv() {
            Ok(Ok(outcome)) => { group::finish(s, tx, outcome); return true; }
            Ok(Err(error)) => {
                slot.lanes.sidebar.force();
                draft.stage = Stage::Error(error);
                return true;
            }
            Err(TryRecvError::Disconnected) => { draft.stage = Stage::Error("Update interrupted.".into()); return true; }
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
    let forwarding = draft.forward.is_some();
    let title = if let Some(group) = &draft.group { group.title() }
        else if forwarding { t!("rune.teams.forwardThisMessage") } else { t!("rune.teams.newChat") };
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("new-chat-card").label(title).modal_tx(true, close_new_chat)
        .padding(18.0).gap(12.0)
        .child(text(title).font(BODY_MED).color(p.text));
    if let Some(f) = &draft.forward {
        card = card.child(f.preview(p, draft));
    }
    if !draft.selected.is_empty() {
        let mut chips = if forwarding { col().w_full().gap(4.0) } else { row().w_full().wrap().gap(6.0) };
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
        card = card.child(if forwarding { chips.max_h(100.0).scroll_bar_hover("teams-forward-people") } else { chips });
    }
    let placeholder = match &draft.forward {
        Some(f) if !f.chats.is_empty() => t!("rune.teams.findAnotherChat"),
        Some(_) if draft.selected.is_empty() => t!("rune.teams.typeNameEmailChat"),
        _ => t!("rune.teams.typeNameEmail"),
    };
    if draft.group.as_ref().is_none_or(group::Draft::adding) {
        card = card.child(TextInput::new(&draft.query).width(None).large()
            .label(t!("rune.teams.toLabel")).placeholder(placeholder).disabled(draft.creating())
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut()?.query))
            .on_change(query_changed)
            .build(&kit).key("new-chat-query"));
    }
    let chats = draft.forward.as_ref().filter(|_| draft.selected.is_empty() && !draft.creating())
        .and_then(|f| f.options(p, draft));
    let has_chats = chats.is_some();
    card = card.children(chats);
    match &draft.stage {
        Stage::Results(results) if results.is_empty() => {
            if !has_chats {
                let empty = if forwarding { t!("rune.teams.noMatchesFound") } else { t!("rune.teams.noPeopleFound") };
                card = card.child(text(empty).font(BODY).color(p.muted));
            }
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
        Stage::Debounce(_) | Stage::Searching(_) => card = card.child(text(t!("rune.teams.searching")).font(BODY).color(p.muted)),
        Stage::Error(error) => card = card.child(text(error.clone()).font(BODY).color(p.danger).wrap()),
        _ => {}
    }
    if let Some(group) = &draft.group {
        card = card.child(group.fields(p, draft));
    } else {
        let (label, placeholder) = if forwarding { (t!("rune.teams.noteLabel"), t!("rune.teams.addMessageOptional")) } else { (t!("rune.teams.firstMessage"), t!("rune.teams.typeMessage")) };
        card = card.child(TextInput::new(&draft.message).width(None).large()
            .label(label).placeholder(placeholder).disabled(draft.creating())
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).new_chat.as_mut()?.message))
            .on_submit(submit).build(&kit).key(if forwarding { "teams-forward-note" } else { "new-chat-message" }));
    }
    let mut actions = row().w_full().justify_end().gap(8.0);
    if !draft.creating() {
        actions = actions.child(row().key("new-chat-cancel").role("button").label(t!("common.cancel"))
            .px(14.0).h(32.0).center().radius(6.0).hover(p.hover)
            .on_press(close_new_chat).child(text(t!("common.cancel")).font(BODY).color(p.text)));
    }
    let label = if let Some(group) = &draft.group {
        if draft.creating() { t!("rune.teams.updating") } else { group.confirm() }
    } else if forwarding {
        if draft.creating() { t!("rune.teams.forwarding") } else { t!("rune.teams.forward") }
    } else if draft.creating() { t!("rune.teams.starting") } else if draft.existing.is_some() && draft.message.text.trim().is_empty() {
        t!("rune.teams.openChat")
    } else { t!("ui.promptInput.send") };
    let key = if draft.group.is_some() { "teams-group-submit" } else if forwarding { "teams-forward-submit" } else { "new-chat-submit" };
    let button = row().key(key).role("button").label(label)
        .px(14.0).h(32.0).center().radius(6.0).fill(p.text)
        .child(text(label).font(BODY_MED).color(p.bg_base));
    actions = actions.child(if draft.can_submit() { button.on_press(submit) } else { button.opacity(0.45) });
    widgets::sized_modal("new-chat", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card.child(actions))
}
