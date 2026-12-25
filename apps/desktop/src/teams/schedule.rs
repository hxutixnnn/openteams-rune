use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, TextEdit, Tx, col, el, row, text};
use rune_kit::TextInput;
use teams_core::client::{now_ms, schedule::{self, Action, Draft, Outcome}, status::local_input};
use teams_core::outbox::OutboxRecord;

use super::{BODY, BODY_MED, CAPTION, TEAMS, TeamsSlot, composer::active_session_id, lanes::synthetic_teams_dir};
use crate::App;
use crate::palette::Pal;

pub(crate) const OVERLAY: &str = "dialog.teams_schedule";
const UNCONFIRMED: &str = "schedule-unconfirmed.json";

#[derive(Clone, Copy, PartialEq)]
enum Form { Create, Edit, Reschedule, Delete, SendNow }

struct Editor {
    owner: String,
    form: Form,
    original: Option<Draft>,
    when: TextEdit,
    message: TextEdit,
    error: Option<String>,
}

struct Write {
    id: String,
    draft: Draft,
    result: Receiver<Result<Outcome, String>>,
}

#[derive(Default)]
pub(super) struct State {
    items: Vec<Draft>,
    unsent: Vec<Draft>,
    loaded: bool,
    page: usize,
    editor: Option<Editor>,
    write: Option<Write>,
    read: Option<Receiver<Result<Vec<Draft>, String>>>,
    next: Option<Instant>,
    error: Option<(String, String)>,
    unavailable: bool,
}

impl State {
    pub fn open(&self) -> bool { self.editor.is_some() }

    pub fn refresh(&mut self) { self.next = None; }

    pub fn delivered(&mut self, chat: &str, id: &str) {
        self.items.retain(|d| d.chat != chat || d.id.as_deref() != Some(id));
        self.read = None;
        self.refresh();
    }

    fn remove(&mut self, draft: &Draft) {
        self.items.retain(|item| item.id != draft.id);
        self.unsent.retain(|item| item.client_id() != draft.client_id());
    }
}

pub(super) fn reset(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let old = std::mem::take(&mut slot.schedule);
    if old.write.is_some_and(|w| slot.formatting.inflight.as_ref() == Some(&w.id)) {
        slot.formatting.inflight = None;
    }
    if old.editor.is_some() { s.on_overlay_closed(OVERLAY); }
}

fn save(slot: &TeamsSlot) -> bool {
    slot.cache.as_ref().is_some_and(|cache| cache.save_json(UNCONFIRMED, &slot.schedule.unsent).is_ok())
}

fn start(slot: &mut TeamsSlot, draft: Draft, action: Action) -> bool {
    let Some(session) = slot.session.clone() else { return false };
    if slot.formatting.inflight.is_some() || slot.schedule.write.is_some() { return false; }
    let id = teams_core::outbox::new_id(now_ms());
    if draft.id.is_none() {
        let mut unsent = slot.schedule.unsent.clone();
        unsent.retain(|d| d.client_id() != draft.client_id());
        unsent.push(draft.clone());
        if !slot.cache.as_ref().is_some_and(|cache| cache.save_json(UNCONFIRMED, &unsent).is_ok()) { return false; }
        slot.schedule.unsent = unsent;
    }
    let (tx, result) = channel();
    slot.formatting.inflight = Some(id.clone());
    slot.schedule.error = None;
    slot.schedule.page = 0;
    slot.schedule.read = None;
    slot.schedule.write = Some(Write { id, draft: draft.clone(), result });
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || { let _ = tx.send(draft.apply(&session, action, dir.as_deref())); });
    true
}

pub(super) fn admit(s: &mut App, record: &OutboxRecord, at: i64) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return false };
    if !slot.schedule.editor.as_ref().is_some_and(|editor| editor.form == Form::Create
        && slot.chat_by_session.get(&editor.owner) == Some(&record.chat_id)) { return false; }
    let Ok(draft) = Draft::new(session, record, at) else { return false };
    start(slot, draft, Action::Save)
}

