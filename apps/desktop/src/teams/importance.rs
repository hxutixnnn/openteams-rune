use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use opencode_ui::popup::{Item, Menu, MenuButton as _};
use opencode_i18n::t;
use rune::{El, Tx, row, text};
use serde_json::Value;
use teams_core::client::{arrival_ms, deleted, group::same_person, importance::{acknowledge, acknowledged, record_reminder}, now_ms};
use teams_core::domain::{Importance, Message};

use super::{BODY_MED, CAPTION, TEAMS, composer::active_session_id, lanes::{mark_read_after, synthetic_teams_dir}, sidebar::unread_count,
    util::{message_id_for, session_id_for}};
use crate::App;
use crate::palette::Pal;

#[derive(Default)]
pub(super) struct State {
    pub drafts: HashMap<String, Importance>,
    reminders: HashMap<String, Reminder>,
    read_through: HashMap<String, u64>,
    receipts: HashMap<String, Receipt>,
}

const INTERVAL: u64 = 120_000;
const WINDOW: u64 = 1_200_000;

struct Reminder {
    chat: String,
    id: String,
    start: u64,
    due: Option<u64>,
}

enum Receipt {
    Pending(Receiver<Result<(), String>>),
    Sent,
    Failed,
}

pub(super) fn now() -> u64 {
    synthetic_teams_dir().and_then(|dir| std::fs::read_to_string(dir.join("importance-clock.json")).ok())
        .and_then(|s| s.trim().parse().ok()).unwrap_or_else(|| now_ms().max(0) as u64)
}

impl State {
    pub fn selection(&self, sid: &str) -> Importance {
        self.drafts.get(sid).copied().unwrap_or_default()
    }

    pub fn arrive(&mut self, chat: &str, id: &str, at: Option<u64>) {
        if chat.is_empty() || id.is_empty() { return; }
        let time = now();
        let start = at.unwrap_or(time).min(time);
        let mid = message_id_for(chat, id);
        if time - start >= WINDOW || self.receipts.contains_key(&mid)
            || self.read_through.get(chat).is_some_and(|read| *read >= start) { return; }
        self.reminders.entry(mid).or_insert_with(|| Reminder {
            chat: chat.into(), id: id.into(), start, due: Some(time),
        });
    }

    pub fn dismiss(&mut self, chat: &str, id: &str) {
        let mid = message_id_for(chat, id);
        if let Some(alert) = self.reminders.get_mut(&mid) { alert.due = None; }
    }

    pub fn read(&mut self, chat: &str, through: u64) {
        let read = self.read_through.entry(chat.to_owned()).or_default();
        *read = (*read).max(through);
        for alert in self.reminders.values_mut() {
            if alert.chat == chat && alert.start <= through { alert.due = None; }
        }
    }
}

pub(super) fn reconcile(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return };
    for (sid, chat) in &slot.chat_by_session {
        let item = &s.fixture_run.fixture["teams"]["chats"][sid];
        let Some(at) = item["lastTime"].as_u64() else { continue };
        if item["unread"] == false {
            slot.importance.read(chat, at);
        } else if item["importance"] == "urgent" && item["lastSender"].as_str().is_some_and(|sender| {
            !sender.is_empty() && !same_person(sender, &session.account_id)
        }) && let Some(id) = item["lastId"].as_str() {
            if item["lastUrgentAcknowledged"] == true {
                slot.importance.dismiss(chat, id);
                slot.importance.receipts.insert(message_id_for(chat, id), Receipt::Sent);
            } else {
                slot.importance.arrive(chat, id, Some(at));
            }
        }
    }
}

pub(super) fn awaiting_view(messages: &[Message], account: &str) -> bool {
    let Some(latest) = messages.iter().max_by_key(|m| arrival_ms(&m.arrival)) else { return false };
    if same_person(&latest.sender_id, account) { return false; }
    let Some(props) = latest.properties.as_deref().and_then(|raw| serde_json::from_str::<Value>(raw).ok()) else { return false };
    Importance::parse(&props["importance"]) == Importance::Urgent && !deleted(&props) && !acknowledged(&props, account)
}

