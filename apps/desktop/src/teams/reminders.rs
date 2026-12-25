use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_kernel::AppOverlays;
use opencode_ui::widgets;
use opencode_i18n::t;
use rune::{Cx, El, TextEdit, Tx, col, el, row, text};
use rune_kit::TextInput;
use serde::{Deserialize, Serialize};
use teams_core::client::{now_ms, reminders, status::local_input};
use teams_core::domain::Session;

use super::{BODY, BODY_MED, CAPTION, TEAMS, TeamsSlot, lanes::synthetic_teams_dir, util::{message_id_for, session_id_for}};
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
    #[serde(default)]
    identifier: String,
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

fn identifier(session: &Session, reminder: &Reminder) -> String {
    let digest = teams_core::cache::digest_of(&[&reminder.chat, &reminder.id]);
    format!("teams-reminder-{}-{}", session.account_id, &digest[..24])
}

fn save(slot: &TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let items: Vec<_> = slot.reminders.items.values().collect();
        let _ = cache.save_json(STORE, &items);
    }
}

fn schedule_item(item: &Reminder, preview: bool, sound: bool, synthetic: bool, outbound: Option<&std::ffi::OsStr>, delay: f64) {
    let body = if preview { item.preview.clone() } else { t!("rune.teams.reminderDue").to_string() };
    if synthetic {
        if let Some(path) = outbound {
            reminders::record_schedule(path, &item.identifier, &item.chat, &item.id, item.due, "Teams · Reminder", &body, sound);
        }
    } else {
        teams_core::notify::schedule("Teams · Reminder", &body, &item.chat, &item.identifier, delay, sound);
    }
}

fn cancel_item(item: &Reminder, synthetic: bool, outbound: Option<&std::ffi::OsStr>) {
    if item.identifier.is_empty() { return; }
    if synthetic {
        if let Some(path) = outbound {
            reminders::record_cancel(path, &item.identifier, &item.chat, &item.id);
        }
    } else {
        teams_core::notify::cancel(&item.identifier);
    }
}

