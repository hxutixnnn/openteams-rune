use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_i18n::t;
use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::TextInput;
use teams_core::client::{self, Recipient, search::{self, Dates, Filters, Hit, Query, Results, Scope}};
use teams_core::domain::{Chat, Message};

use super::fixture::fixture_from_cache;
use super::lanes::synthetic_teams_dir;
use super::new_chat::{change_recipient, open_new_chat};
use super::sync::merge_chat;
use super::util::{message_id_for, session_id_for};
use super::{BODY, BODY_MED, CAPTION, TEAMS, TeamsSlot};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Waiting(Instant, Scope),
    Running(Scope, Receiver<Result<Results, String>>),
    Opening(Hit, Receiver<Result<Message, String>>),
    Placing,
}

#[derive(Default)]
pub(super) struct Search {
    stage: Stage,
    filters: Filters,
    query: Option<Query>,
    results: Results,
    sender: Option<TextEdit>,
    candidates: Vec<Recipient>,
    start: TextEdit,
    end: TextEdit,
    error: Option<String>,
    pub target: Option<Message>,
    seek_after_load: bool,
}

impl Search {
    pub fn leave_chat(&mut self, active: Option<&str>) {
        if self.target.as_ref().is_some_and(|m| Some(m.chat_id.as_str()) != active) {
            self.target = None;
            self.seek_after_load = false;
        }
        if matches!(self.stage, Stage::Opening(..)) { self.stage = Stage::Idle; }
    }

    pub fn loaded(&mut self, chat: &str) {
        if self.seek_after_load && self.target.as_ref().is_some_and(|m| m.chat_id == chat) {
            self.seek_after_load = false;
            self.stage = Stage::Placing;
        }
    }
}

pub(super) fn reset(slot: &mut TeamsSlot) {
    slot.search = Search::default();
    slot.search_query.replace_text("");
    slot.highlighted_message = None;
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

fn available(slot: &TeamsSlot) -> bool {
    slot.session.is_some() && synthetic_teams_dir().is_none_or(|dir| dir.join("search-Message-0.json").exists())
}

pub(super) fn active(slot: &TeamsSlot) -> bool {
    available(slot) && !slot.search_query.text.trim().is_empty()
}

pub(super) fn changed(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if !active(slot) {
        if slot.search_query.text.is_empty() { reset(slot); }
        slot.search.stage = Stage::Idle;
        return;
    }
    slot.search.sender = None;
    slot.search.candidates.clear();
    slot.search.results = Results::default();
    schedule(slot, tx, Scope::All);
}

fn schedule(slot: &mut TeamsSlot, tx: &mut Tx, scope: Scope) {
    let state = &mut slot.search;
    state.error = None;
    state.seek_after_load = false;
    if scope == Scope::Messages(0) {
        state.results.messages.clear();
        state.results.next = None;
    }
    let delay = Duration::from_millis(250);
    state.stage = Stage::Waiting(Instant::now() + delay, scope);
    tx.wake_after(delay);
    tx.instant();
}

fn sender_changed(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.search.candidates.clear();
    if slot.search.sender.as_ref().is_some_and(|q| !q.text.trim().is_empty()) {
        schedule(slot, tx, Scope::People);
    } else {
        slot.search.stage = Stage::Idle;
    }
}

fn filter_changed(s: &mut App, tx: &mut Tx) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let state = &mut slot.search;
    state.sender = None;
    state.candidates.clear();
    if matches!(state.filters.dates, Dates::Custom(..)) {
        state.filters.dates = Dates::Custom(state.start.text.trim().into(), state.end.text.trim().into());
    }
    schedule(slot, tx, Scope::Messages(0));
}

fn run(slot: &mut TeamsSlot, scope: Scope) -> Result<(), String> {
    let session = slot.session.clone().ok_or("Sign in to search Teams.")?;
    let state = &mut slot.search;
    let query = match scope {
        Scope::People => Query::new(state.sender.as_ref().ok_or("Choose a sender.")?.text.trim(), &Filters::default(), &session.account_id)?,
        Scope::Messages(offset) if offset > 0 => state.query.clone().ok_or("Search again to see more.")?,
        _ => {
            let query = Query::new(slot.search_query.text.trim(), &state.filters, &session.account_id)?;
            state.query = Some(query.clone());
            query
        }
    };
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    state.stage = Stage::Running(scope, recv);
    std::thread::spawn(move || {
        let _ = send.send(search::search(&session, &query, scope, dir.as_deref()));
    });
    Ok(())
}