fn visible_receipts(s: &mut App) {
    let Some(sid) = active_session_id(s) else { return };
    let send_receipt = s.settings.teams_read_receipts;
    let Some(pending) = s.fixture_run.fixture["teams"]["chats"][sid]["pendingAcks"].as_array()
        .filter(|items| !items.is_empty()) else { return };
    if !crate::shell::view::session_timeline_visible(s) || (!crate::headless() && (s.window.hidden || !s.window.focused)) { return; }
    let slot = s.kernel.slots.get(&TEAMS);
    let Some(chat) = slot.chat_by_session.get(sid) else { return };
    let messages = &s.fixture_run.fixture["teams"]["messages"];
    let marks = s.timeline_fx.ends.recall.marks(sid);
    let mut visible = None;
    let mut acks = Vec::new();
    for mid in pending.iter().filter_map(Value::as_str) {
        if slot.importance.receipts.contains_key(mid) { continue; }
        let Some(id) = messages[mid]["messageId"].as_str().filter(|id| id.parse::<u64>().is_ok()) else { continue };
        if messages[mid]["chatId"].as_str() == Some(chat.as_str())
            && visible.get_or_insert_with(|| marks.visible()).contains(&format!("t-{mid}-0")) {
            acks.push((mid.to_owned(), id.to_owned()));
        }
    }
    if acks.is_empty() { return; }
    let chat = chat.clone();
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(session) = &slot.session else { return };
    let mut seen = Vec::new();
    for (mid, id) in acks {
        let (send, rx) = channel();
        slot.importance.dismiss(&chat, &id);
        slot.importance.receipts.insert(mid, Receipt::Pending(rx));
        seen.push((id, send));
    }
    let session = session.clone();
    let cache = slot.cache.clone();
    let dir = synthetic_teams_dir();
    std::thread::spawn(move || {
        if let Some(cache) = cache.filter(|_| dir.is_none()) {
            let messages = cache.load_messages(&chat);
            let latest = messages.iter().max_by_key(|m| arrival_ms(&m.arrival));
            if latest.is_some_and(|m| seen.iter().any(|(id, _)| *id == m.id)) {
                mark_read_after(&session, &cache, &chat, &messages, send_receipt);
            }
        }
        for (id, send) in seen {
            let _ = send.send(acknowledge(&session, &chat, &id, dir.as_deref()));
        }
    });
}

pub(super) fn poll(s: &mut App, tx: &mut Tx) -> bool {
    visible_receipts(s);
    let state = &mut s.kernel.slots.get_mut(&TEAMS).importance;
    let mut failed = false;
    for receipt in state.receipts.values_mut() {
        if let Receipt::Pending(rx) = receipt {
            match rx.try_recv() {
                Ok(Ok(())) => *receipt = Receipt::Sent,
                Err(TryRecvError::Empty) => tx.wake_after(Duration::from_millis(80)),
                _ => {
                    *receipt = Receipt::Failed;
                    failed = true;
                }
            }
        }
    }
    let mut due = Vec::new();
    if !state.reminders.is_empty() {
        let time = now();
        state.reminders.retain(|mid, reminder| {
            let elapsed = time.saturating_sub(reminder.start);
            if elapsed >= WINDOW { return false; }
            if reminder.due.is_some_and(|next| time >= next) {
                due.push((mid.clone(), reminder.chat.clone(), reminder.id.clone(), time));
                reminder.due = Some(reminder.start + (elapsed / INTERVAL + 1) * INTERVAL);
            }
            if let Some(at) = reminder.due { tx.wake_after(Duration::from_millis(at.saturating_sub(time))); }
            true
        });
    }
    if failed { crate::status_toast::fail(s, "Could not acknowledge an urgent message.", ""); }
    let changed = failed || !due.is_empty();
    for (mid, chat, id, time) in due {
        if synthetic_teams_dir().is_some() {
            if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
                record_reminder(&path, &chat, &id, time);
            }
        } else if !crate::windows::app_focused(s) && rune_notify::available() {
            let note = rune_notify::Notification::new(&mid, "Teams · URGENT")
                .body(t!("rune.teams.urgentNotificationBody")).sound(true).info("session", &session_id_for(&chat));
            if rune_notify::post(&note) { continue; }
        }
        crate::status_toast::say(s, t!("rune.teams.urgentBang"), t!("rune.teams.urgentNotificationBody"));
    }
    changed
}

fn selected(s: &App) -> Option<(&str, Importance)> {
    let sid = active_session_id(s)?;
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.editing.is_some() || slot.session.is_none() || slot.active_draft_session.as_deref() != Some(sid) {
        return None;
    }
    Some((sid, slot.importance.selection(sid)))
}