pub(super) fn reset(s: &mut App) {
    let old = std::mem::take(&mut s.kernel.slots.get_mut(&TEAMS).reminders);
    if old.editor.is_some() {
        s.on_overlay_closed(OVERLAY);
    }
    let synthetic = synthetic_teams_dir().is_some();
    let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
    for item in old.items.values() {
        cancel_item(item, synthetic, outbound.as_deref());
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
    let label = if item.fired { t!("rune.teams.reminderDue").to_string() } else { format!("{} · {}", t!("rune.teams.reminder"), local_input(item.due)) };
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
            identifier: String::new(),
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

fn jump(s: &mut App, tx: &mut Tx, key: &str) {
    let Some(item) = s.kernel.slots.get(&TEAMS).reminders.items.get(key).cloned() else { return };
    let sid = session_id_for(&item.chat);
    if !s.sessions.iter().any(|info| info.id.as_str() == sid) {
        crate::status_toast::fail(s, "Could not open this chat.", "Teams has not listed it yet.");
        return;
    }
    if !s.route.is_session(&sid) {
        s.open(&sid, tx);
    }
    let mid = message_id_for(&item.chat, &item.id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.highlighted_message = Some(mid.clone());
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
    crate::plugin_host::services::timeline::scroll_to_message(s, sid, mid, true, tx);
    tx.instant();
}

pub fn due_section(s: &App, p: &Pal) -> Option<El> {
    if !cfg!(unix) { return None; }
    let slot = s.kernel.slots.get(&TEAMS);
    let time = now();
    let items: Vec<(String, Reminder)> = slot.reminders.items.iter()
        .filter(|(_, item)| item.due <= time)
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect();
    if items.is_empty() { return None; }
    let mut section = col().key("teams-reminders-due").w_full().gap(2.0).pt(8.0)
        .child(row().key("teams-reminders-due-header").w_full().h(24.0).px(8.0).center_y()
            .child(text(t!("rune.teams.remindersDue")).font(CAPTION).color(p.muted)));
    for (key, item) in items {
        let target = key.clone();
        let title = s.sessions.iter().find(|info| info.id.as_str() == session_id_for(&item.chat))
            .map_or_else(|| item.chat.clone(), |info| info.title.to_string());
        section = section.child(row().key(format!("teams-reminder-due-{key}")).role("button")
            .label(format!("Open reminder in {}", title)).w_full().min_h(30.0).px(8.0).py(3.0).gap(8.0).center_y()
            .radius(6.0).hover(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| jump(s, tx, &target))
            .child(text(format!("{title} · {}", item.preview)).font(CAPTION).color(p.text).grow(1.0).shrink().truncate()));
    }
    Some(section)
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if !cfg!(unix) { return false; }
    let preview = s.settings.teams_notify_preview;
    let sound = s.settings.teams_notify_sound;
    let synthetic = synthetic_teams_dir().is_some();
    let outbound = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND");
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = slot.session.clone() else { return false };
    let mut changed = false;
    let time = now();
    if !slot.reminders.loaded {
        let items = slot.cache.as_ref().and_then(|cache| cache.load_json::<Vec<Reminder>>(STORE)).unwrap_or_default();
        slot.reminders.items = items.into_iter().map(|item| (key(&item), item)).collect();
        slot.reminders.loaded = true;
        changed = true;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        let keys: Vec<String> = slot.reminders.items.keys().cloned().collect();
        let mut dirty = false;
        for key in keys {
            let Some(item) = slot.reminders.items.get_mut(&key) else { continue };
            if item.identifier.is_empty() {
                item.identifier = identifier(&session, item);
                dirty = true;
            }
            if item.fired { continue; }
            if item.due <= time {
                item.fired = true;
                dirty = true;
                cancel_item(item, synthetic, outbound.as_deref());
                if synthetic && let Some(path) = outbound.as_deref() {
                    reminders::record_reconciled(path, &item.chat, &item.id, item.due);
                }
            } else {
                let item = item.clone();
                schedule_item(&item, preview, sound, synthetic, outbound.as_deref(), ((item.due - time) as f64 / 1000.0).max(1.0));
            }
        }
        if dirty {
            save(slot);
        }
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
                let old = if write.clear {
                    slot.reminders.items.remove(&write.key)
                } else {
                    slot.reminders.items.get(&write.key).cloned()
                };
                if let Some(old) = &old {
                    cancel_item(old, synthetic, outbound.as_deref());
                }
                if !write.clear {
                    let mut reminder = write.reminder.clone();
                    if reminder.identifier.is_empty() {
                        reminder.identifier = identifier(&session, &reminder);
                    }
                    schedule_item(&reminder, preview, sound, synthetic, outbound.as_deref(), ((reminder.due - time) as f64 / 1000.0).max(1.0));
                    slot.reminders.items.insert(write.key.clone(), reminder);
                }
                save(slot);
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                toast = Some((true, String::from(if write.clear { t!("rune.teams.reminderRemoved") } else { t!("rune.teams.reminderSet") })));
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
            if let Some(item) = slot.reminders.items.remove(&key) {
                cancel_item(&item, synthetic, outbound.as_deref());
            }
        }
        save(slot);
        changed = true;
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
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
        if synthetic {
            if let Some(path) = outbound.as_deref() {
                reminders::record_due(&path, &item.chat, &item.id, time);
            }
        }
        let body = if preview { item.preview.clone() } else { t!("rune.teams.reminderDue").to_string() };
        crate::status_toast::say(s, t!("rune.teams.reminderDue"), &body);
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
        .key("reminder-card").label(t!("rune.teams.customDueTitle")).modal_tx(true, close).padding(16.0).gap(12.0)
        .child(text(t!("rune.teams.customDateTime")).font(BODY_MED).color(p.text))
        .child(text(t!("rune.teams.localTimeFormat")).font(CAPTION).color(p.muted))
        .child(TextInput::new(&editor.when).width(None).large().label(t!("rune.teams.localDateTime"))
            .on_edit_opt(|s: &mut App| Some(&mut s.kernel.slots.get_mut(&TEAMS).reminders.editor.as_mut()?.when))
            .on_submit(confirm).build(&kit).key("reminder-time"));
    if let Some(error) = &editor.error {
        card = card.child(text(error.clone()).key("reminder-error").font(BODY).color(p.danger));
    }
    card = card.child(row().gap(8.0).w_full().child(el().grow(1.0))
        .child(control(p, "reminder-cancel", t!("common.cancel")).on_press(close))
        .child(control(p, "reminder-confirm", t!("rune.teams.setReminder")).fill(p.info.alpha(0.2)).on_press(confirm)));
    widgets::sized_modal("reminder-custom", p, widgets::DialogSize::Normal, widgets::Fit::Anchored,
        widgets::dialog_window(cx, s.effective_zoom()), card)
}