fn finish(slot: &mut TeamsSlot, write: Write, result: Result<Outcome, String>) {
    if slot.formatting.inflight.as_ref() == Some(&write.id) { slot.formatting.inflight = None; }
    let state = &mut slot.schedule;
    let draft = write.draft;
    let error = match result {
        Ok(outcome) => {
            state.remove(&draft);
            match outcome {
                Outcome::Saved(item) => { state.items.insert(0, item); None }
                Outcome::Deleted => None,
                Outcome::Sent => {
                    slot.lanes.messages.force();
                    slot.lanes.sidebar.force();
                    None
                }
                Outcome::CancelledButNotSent => {
                    if let Some(session) = &slot.session { state.unsent.push(draft.unscheduled(session)); }
                    Some("Schedule cancelled. Send not confirmed. Check the chat before trying again.".into())
                }
            }
        }
        Err(error) => Some(error),
    };
    state.error = error.map(|error| (draft.chat, error));
    if state.next.is_some() { state.next = Some(Instant::now() + Duration::from_secs(30)); }
    save(slot);
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let active = active_session_id(s).map(str::to_owned);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return false };
    let state = &mut slot.schedule;
    if state.editor.as_ref().is_some_and(|e| Some(&e.owner) != active.as_ref()) {
        close(s, tx);
        return true;
    }
    if !state.loaded {
        state.unsent = slot.cache.as_ref().and_then(|c| c.load_json(UNCONFIRMED)).unwrap_or_default();
        state.loaded = true;
    }
    if let Some(write) = &state.write {
        tx.wake_after(Duration::from_millis(40));
        let result = match write.result.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Teams did not confirm this change.".into()),
            Ok(result) => result,
        };
        let Some(write) = state.write.take() else { return false };
        finish(slot, write, result);
        return true;
    }
    if let Some(rx) = &state.read {
        tx.wake_after(Duration::from_millis(60));
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(items)) => {
                state.unavailable = false;
                state.items = items;
                let count = state.unsent.len();
                state.unsent.retain(|d| !state.items.iter().any(|i| i.chat == d.chat && i.client_id() == d.client_id()));
                state.read = None;
                if count != state.unsent.len() { save(slot); }
                return true;
            }
            _ => state.unavailable = true,
        }
        state.read = None;
        return true;
    }
    if let Some(until) = state.next && until > Instant::now() {
        tx.wake_after(until.saturating_duration_since(Instant::now()));
        return false;
    }
    let dir = synthetic_teams_dir();
    if dir.as_ref().is_some_and(|d| !d.join("schedule-list-0.json").is_file()) { return false; }
    let (send, recv) = channel();
    state.read = Some(recv);
    state.next = Some(Instant::now() + Duration::from_secs(60));
    let session = session.clone();
    std::thread::spawn(move || { let _ = send.send(schedule::list(&session, dir.as_deref())); });
    tx.wake_after(Duration::from_millis(50));
    false
}

pub(crate) fn close(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).schedule.editor = None;
    s.on_overlay_closed(OVERLAY);
    tx.instant();
}

fn open(s: &mut App, tx: &mut Tx, form: Form, original: Option<Draft>) {
    let Some(owner) = active_session_id(s).map(str::to_owned) else { return };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.active_draft_session.as_ref() != Some(&owner) || slot.schedule.write.is_some() { return; }
    if let Some(item) = &original && slot.chat_by_session.get(&owner) != Some(&item.chat) { return; }
    if form == Form::Create && (slot.editing.is_some() || slot.formatting.form.is_some()
        || slot.importance.selection(&owner) == teams_core::domain::Importance::Urgent
        || slot.uploads.get(&owner).is_some_and(|items| !items.is_empty())) {
        return crate::status_toast::say(s, "Schedule message", "Finish editing or remove Urgent and file attachments first.");
    }
    let at = original.as_ref().map(|item| item.at).unwrap_or_else(|| now_ms() + 3_600_000);
    let message = match &original {
        Some(item) if item.html() => TextEdit::from_html(item.content()),
        Some(item) => TextEdit::new(item.content()),
        None => TextEdit::new(s.composer.text.as_str()),
    };
    slot.schedule.editor = Some(Editor { owner, form, original, when: TextEdit::new(&local_input(at)), message, error: None });
    s.composer.focused = false;
    s.on_overlay_opened(OVERLAY, tx.focused().map(str::to_owned));
    if form == Form::Edit { tx.focus("schedule-text", false); }
    if matches!(form, Form::Create | Form::Reschedule) { tx.focus("schedule-time", false); }
    tx.instant();
}