pub(super) fn urgent_allowed(s: &App, sid: &str) -> bool {
    let chat = &s.fixture_run.fixture["teams"]["chats"][sid];
    chat["chatType"] != "channel" && chat["roster"].as_array().is_some_and(|members| members.len() <= 20)
}

pub fn delivery_options(s: &App, p: &Pal) -> Option<El> {
    let (sid, choice) = selected(s)?;
    let sid = sid.to_owned();
    let urgent = urgent_allowed(s, &sid);
    let menu = Menu::new(t!("rune.teams.deliveryOptions")).above().min_width(206.0)
        .item(Item::new("standard", t!("rune.teams.standard")).radio(choice == Importance::Standard))
        .item(Item::new("important", t!("rune.teams.markImportant")).radio(choice == Importance::Important))
        .item(Item::new("urgent", if urgent { t!("rune.teams.urgent") } else { t!("rune.teams.urgentUnavailable") })
            .enabled(urgent).radio(choice == Importance::Urgent));
    let key = "teams-delivery-options";
    let (glyph, help) = match choice {
        Importance::Standard => ("!", t!("rune.teams.deliveryStandard")),
        Importance::Important => ("!", t!("rune.teams.deliveryImportant")),
        Importance::Urgent => ("!!", t!("rune.teams.deliveryUrgent")),
    };
    let color = if choice == Importance::Standard { p.muted } else { p.danger };
    Some(row().key(key).role("button").label(help).help(help).center().h(28.0).min_w(28.0)
        .radius(6.0).hover(p.hover).child(text(glyph).font(BODY_MED).color(color))
        .menu_button(key, move |s: &mut App, tx: &mut Tx| {
            let sid = sid.clone();
            crate::popup::open_drawn(s, menu.clone(), key, tx, move |s, picked, tx| {
                if !selected(s).is_some_and(|(current, _)| current == sid) { return; }
                let value = match picked {
                    Some("standard") => Importance::Standard,
                    Some("important") => Importance::Important,
                    Some("urgent") if urgent_allowed(s, &sid) => Importance::Urgent,
                    _ => return,
                };
                let drafts = &mut s.kernel.slots.get_mut(&TEAMS).importance.drafts;
                if value == Importance::Standard { drafts.remove(&sid); }
                else { drafts.insert(sid.clone(), value); }
                tx.instant();
                tx.focus("prompt", false);
            });
        }))
}

fn banner(p: &Pal, importance: Importance, key: String, compose: bool) -> Option<El> {
    let (mark, label) = match importance {
        Importance::Standard => return None,
        Importance::Important => ("!", t!("rune.teams.importantBang")),
        Importance::Urgent => ("!!", t!("rune.teams.urgentBang")),
    };
    let note = (compose && importance == Importance::Urgent).then(|| {
        text(t!("rune.teams.urgentWarning")).font(CAPTION).color(p.text).wrap().shrink()
    });
    Some(row().key(key).gap(7.0).center_y().px(8.0).py(4.0).radius(5.0).fill(p.danger.alpha(0.09))
        .child(text(mark).font(BODY_MED).color(p.danger))
        .child(text(label).font(BODY_MED).color(p.danger)).children(note))
}

pub(super) fn compose_mark(s: &App, p: &Pal) -> Option<El> {
    banner(p, selected(s)?.1, "teams-compose-importance".into(), true)
}

pub(super) fn message_mark(p: &Pal, meta: &Value, id: &str) -> Option<El> {
    banner(p, Importance::parse(&meta["importance"]), format!("teams-importance-{id}"), false)
}

pub fn sidebar_importance(s: &App, p: &Pal, sid: &str) -> Option<El> {
    let chat = &s.fixture_run.fixture["teams"]["chats"][sid];
    let last = &chat["latestImportance"];
    let mut mark = if last["at"].as_u64() > chat["lastTime"].as_u64() {
        Importance::parse(&last["value"])
    } else {
        Importance::parse(&chat["importance"])
    };
    if unread_count(s, sid) > 0 {
        let unread = Importance::parse(&chat["unreadImportance"]);
        if unread == Importance::Urgent || mark == Importance::Standard { mark = unread; }
    }
    let (glyph, label) = match mark {
        Importance::Standard => return None,
        Importance::Important => ("!", t!("rune.teams.important")),
        Importance::Urgent => ("!!", t!("rune.teams.urgent")),
    };
    Some(text(glyph).font(BODY_MED).color(p.danger).label(label).help(label).key(format!("teams-chat-importance-{sid}")))
}
