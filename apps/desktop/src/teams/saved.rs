use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, Tx, col, row, text};
use rune_kit::ScrollBar;
use teams_core::client::{saved::{self, Entry}, search::{Hit, load_message}};
use teams_core::domain::Message;

use super::composer::active_session_id;
use super::lanes::synthetic_teams_dir;
use super::util::message_id_for;
use super::{BODY, BODY_MED, CAPTION, TEAMS};
use crate::App;
use crate::palette::Pal;

pub const SAVED_OVERLAY_ID: &str = "dialog.teams_saved";

enum Task {
    List(Receiver<Result<Vec<Entry>, String>>),
    Write(Entry, bool, Receiver<Result<(), String>>),
    Jump(Hit, Receiver<Result<Message, String>>),
}

#[derive(Default)]
pub(super) struct Saved {
    open: bool,
    items: Vec<Entry>,
    task: Option<Task>,
    error: Option<String>,
    pub refresh_due: Option<Instant>,
}

impl Saved {
    fn find(&self, chat: &str, id: &str) -> Option<&Entry> {
        self.items.iter().find(|item| item.hit.chat == chat && item.hit.id == id)
    }
}

pub(super) fn reset(s: &mut App) {
    let saved = &mut s.kernel.slots.get_mut(&TEAMS).saved;
    if std::mem::take(saved).open { s.on_overlay_closed(SAVED_OVERLAY_ID); }
}

pub(super) fn menu(s: &App, meta: &serde_json::Value) -> Option<(&'static str, &'static str)> {
    let slot = s.kernel.slots.get(&TEAMS);
    let chat = slot.chat_by_session.get(active_session_id(s)?)?;
    let id = meta["messageId"].as_str()?;
    id.parse::<u64>().ok()?;
    if slot.saved.find(chat, id).is_some() {
        Some(("unsave", "Unsave this message"))
    } else {
        Some(("save", "Save this message"))
    }
}

pub(super) fn change(s: &mut App, tx: &mut Tx, sid: &str, mid: &str, save: bool) {
    let slot = s.kernel.slots.get(&TEAMS);
    let meta = &s.fixture_run.fixture["teams"]["messages"][mid];
    let (Some(chat), Some(id)) = (slot.chat_by_session.get(sid), meta["messageId"].as_str()) else { return };
    let entry = match (slot.saved.find(chat, id), save) {
        (Some(entry), false) => entry.clone(),
        (None, true) => Entry {
            root: meta["parentMessageId"].as_str().filter(|v| !v.is_empty()).unwrap_or(id).to_owned(),
            hit: Hit {
                chat: chat.clone(), id: id.to_owned(),
                title: s.sessions.iter().find(|info| info.id.as_str() == sid)
                    .map_or_else(|| chat.clone(), |info| info.title.to_string()),
                sender: meta["sender"].as_str().unwrap_or("Unknown").to_owned(),
                preview: slot.edited_text.get(mid).cloned()
                    .unwrap_or_else(|| meta["preview"].as_str().unwrap_or_default().to_owned()),
            },
        },
        _ => return,
    };
    write(s, tx, entry, save);
}

