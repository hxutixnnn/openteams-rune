use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use rune::{Cx, El, TextEdit, Tx, el, row, text};
use rune_kit::TextInput;
use serde::{Deserialize, Serialize};
use teams_core::client::{now_ms, reminders, status::local_input};

use super::{BODY, BODY_MED, CAPTION, TEAMS, TeamsSlot, lanes::synthetic_teams_dir, util::message_id_for};
use crate::App;
use crate::palette::Pal;

pub(crate) const OVERLAY: &str = "dialog.teams_reminder";
const STORE: &str = "reminders.json";

#[derive(Clone, Serialize, Deserialize)]
struct Reminder {
    chat: String,
    id: String,
    root: String,
    due: i64,
    preview: String,
    #[serde(default)]
    fired: bool,
}

struct Write {
    key: String,
    reminder: Reminder,
    clear: bool,
    result: Receiver<Result<(), String>>,
}

struct Editor {
    key: String,
    reminder: Reminder,
    when: TextEdit,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    items: BTreeMap<String, Reminder>,
    loaded: bool,
    write: Option<Write>,
    editor: Option<Editor>,
}

fn key(reminder: &Reminder) -> String {
    message_id_for(&reminder.chat, &reminder.id)
}

fn save(slot: &TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let items: Vec<_> = slot.reminders.items.values().collect();
        let _ = cache.save_json(STORE, &items);
    }
}

pub(super) fn reset(s: &mut App) {
    let old = std::mem::take(&mut s.kernel.slots.get_mut(&TEAMS).reminders);
    if old.editor.is_some() {
        s.on_overlay_closed(OVERLAY);
    }
}

fn now() -> i64 {
    synthetic_teams_dir().and_then(|dir| std::fs::read_to_string(dir.join("reminder-clock.json")).ok())
        .and_then(|raw| raw.trim().parse().ok()).unwrap_or_else(now_ms)
}

pub(super) fn contains(s: &App, meta: &serde_json::Value) -> bool {
    if !cfg!(unix) { return false; }
    let (Some(chat), Some(id)) = (meta["chatId"].as_str(), meta["messageId"].as_str()) else { return false };
    let slot = s.kernel.slots.get(&TEAMS);
    !slot.message_deleted(meta) && slot.reminders.items.contains_key(&message_id_for(chat, id))
}

pub(super) fn mark(s: &App, p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    if !cfg!(unix) || s.kernel.slots.get(&TEAMS).message_deleted(meta) { return None; }
    let chat = meta["chatId"].as_str()?;
    let mid = meta["messageId"].as_str()?;
    let item = s.kernel.slots.get(&TEAMS).reminders.items.get(&message_id_for(chat, mid))?;
    let label = if item.fired { "Reminder due".to_string() } else { format!("Reminder · {}", local_input(item.due)) };
    Some(text(label).key(format!("teams-reminder-{id}")).font(CAPTION).color(p.info))
}

pub(super) fn choose(s: &mut App, tx: &mut Tx, sid: &str, mid: &str, action: &str) {
    if !cfg!(unix) { return; }
    let prepared = {
        let slot = s.kernel.slots.get(&TEAMS);
        let meta = &s.fixture_run.fixture["teams"]["messages"][mid];
        let (Some(chat), Some(id)) = (slot.chat_by_session.get(sid), meta["messageId"].as_str()) else { return };
        if id.parse::<u64>().is_err() { return; }
        let root = meta["replyChainId"].as_str().filter(|value| !value.is_empty())
            .or_else(|| meta["parentMessageId"].as_str().filter(|value| !value.is_empty()))
            .unwrap_or(id).to_string();
        let key = message_id_for(chat, id);
        let reminder = slot.reminders.items.get(&key).cloned().unwrap_or_else(|| Reminder {
            chat: chat.clone(),
            id: id.to_string(),
            root,
            due: 0,
            preview: slot.edited_text.get(mid).cloned()
                .unwrap_or_else(|| meta["preview"].as_str().unwrap_or_default().to_string()),
            fired: false,
        });
        (key, reminder)
    };
    let (key, mut reminder) = prepared;
    match action {
        "reminder-remove" => start(s, tx, key, reminder, true),
        "reminder-custom" => {
            let initial = if reminder.due > now() { reminder.due } else { now() + 3_600_000 };
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if slot.reminders.write.is_some() {
                crate::status_toast::fail(s, "Wait for the current reminder change to finish.", "");
                return;
            }
            slot.reminders.editor = Some(Editor {
                key,
                reminder,
                when: TextEdit::new(&local_input(initial)),
                error: None,
            });
            s.on_overlay_opened(OVERLAY, tx.focused().map(str::to_owned));
            tx.focus("reminder-time", false);
            tx.instant();
        }
        _ => {
            let Some(name) = action.strip_prefix("reminder-") else { return };
            let Some(due) = reminders::preset(name, now()) else { return };
            reminder.due = due;
            reminder.fired = false;
            start(s, tx, key, reminder, false);
        }
    }
}

fn start(s: &mut App, tx: &mut Tx, key: String, reminder: Reminder, clear: bool) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return };
    if slot.reminders.write.is_some() {
        crate::status_toast::fail(s, "Wait for the current reminder change to finish.", "");
        return;
    }
    let (send, result) = channel();
    slot.reminders.write = Some(Write { key, reminder: reminder.clone(), clear, result });
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        let due = (!clear).then_some(reminder.due);
        let _ = send.send(reminders::set(&session, &reminder.chat, &reminder.root, &reminder.id, due, dir.as_deref()));
    });
    tx.wake_after(Duration::from_millis(40));
    tx.instant();
}