fn open(s: &mut App, tx: &mut Tx, hit: &Hit) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    let hit = hit.clone();
    let (send, recv) = channel();
    let dir = synthetic_teams_dir();
    slot.search.seek_after_load = false;
    slot.search.stage = Stage::Opening(hit.clone(), recv);
    slot.search.error = None;
    std::thread::spawn(move || {
        let _ = send.send(search::load_message(&session, &hit, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(super) fn reveal(s: &mut App, tx: &mut Tx, hit: &Hit, message: Message) -> Result<(), String> {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let (Some(cache), Some(session)) = (&slot.cache, &slot.session) else { return Err("Sign in again.".into()) };
    let mut chats = cache.load_chats();
    if !chats.iter().any(|c| c.id == hit.chat) {
        chats.insert(0, Chat {
            id: hit.chat.clone(), title: hit.title.clone(), preview: hit.preview.clone(),
            ts: message.arrival.clone(), thread_type: "chat".into(), ..Default::default()
        });
        cache.save_chats(&chats).map_err(|_| "Could not save the conversation.")?;
    }
    let mut messages = cache.load_messages(&hit.chat);
    messages.retain(|m| m.id != hit.id);
    messages.push(message.clone());
    cache.save_messages(&hit.chat, &messages).map_err(|_| "Could not save the message.")?;
    let (json, _) = fixture_from_cache(cache, Some(session), Some(&hit.chat)).ok_or("Could not open the conversation.")?;
    if !merge_chat(s, &json, Some(&hit.chat), true) { return Err("Could not open the conversation.".into()); }
    let mid = message_id_for(&hit.chat, &hit.id);
    let sid = session_id_for(&hit.chat);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.search.target = Some(message);
    slot.search.seek_after_load = slot.selected_chat.as_deref() != Some(&hit.chat);
    slot.highlighted_message = Some(mid.clone());
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    slot.history = None;
    crate::plugin_host::services::timeline::scroll_to_message(s, sid, mid, true, tx);
    Ok(())
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let state = &mut slot.search;
    match &state.stage {
        Stage::Idle => return false,
        Stage::Placing => {
            state.stage = Stage::Idle;
            if let Some(message) = &state.target {
                let sid = session_id_for(&message.chat_id);
                let mid = message_id_for(&message.chat_id, &message.id);
                if s.active_session_id() == Some(&sid) {
                    crate::plugin_host::services::timeline::scroll_to_message(s, sid, mid, true, tx);
                }
            }
            return true;
        }
        Stage::Waiting(due, scope) if Instant::now() >= *due => {
            let scope = *scope;
            if let Err(error) = run(slot, scope) {
                slot.search.error = Some(error);
                slot.search.stage = Stage::Idle;
                return true;
            }
        }
        Stage::Running(scope, rx) => match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            result => {
                let scope = *scope;
                state.stage = Stage::Idle;
                match result.unwrap_or_else(|_| Err("Search interrupted.".into())) {
                    Err(error) => state.error = Some(error),
                    Ok(mut page) => {
                        state.error = page.warning.take();
                        match scope {
                            Scope::All => state.results = page,
                            Scope::People => state.candidates = page.people,
                            Scope::Messages(_) => {
                                for hit in page.messages {
                                    if !state.results.messages.iter().any(|old| old.id == hit.id && old.chat == hit.chat) {
                                        state.results.messages.push(hit);
                                    }
                                }
                                state.results.next = page.next;
                            }
                        }
                    }
                }
                return true;
            }
        },
        Stage::Opening(hit, rx) => match rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            result => {
                let hit = hit.clone();
                state.stage = Stage::Idle;
                let result = result.unwrap_or_else(|_| Err("Message load interrupted.".into()));
                if let Err(error) = result.and_then(|message| reveal(s, tx, &hit, message)) {
                    s.kernel.slots.get_mut(&TEAMS).search.error = Some(error);
                }
                return true;
            }
        },
        Stage::Waiting(..) => {}
    }
    tx.wake_after(Duration::from_millis(40));
    false
}

fn chip(p: &Pal, key: &str, label: &str, active: bool, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    row().key(format!("teams-search-{key}")).role("button").label(label.to_owned())
        .px(8.0).h(26.0).radius(8.0).center_y().hover(p.hover)
        .fill(if active { p.info.alpha(0.16) } else { p.layer1 })
        .child(text(label.to_owned()).font(CAPTION).color(if active { p.info } else { p.text }).truncate())
        .on_press(press)
}

fn filters(s: &App, p: &Pal) -> El {
    let state = &s.kernel.slots.get(&TEAMS).search;
    let filters = &state.filters;
    let label = filters.from.as_ref().map(|person| t!("rune.teams.fromWith", name = person.name)).unwrap_or_else(|| t!("rune.teams.fromLabel").into());
    let mut list = col().key("teams-search-filters").w_full().px(10.0).gap(6.0)
        .child(chip(p, "from", &label, filters.from.is_some() || state.sender.is_some(), |s, tx| {
            let state = &mut s.kernel.slots.get_mut(&TEAMS).search;
            if state.filters.from.take().is_some() {
                filter_changed(s, tx);
            } else if state.sender.take().is_none() {
                state.sender = Some(TextEdit::default());
                tx.focus("teams-search-sender", false);
            } else {
                state.candidates.clear();
                state.stage = Stage::Idle;
            }
        }));
    let mut chips = row().key("teams-search-dates").w_full().gap(5.0);
    for (key, label, dates) in [("week",t!("rune.teams.last7Days"),Dates::Week), ("month",t!("rune.teams.lastMonth"),Dates::LastMonth),
        ("custom",t!("rune.teams.custom"),Dates::Custom(String::new(),String::new()))] {
        let active = std::mem::discriminant(&filters.dates) == std::mem::discriminant(&dates);
        chips = chips.child(chip(p, key, label, active, move |s, tx| {
            s.kernel.slots.get_mut(&TEAMS).search.filters.dates = if active { Dates::Any } else { dates.clone() };
            filter_changed(s, tx);
        }));
    }
    list = list.child(chips);
    let flags = row().key("teams-search-flags").w_full().gap(5.0)
        .child(chip(p, "attachment", t!("rune.teams.hasAttachment"), filters.attachment, |s, tx| {
            s.kernel.slots.get_mut(&TEAMS).search.filters.attachment ^= true;
            filter_changed(s, tx);
        })).child(chip(p, "mentions", t!("rune.teams.mentionsMe"), filters.mentions, |s, tx| {
            s.kernel.slots.get_mut(&TEAMS).search.filters.mentions ^= true;
            filter_changed(s, tx);
        }));
    list = list.child(flags);
    let kit = opencode_ui::palette::kit(p);
    if let Some(sender) = &state.sender {
        list = list.child(TextInput::new(sender).width(None).label(t!("rune.teams.fromLabel")).placeholder(t!("rune.teams.findPerson"))
            .on_edit_opt(|s: &mut App| s.kernel.slots.get_mut(&TEAMS).search.sender.as_mut())
            .on_change(sender_changed).build(&kit).key("teams-search-sender"));
        let candidates = if sender.text.is_empty() { &state.results.people } else { &state.candidates };
        for recipient in candidates.iter().filter(|r| client::oid_of(&r.person.id).is_some()).take(8) {
            let person = recipient.person.clone();
            list = list.child(chip(p, &format!("from-{}",person.id), &recipient.person.name, false, move |s, tx| {
                s.kernel.slots.get_mut(&TEAMS).search.filters.from = Some(person.clone());
                filter_changed(s, tx);
            }));
        }
    }
    if matches!(filters.dates, Dates::Custom(..)) {
        list = list.child(row().key("teams-search-range").w_full().gap(5.0)
            .child(TextInput::new(&state.start).width(None).label(t!("rune.teams.startDate")).placeholder("YYYY-MM-DD")
                .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).search.start).on_change(filter_changed)
                .build(&kit).key("teams-search-start").grow(1.0).shrink())
            .child(TextInput::new(&state.end).width(None).label(t!("rune.teams.endDate")).placeholder("YYYY-MM-DD")
                .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).search.end).on_change(filter_changed)
                .build(&kit).key("teams-search-end").grow(1.0).shrink()));
    }
    list
}