fn confirm(s: &mut App, tx: &mut Tx) {
    let active = active_session_id(s).map(str::to_owned);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let state = &mut slot.schedule;
    let Some(editor) = &mut state.editor else { return };
    if active.as_ref() != Some(&editor.owner) || slot.active_draft_session != active { return close(s, tx); }
    if slot.formatting.inflight.is_some() {
        editor.error = Some("Wait for the previous message to finish.".into());
        return;
    }
    let action = match editor.form {
        Form::Delete => Action::Delete,
        Form::SendNow => Action::SendNow,
        _ => Action::Save,
    };
    let at = if action == Action::Save {
        match schedule::send_time(&editor.when.text) {
            Ok(at) => at,
            Err(msg) => { editor.error = Some(msg.into()); return; }
        }
    } else { 0 };
    if let Some(mut draft) = editor.original.clone() {
        if !state.items.contains(&draft) && !state.unsent.contains(&draft) {
            editor.error = Some("This message changed. Reopen it to try again.".into());
            return;
        }
        if action == Action::Delete && draft.id.is_none() {
            state.remove(&draft);
            state.error = None;
            save(slot);
            return close(s, tx);
        }
        if action == Action::Save {
            if editor.form == Form::Edit {
                let content = if draft.html() { editor.message.to_html() } else { editor.message.text.clone() };
                if editor.message.text.trim().is_empty() || content.len() > 28_000 {
                    editor.error = Some("Enter a message of up to 28,000 bytes.".into());
                    return;
                }
                draft.edit(&content);
            }
            draft.at = at;
        }
        if !start(slot, draft, action) { return; }
    } else {
        if s.composer.text.trim().is_empty() && !slot.gif.drafts.contains_key(&editor.owner) {
            editor.error = Some("Write a message in the chat first.".into());
            return;
        }
        super::composer::submit(s, tx, Some(at));
        if s.kernel.slots.get(&TEAMS).schedule.write.is_none() { return; }
    }
    close(s, tx);
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(28.0).radius(6.0)
        .px(7.0).hover(p.hover).child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub(crate) fn button(p: &Pal) -> El {
    control(p, "teams-schedule", t!("rune.teams.schedule")).label(t!("rune.teams.scheduleMessage")).help(t!("rune.teams.scheduleMessage"))
        .on_press(|s: &mut App, tx: &mut Tx| open(s, tx, Form::Create, None))
}

pub(super) fn panel(s: &App, p: &Pal) -> Option<El> {
    let slot = s.kernel.slots.get(&TEAMS);
    let chat = slot.chat_by_session.get(active_session_id(s)?)?;
    let state = &slot.schedule;
    let mut panel = col().key("scheduled-panel").w_full().gap(3.0).padding(6.0).radius(8.0).fill(p.layer1);
    if let Some(write) = &state.write && write.draft.chat == *chat {
        return Some(panel.child(text(t!("rune.teams.waitingForTeams")).font(BODY).color(p.muted)));
    }
    let error = state.error.as_ref().filter(|(owner, _)| owner == chat).map(|(_, msg)| &**msg)
        .or(state.unavailable.then_some("Could not load scheduled messages."));
    if let Some(error) = error {
        panel = panel.child(row().center_y().child(text(error.to_owned()).font(CAPTION).color(p.danger).shrink().wrap())
            .child(control(p, "schedule-refresh", t!("rune.teams.refresh")).on_press(|s: &mut App, tx: &mut Tx| {
                let state = &mut s.kernel.slots.get_mut(&TEAMS).schedule;
                state.error = None;
                state.refresh();
                tx.instant();
            })));
    }
    let items: Vec<_> = state.unsent.iter().chain(&state.items).filter(|d| &d.chat == chat).collect();
    if items.is_empty() { return error.map(|_| panel); }
    let index = state.page % items.len();
    let item = items[index];
    let status = if item.id.is_none() { t!("rune.teams.notConfirmedLocal") } else if item.failed { t!("rune.teams.deliveryFailed") }
        else if item.at <= now_ms() { t!("rune.teams.awaitingDelivery") } else { t!("rune.teams.scheduled") };
    let heading = format!("{status} · {} · {}", local_input(item.at), t!("rune.teams.onlyYou"));
    let mut top = row().w_full().center_y().child(text(heading).key("schedule-status").font(BODY_MED)
        .color(if item.failed || item.id.is_none() { p.danger } else { p.info }).shrink().truncate()).child(el().grow(1.0));
    if items.len() > 1 {
        top = top.child(control(p, "schedule-next", &format!("{} / {}  ›", index + 1, items.len()))
            .on_press(move |s: &mut App, tx: &mut Tx| { s.kernel.slots.get_mut(&TEAMS).schedule.page = index + 1; tx.instant(); }));
    }
    let mut actions = row().w_full().gap(2.0).center_y();
    for (form, key, label) in [(Form::Edit, "schedule-edit", t!("common.edit")), (Form::Reschedule, "schedule-reschedule", t!("rune.teams.rescheduleAction")),
        (Form::SendNow, "schedule-now", t!("rune.teams.sendNow")), (Form::Delete, "schedule-delete", t!("common.delete"))] {
        if form == Form::Edit && !item.editable() || form == Form::SendNow && item.id.is_none() { continue; }
        let draft = item.clone();
        actions = actions.child(control(p, key, label).on_press(move |s: &mut App, tx: &mut Tx| open(s, tx, form, Some(draft.clone()))));
    }
    Some(panel.child(top).child(text(item.text()).key("schedule-content").font(BODY).color(p.text).truncate()).child(actions))
}

pub(crate) fn dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let Some(editor) = &s.kernel.slots.get(&TEAMS).schedule.editor else { return Vec::new() };
    let kit = opencode_ui::palette::kit(p);
    let (title, commit) = match editor.form {
        Form::Create => (t!("rune.teams.scheduleMessage"), t!("rune.teams.sendAtScheduled")),
        Form::Edit => (t!("rune.teams.editScheduled"), t!("rune.teams.saveChanges")),
        Form::Reschedule => (t!("rune.teams.reschedule"), t!("rune.teams.rescheduleAction")),
        Form::Delete => (t!("rune.teams.deleteThisMessage"), t!("common.delete")),
        Form::SendNow => (t!("rune.teams.sendNowQuestion"), t!("rune.teams.sendNow")),
    };
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("schedule-card").label(title).modal_tx(true, close).padding(16.0).gap(12.0)
        .child(text(title).font(BODY_MED).color(p.text));
    if editor.form == Form::Edit {
        card = card.child(TextInput::new(&editor.message).width(None).large().label(t!("rune.teams.messageLabel"))
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).schedule.editor.as_mut()?.message))
            .build(&kit).key("schedule-text"));
    } else {
        let preview = editor.original.as_ref().map(Draft::text).unwrap_or_else(|| editor.message.text.clone());
        card = card.child(text(preview).key("schedule-preview").font(BODY).color(p.text).truncate());
    }
    if !matches!(editor.form, Form::Delete | Form::SendNow) {
        card = card.child(text(t!("rune.teams.localTimeFormat")).font(CAPTION).color(p.muted))
            .child(TextInput::new(&editor.when).width(None).large().label(t!("rune.teams.localDateTime"))
                .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).schedule.editor.as_mut()?.when))
                .on_submit(confirm).build(&kit).key("schedule-time"));
        let mut choices = row().gap(6.0);
        for (key, label, minutes) in [("hour", t!("rune.teams.in1Hour"), 60), ("day", t!("rune.teams.in24Hours"), 1440), ("week", t!("rune.teams.in7Days"), 10080)] {
            choices = choices.child(control(p, &format!("schedule-{key}"), label).fill(p.layer1)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    if let Some(editor) = &mut s.kernel.slots.get_mut(&TEAMS).schedule.editor {
                        editor.when.replace_text(&local_input(now_ms() + minutes * 60_000));
                        editor.error = None;
                        tx.instant();
                    }
                }));
        }
        card = card.child(choices).child(text(t!("rune.teams.scheduleHint")).font(CAPTION).color(p.muted));
    }
    if let Some(error) = &editor.error { card = card.child(text(error.clone()).key("schedule-error").font(BODY).color(p.danger)); }
    card = card.child(row().gap(8.0).w_full().child(el().grow(1.0))
        .child(control(p, "schedule-cancel", t!("common.cancel")).on_press(close))
        .child(control(p, "schedule-confirm", commit).fill(p.info.alpha(0.2)).on_press(confirm)));
    widgets::sized_modal("schedule-message", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