fn write(s: &mut App, tx: &mut Tx, entry: Entry, save: bool) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if matches!(slot.saved.task, Some(Task::Write(..) | Task::Jump(..))) {
        crate::status_toast::fail(s, "Wait for the current change to finish.", "");
        return;
    }
    let (send, recv) = channel();
    slot.saved.error = None;
    slot.saved.task = Some(Task::Write(entry.clone(), save, recv));
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let _ = send.send(saved::set(&session, &entry, save, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

fn jump(s: &mut App, tx: &mut Tx, hit: Hit) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if slot.saved.task.is_some() { return; }
    let (send, recv) = channel();
    slot.saved.task = Some(Task::Jump(hit.clone(), recv));
    slot.saved.error = None;
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let _ = send.send(load_message(&session, &hit, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() { return false; }
    let state = &mut slot.saved;
    if state.task.is_none() {
        if state.refresh_due.is_some_and(|due| due > Instant::now()) { return false; }
        let dir = synthetic_teams_dir();
        state.refresh_due = Some(Instant::now() + Duration::from_secs(120));
        if dir.as_ref().is_some_and(|path| !path.join("saved-0.json").exists()) { return false; }
        let Some(session) = slot.session.clone() else { return false };
        let cache = slot.cache.clone();
        let (send, recv) = channel();
        state.task = Some(Task::List(recv));
        state.error = None;
        std::thread::spawn(move || {
            let result = saved::list(&session, dir.as_deref()).map(|mut items| {
                if let Some(cache) = cache {
                    let chats = cache.load_chats();
                    for entry in &mut items {
                        if let Some(chat) = chats.iter().find(|c| c.id == entry.hit.chat && !c.title.is_empty()) {
                            entry.hit.title.clone_from(&chat.title);
                        }
                    }
                }
                items
            });
            let _ = send.send(result);
        });
    }
    tx.wake_after(Duration::from_millis(40));
    match &state.task {
        Some(Task::List(rx)) => match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            result => {
                match result.unwrap_or_else(|_| Err("Could not load saved messages.".into())) {
                    Ok(items) => state.items = items,
                    Err(error) => state.error = Some(error),
                }
                state.task = None;
            }
        },
        Some(Task::Write(entry, save, rx)) => match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            result => {
                let (entry, save) = (entry.clone(), *save);
                state.task = None;
                match result.unwrap_or_else(|_| Err("Saved messages interrupted.".into())) {
                    Ok(()) => {
                        state.items.retain(|i| i.hit.chat != entry.hit.chat || i.hit.id != entry.hit.id);
                        if save { state.items.insert(0, entry); }
                        state.refresh_due = Some(Instant::now() + Duration::from_secs(20));
                        crate::status_toast::succeed(s, if save { "Message saved" } else { "Message unsaved" }, "");
                    }
                    Err(error) if state.open => state.error = Some(error),
                    Err(error) => { crate::status_toast::fail(s, &error, ""); }
                }
            }
        },
        Some(Task::Jump(hit, rx)) => match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            result => {
                let hit = hit.clone();
                state.task = None;
                let loaded = result.unwrap_or_else(|_| Err("Could not open this message.".into()));
                match loaded.and_then(|message| super::search::reveal(s, tx, &hit, message)) {
                    Ok(()) => close_saved(s, tx),
                    Err(error) => s.kernel.slots.get_mut(&TEAMS).saved.error = Some(error),
                }
                return true;
            }
        },
        None => return false,
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    true
}

pub(super) fn button(s: &App, p: &Pal) -> Option<El> {
    s.kernel.slots.get(&TEAMS).session.as_ref()?;
    Some(control(p, "teams-saved", "Saved").on_press(|s: &mut App, tx: &mut Tx| {
        let state = &mut s.kernel.slots.get_mut(&TEAMS).saved;
        state.open = true;
        if state.error.is_some() { state.refresh_due = None; }
        s.on_overlay_opened(SAVED_OVERLAY_ID, tx.focused().map(str::to_owned));
        tx.instant();
    }))
}

pub fn close_saved(s: &mut App, tx: &mut Tx) {
    let state = &mut s.kernel.slots.get_mut(&TEAMS).saved;
    state.open = false;
    if matches!(state.task, Some(Task::Jump(..))) { state.task = None; }
    s.on_overlay_closed(SAVED_OVERLAY_ID);
    tx.instant();
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(26.0)
        .radius(6.0).px(9.0).fill(p.layer1).hover(p.hover)
        .child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub fn saved_dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let state = &s.kernel.slots.get(&TEAMS).saved;
    if !state.open { return Vec::new(); }
    let mut card = widgets::dialog_card(p, widgets::DialogKind::List)
        .key("teams-saved-dialog").label("Saved").modal_tx(true, close_saved).padding(16.0).gap(12.0)
        .child(row().w_full().center_y().gap(8.0)
            .child(text("Saved").font(BODY_MED).color(p.text).grow(1.0))
            .child(control(p, "teams-saved-refresh", "Refresh").on_press(|s: &mut App, tx: &mut Tx| {
                s.kernel.slots.get_mut(&TEAMS).saved.refresh_due = None;
                tx.instant();
            }))
            .child(control(p, "teams-saved-close", "Close").on_press(close_saved)));
    let message = match &state.task {
        Some(Task::List(_)) => Some("Loading saved messages…"),
        Some(Task::Jump(..)) => Some("Opening message…"),
        Some(Task::Write(..)) => Some("Updating saved messages…"),
        None if state.error.is_some() => state.error.as_deref(),
        None if state.items.is_empty() => Some("No saved messages yet"),
        None => None,
    };
    if let Some(label) = message {
        card = card.child(text(label.to_owned()).font(BODY).color(p.muted));
    }
    let mut rows = col().w_full().gap(6.0).max_h(440.0).shrink();
    for entry in &state.items {
        let hit = entry.hit.clone();
        let key = message_id_for(&hit.chat, &hit.id);
        let remove = entry.clone();
        rows = rows.child(row().w_full().center_y().gap(8.0)
            .child(col().key(format!("teams-saved-open-{key}")).role("button")
                .label(format!("Go to message from {} in {}", hit.sender, hit.title))
                .grow(1.0).shrink().min_w(0.0).radius(6.0).padding(10.0).gap(5.0).hover(p.hover)
                .child(text(format!("{} · {}", hit.sender, hit.title)).font(BODY_MED).color(p.text).truncate())
                .child(text(hit.preview.clone()).font(BODY).color(p.muted).truncate())
                .on_press(move |s: &mut App, tx: &mut Tx| jump(s, tx, hit.clone())))
            .child(control(p, &format!("teams-saved-remove-{key}"), "Unsave")
                .on_press(move |s: &mut App, tx: &mut Tx| write(s, tx, remove.clone(), false))));
    }
    if !state.items.is_empty() { card = card.child(rows.scroll_bar_hover("teams-saved-scroll")); }
    widgets::sized_modal("teams-saved-view", p, widgets::DialogSize::Large, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