pub(super) fn view(s: &App, p: &Pal) -> El {
    let slot = s.kernel.slots.get(&TEAMS);
    let state = &slot.search;
    let results = &state.results;
    let mut list = col().w_full().gap(4.0).child(filters(s,p));
    let heading = |label: &str, n: usize| text(format!("{label} ({n})")).key(format!("teams-search-section-{label}"))
        .font(BODY_MED).color(p.text).px(10.0).pt(6.0);
    let line = |key: &str, title: &str, detail: &str| {
        col().key(format!("teams-search-{key}")).w_full().px(10.0).py(5.0).gap(2.0).radius(5.0).hover(p.hover)
            .child(text(title.to_owned()).font(BODY).color(p.text).truncate())
            .children((!detail.is_empty()).then(|| text(detail.to_owned()).font(CAPTION).color(p.muted).truncate()))
    };
    if let Some(error) = &state.error {
        list = list.child(text(error.clone()).key("teams-search-error").px(10.0).font(BODY).color(p.danger).wrap());
    } else if !matches!(state.stage, Stage::Idle) {
        let label = if matches!(state.stage, Stage::Opening(..)) { t!("rune.teams.openingMessage") } else { t!("rune.teams.searching") };
        list = list.child(text(label).key("teams-search-loading").px(10.0).font(BODY).color(p.muted));
    } else if results.messages.is_empty() && results.people.is_empty() && results.files.is_empty() {
        list = list.child(text(t!("rune.teams.noResultsFound")).key("teams-search-empty").px(10.0).font(BODY).color(p.muted));
    }
    list = list.child(heading(t!("rune.teams.messages"),results.messages.len()));
    for hit in &results.messages {
        let target = hit.clone();
        let key = message_id_for(&hit.chat, &hit.id);
        let detail = if hit.sender == hit.title { hit.sender.clone() } else { format!("{} · {}",hit.sender,hit.title) };
        list = list.child(line(&format!("msg-{key}"), &hit.preview, &detail).role("button").label(t!("rune.teams.goToMessage"))
            .on_press(move |s: &mut App, tx: &mut Tx| open(s, tx, &target)));
    }
    if let Some(offset) = results.next && matches!(state.stage, Stage::Idle) {
        list = list.child(row().key("teams-search-paging").px(10.0).child(chip(p,"more",t!("rune.teams.moreMessages"),false,move |s, tx| {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if matches!(slot.search.stage, Stage::Idle) && slot.search.results.next == Some(offset) {
                schedule(slot, tx, Scope::Messages(offset));
            }
        })));
    }
    list = list.child(heading(t!("rune.teams.people"),results.people.len()));
    for (i, person) in results.people.iter().enumerate() {
        let item = line(&format!("person-{i}"), &person.person.name, &person.email);
        let recipient = person.clone();
        list = list.child(if client::oid_of(&person.person.id).is_some() {
            item.role("button").label(t!("rune.teams.startChat")).on_press(move |s: &mut App, tx: &mut Tx| {
                open_new_chat(s, tx);
                change_recipient(s, tx, &recipient);
            })
        } else { item });
    }
    list = list.child(heading(t!("desktop.dialog.files"),results.files.len()));
    for (i,(name,url)) in results.files.iter().enumerate() {
        let item = line(&format!("file-{i}"), name, "");
        let url = url.clone();
        list = list.child(if url.is_empty() { item } else {
            item.role("button").label(t!("rune.teams.openFile")).on_press(move |_: &mut App, tx: &mut Tx| { crate::open_in::open_external(tx, &url); })
        });
    }
    list
}