pub(crate) fn close(s: &mut App, tx: &mut Tx) {
    s.kernel.slots.get_mut(&TEAMS).reminders.editor = None;
    s.on_overlay_closed(OVERLAY);
    tx.instant();
}

fn confirm(s: &mut App, tx: &mut Tx) {
    let prepared = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let Some(editor) = &mut slot.reminders.editor else { return };
        match reminders::custom_time(&editor.when.text, now()) {
            Ok(at) => {
                let mut reminder = editor.reminder.clone();
                reminder.due = at;
                reminder.fired = false;
                (editor.key.clone(), reminder)
            }
            Err(error) => {
                editor.error = Some(error.into());
                tx.instant();
                return;
            }
        }
    };
    close(s, tx);
    start(s, tx, prepared.0, prepared.1, false);
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if !cfg!(unix) { return false; }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.is_none() { return false; }
    let mut changed = false;
    if !slot.reminders.loaded {
        let items = slot.cache.as_ref().and_then(|cache| cache.load_json::<Vec<Reminder>>(STORE)).unwrap_or_default();
        slot.reminders.items = items.into_iter().map(|item| (key(&item), item)).collect();
        slot.reminders.loaded = true;
        changed = true;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
    let mut toast = None;
    if slot.reminders.write.is_some() {
        tx.wake_after(Duration::from_millis(40));
        let result = {
            let write = slot.reminders.write.as_ref().unwrap();
            match write.result.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(_) => Err("Teams did not confirm this reminder change.".to_string()),
                Ok(result) => result,
            }
        };
        let write = slot.reminders.write.take().unwrap();
        match result {
            Ok(()) => {
                if write.clear {
                    slot.reminders.items.remove(&write.key);
                } else {
                    slot.reminders.items.insert(write.key.clone(), write.reminder.clone());
                }
                save(slot);
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                toast = Some((true, String::from(if write.clear { "Reminder removed" } else { "A reminder has been set." })));
            }
            Err(error) => {
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                toast = Some((false, error));
            }
        }
        changed = true;
    }
    let deleted: Vec<String> = {
        let messages = &s.fixture_run.fixture["teams"]["messages"];
        slot.reminders.items.keys().filter(|key| {
            messages.get(*key).is_some_and(|meta| slot.message_deleted(meta))
        }).cloned().collect()
    };
    if !deleted.is_empty() {
        for key in deleted {
            slot.reminders.items.remove(&key);
        }
        save(slot);
        changed = true;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
    let time = now();
    let mut due = Vec::new();
    for item in slot.reminders.items.values_mut() {
        if item.fired { continue; }
        if item.due <= time {
            item.fired = true;
            due.push(item.clone());
        } else {
            tx.wake_after(Duration::from_millis((item.due - time) as u64));
        }
    }
    if !due.is_empty() {
        save(slot);
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
    if let Some((success, message)) = toast {
        if success {
            crate::status_toast::succeed(s, &message, "");
        } else {
            crate::status_toast::fail(s, &message, "");
        }
    }
    if due.is_empty() { return changed; }
    for item in due {
        if synthetic_teams_dir().is_some() {
            if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
                reminders::record_due(&path, &item.chat, &item.id, time);
            }
        } else if !crate::windows::app_focused(s) {
            teams_core::notify::post("Teams · Reminder due", &item.preview, &item.chat, &key(&item), s.settings.teams_notify_sound);
        }
        crate::status_toast::say(s, "Reminder due", &item.preview);
    }
    true
}

fn control(p: &Pal, key: &str, label: &str) -> El {
    row().key(key.to_owned()).role("button").label(label.to_owned()).center().h(28.0).radius(6.0)
        .px(7.0).hover(p.hover).child(text(label.to_owned()).font(CAPTION).color(p.text))
}

pub(crate) fn dialog(s: &App, p: &Pal, cx: &Cx<App>) -> Vec<El> {
    let Some(editor) = &s.kernel.slots.get(&TEAMS).reminders.editor else { return Vec::new() };
    let kit = opencode_ui::palette::kit(p);
    let mut card = widgets::dialog_card(p, widgets::DialogKind::Form)
        .key("reminder-card").label("Set your custom due date").modal_tx(true, close).padding(16.0).gap(12.0)
        .child(text("Set your custom date and time").font(BODY_MED).color(p.text))
        .child(text("Local date and time · YYYY-MM-DD HH:MM").font(CAPTION).color(p.muted))
        .child(TextInput::new(&editor.when).width(None).large().label("Local date and time")
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).reminders.editor.as_mut()?.when))
            .on_submit(confirm).build(&kit).key("reminder-time"));
    if let Some(error) = &editor.error {
        card = card.child(text(error.clone()).key("reminder-error").font(BODY).color(p.danger));
    }
    card = card.child(row().gap(8.0).w_full().child(el().grow(1.0))
        .child(control(p, "reminder-cancel", "Cancel").on_press(close))
        .child(control(p, "reminder-confirm", "Set reminder").fill(p.info.alpha(0.2)).on_press(confirm)));
    widgets::sized_modal("reminder-custom", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
