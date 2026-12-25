use opencode_ui::popup::{Align, Item, Menu, MenuButton as _};
use rune_theme_opencode::icons as ic;

use opencode_i18n::date::{self, Style};
use opencode_i18n::t;
use rune::{El, Tx, col, el, row, text};

use crate::App;
use crate::palette::Pal;

use super::{BODY, BODY_MED, CAPTION, TEAMS};
use super::content::{jumbo_row, quick_reactions, reaction_strip};
use super::lanes::{deliver_outbox, push_transcript};
use super::sidebar::{is_compact_density, mark_read, unread_count};
use super::controls::is_message_pinned;
use super::composer::active_session_id;

fn date_divider_label(ms: i64, now_ms: i64) -> String {
    let msg_day = teams_core::client::local_day(ms as u64);
    let today = teams_core::client::local_day(now_ms as u64);
    if msg_day == today {
        t!("sidebar.recent.group.date.today").to_string()
    } else if msg_day == today - 1 {
        t!("sidebar.recent.group.date.yesterday").to_string()
    } else {
        date::format(Style::MonthDayYear, opencode_ui::style::moment(rune::LocalTime::at(ms)))
    }
}

fn date_divider(p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    if meta["newDay"] != true {
        return None;
    }
    let ms = meta["at"].as_i64().filter(|v| *v > 0)?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(ms);
    let label = date_divider_label(ms, now_ms);
    Some(
        row()
            .key(format!("teams-date-divider-{id}"))
            .w_full()
            .py(6.0)
            .gap(10.0)
            .center_y()
            .child(el().h(1.0).grow(1.0).fill(p.layer1))
            .child(
                row()
                    .px(10.0)
                    .py(2.0)
                    .radius(999.0)
                    .fill(p.layer1)
                    .child(text(label).key(format!("teams-date-label-{id}")).font(CAPTION).color(p.muted)),
            )
            .child(el().h(1.0).grow(1.0).fill(p.layer1)),
    )
}

fn unread_divider(s: &App, p: &Pal, id: &str) -> Option<El> {
    let sid = active_session_id(s)?;
    let count = unread_count(s, sid);
    if count == 0 {
        return None;
    }
    let incoming = s.fixture_run.fixture["teams"]["chats"][sid]["incomingIds"].as_array()?;
    if incoming.is_empty() {
        return None;
    }
    let idx = incoming.len().saturating_sub(count);
    if incoming.get(idx).and_then(|v| v.as_str()) != Some(id) {
        return None;
    }
    let sid_owned = sid.to_string();
    Some(
        row()
            .key(format!("teams-unread-divider-{id}"))
            .w_full()
            .py(6.0)
            .gap(10.0)
            .center_y()
            .child(el().h(1.0).grow(1.0).fill(p.danger.alpha(0.55)))
            .child(
                row()
                    .key("teams-unread-divider-pill")
                    .role("button")
                    .label(t!("session.markRead"))
                    .px(10.0)
                    .py(2.0)
                    .radius(999.0)
                    .fill(p.danger.alpha(0.14))
                    .hover(p.danger.alpha(0.24))
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        mark_read(s, &sid_owned);
                        tx.instant();
                    })
                    .child(text(t!("rune.teams.newLabel")).key(format!("teams-unread-label-{id}")).font(CAPTION).color(p.danger)),
            )
            .child(el().h(1.0).grow(1.0).fill(p.danger.alpha(0.55))),
    )
}

fn message_menu(s: &App, p: &Pal, id: &str, incoming: Option<&str>, edited: Option<&str>) -> (El, impl Fn(&mut App, rune::PointerPress, &mut Tx) + use<>) {
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    let mut menu = Menu::new(t!("rune.teams.messageActions")).above().align(Align::End).min_width(160.0);
    menu = menu.item(Item::new("copy", t!("ui.message.copyMessage")).icon(&ic::OUTLINE_COPY));
    if message_link(meta).is_some() {
        menu = menu.item(Item::new("link", t!("ui.textField.copyLink")).icon(&ic::LINK));
    }
    if meta["messageId"].as_str().is_some_and(|mid| !mid.is_empty()) {
        menu = menu.item(Item::new("reply", t!("rune.teams.reply")).icon(&ic::OUTLINE_UNDO))
            .item(Item::new("pin", if is_message_pinned(s, meta) { t!("sidebar.recent.unpin") } else { t!("sidebar.recent.pin") }));
        if super::new_chat::can_forward(s, meta) {
            menu = menu.item(Item::new("forward", t!("desktop.menu.forward")));
            if meta["messageId"].as_str().is_some_and(|id| id.parse::<u64>().is_ok()) {
                menu = menu.item(if super::saved::contains(s, meta) {
                    Item::new("unsave", t!("rune.teams.unsaveMessage"))
                } else {
                    Item::new("save", t!("rune.teams.saveMessage"))
                });
            }
        }
        if cfg!(unix) && meta["messageId"].as_str().is_some_and(|id| id.parse::<u64>().is_ok())
            && !s.kernel.slots.get(&TEAMS).message_deleted(meta)
        {
            let existing = super::reminders::contains(s, meta);
            let mut reminder = Menu::new(t!("rune.teams.remindMe")).above().min_width(180.0)
                .item(Item::new("reminder-now", t!("rune.teams.reminderNow")))
                .item(Item::new("reminder-later_today", t!("rune.teams.reminderLaterToday")))
                .item(Item::new("reminder-tomorrow", t!("rune.teams.reminderTomorrow")))
                .item(Item::new("reminder-next_week", t!("rune.teams.reminderNextWeek")))
                .item(Item::new("reminder-custom", t!("rune.teams.custom")));
            if existing {
                reminder = reminder.separator().item(Item::new("reminder-remove", t!("rune.teams.removeReminder")));
            }
            menu = menu.submenu("reminder", if existing { t!("rune.teams.editReminder") } else { t!("rune.teams.remindMe") }, reminder);
        }
        if incoming.is_some() {
            menu = menu.item(if meta["translated"] == true {
                Item::new("original", t!("rune.teams.showOriginal"))
            } else {
                Item::new("translate", t!("rune.teams.translate"))
            });
        }
        if incoming.is_none() {
            menu = menu.separator();
            if meta["gifs"].as_array().is_none_or(Vec::is_empty) {
                menu = menu.item(Item::new("edit", t!("common.edit")).icon(&ic::EDIT));
            }
            menu = menu.item(Item::new("delete", t!("common.delete")).icon(&ic::OUTLINE_TRASH).danger(true));
        }
    }
    let copy_text = edited.or(incoming).or_else(|| meta["preview"].as_str()).unwrap_or_default().to_owned();
    let key = format!("teams-menu-{id}");
    let open = s.popup.open_at(&key);
    let id = id.to_owned();
    let session = active_session_id(s).map(str::to_owned);
    let pick = move |s: &mut App, picked: Option<&str>, tx: &mut Tx| {
        if active_session_id(s) == session.as_deref() && let Some(action) = picked {
            run_message_action(s, &id, action, copy_text.clone(), tx);
        }
    };
    let context_menu = menu.clone();
    let context_pick = pick.clone();
    let button = session_view::timeline::user_menu_button(p, key.clone(), t!("rune.teams.messageActions"), open)
        .child(rune::icon(&ic::CHEVRON_DOWN, 16.0).color(p.icon_muted))
        .menu_button(key.clone(), move |s: &mut App, tx: &mut Tx| {
            crate::popup::open_drawn(s, menu.clone(), key.clone(), tx, pick.clone());
        });
    (button, move |s, press, tx| {
        crate::popup::open(s, context_menu.clone(), press, tx, context_pick.clone());
    })
}

fn message_link(meta: &serde_json::Value) -> Option<String> {
    let chat = meta["chatId"].as_str()?;
    let message = meta["messageId"].as_str().filter(|id| !id.is_empty() && !id.starts_with("outbox"))?;
    teams_core::client::links::TeamsLink::message_url(chat, message)
}

fn queue_message_write(s: &mut App, sid: &str, message_id: String, kind: teams_core::outbox::OutboxKind, ui: &mut Tx) {
    let (session, cache, tx, chat_id) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.session.clone(), slot.cache.clone(), slot.tx.clone(), slot.chat_by_session.get(sid).cloned())
    };
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) else { return };
    let now = teams_core::client::now_ms();
    let record = teams_core::outbox::OutboxRecord {
        id: teams_core::outbox::new_id(now),
        chat_id,
        kind,
        importance: Default::default(),
        message_id: message_id.clone(),
        formatted: None,
        preview: None,
        text: String::new(),
        arrival: teams_core::client::iso_now(),
        reply: None,
        mentions: Vec::new(),
        uploads: Vec::new(),
        state: teams_core::outbox::OutboxState::Sending,
        attempts: 0,
        last_error: None,
        created_at: now,
        client_id: String::new(),
    };
    if teams_core::outbox::upsert(&cache, record.clone()).is_ok() {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        match kind {
            teams_core::outbox::OutboxKind::Delete => { slot.deleted_ids.insert(message_id); }
            teams_core::outbox::OutboxKind::Undo => {
                slot.deleted_ids.remove(&message_id);
                slot.restored_ids.insert(message_id);
            }
            _ => {}
        }
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
        ui.instant();
    }
}

fn run_message_action(s: &mut App, id: &str, action: &str, copy_text: String, tx: &mut Tx) {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return };
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    let msg_id = meta["messageId"].as_str().unwrap_or_default();
    let mid_owned = msg_id.to_owned();
    if matches!(action, "delete" | "undo" | "edit") && s.kernel.slots.get(&TEAMS).restored_ids.contains(&mid_owned) {
        return;
    }
    match action {
        "forward" => super::new_chat::open_forward(s, tx, &sid, id),
        "translate" | "original" => super::translate::change(s, tx, &sid, id),
        "save" | "unsave" => super::saved::change(s, tx, &sid, id, action == "save"),
        "reply" => {
            let quote = teams_core::client::ReplyQuote {
                message_id: msg_id.to_string(),
                sender_id: meta["senderId"].as_str().unwrap_or("").to_string(),
                sender_name: meta["sender"].as_str().unwrap_or(t!("rune.teams.unknown")).to_string(),
                arrival_ms: meta["at"].as_i64().unwrap_or(0),
                preview: meta["preview"].as_str().unwrap_or("").to_string(),
            };
            if s.kernel.slots.get_mut(&TEAMS).editing.take().is_some() {
                super::formatting::restore(s);
            }
            s.kernel.slots.get_mut(&TEAMS).reply_to = Some((sid, quote));
        }
        "pin" => {
            let next_pinned = !is_message_pinned(s, meta);
            super::controls::set_pin(s, &sid, mid_owned, next_pinned);
            tx.instant();
        }
        "copy" => {
            let id_owned = id.to_owned();
            tx.copy(copy_text);
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.copied_message = Some(id_owned);
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            tx.instant();
        }
        "link" => {
            let Some(url) = message_link(meta) else { return };
            harness_log::record("copy", &[("url", &url)]);
            tx.copy(url);
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.copied_message = Some(id.to_owned());
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            tx.instant();
        }
        "edit" => {
            super::formatting::start_edit(s, tx, &sid, id);
        }
        "delete" => {
            let (cache, chat_id) = {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                if slot.editing.as_ref().is_some_and(|(_, m, _, _)| m == &mid_owned) {
                    slot.editing = None;
                }
                (slot.cache.clone(), slot.chat_by_session.get(&sid).cloned())
            };
            if let Some(record_id) = msg_id.strip_prefix("outbox") {
                if let Some(cache) = &cache {
                    let _ = teams_core::outbox::remove(cache, record_id);
                }
                if let Some(chat_id) = &chat_id {
                    push_transcript(s, chat_id);
                }
                return;
            }
            queue_message_write(s, &sid, mid_owned, teams_core::outbox::OutboxKind::Delete, tx);
        }
        "undo" => {
            queue_message_write(s, &sid, mid_owned, teams_core::outbox::OutboxKind::Undo, tx);
        }
        _ if action.starts_with("reminder-") => {
            super::reminders::choose(s, tx, &sid, id, action);
        }
        _ => {}
    }
}

pub(crate) fn message_surface(s: &App, p: &Pal, id: &str, incoming: Option<&str>, body: El) -> El {
    let meta = &s.fixture_run.fixture["teams"]["messages"][id];
    if let Some(line) = meta["activity"].as_str() {
        return col().w_full().children(date_divider(p, id, meta))
            .child(row().w_full().center().px(12.0).py(6.0)
                .child(text(line.to_owned()).key(format!("teams-activity-{id}")).font(CAPTION).color(p.muted).wrap()));
    }
    if !meta.is_object() {
        return match incoming {
            Some(source) => col().child(body).children(session_view::timeline::default_user_menu(s, p, id, source)),
            None => col()
                .key("teams-outgoing")
                .shrink()
                .gap(4.0)
                .child(body)
                .child(text(t!("rune.teams.sent")).key(format!("teams-receipt-{id}")).font(CAPTION).color(p.muted)),
        };
    }
    let at = meta["at"].as_i64().filter(|ms| *ms > 0).map(|ms| opencode_ui::style::moment(rune::LocalTime::at(ms)));
    let style = Style::Time;
    let stamp = at.map(|m| text(date::format(style, m)).key("teams-time").font(CAPTION).color(p.muted));
    let msg_id_str = meta["messageId"].as_str().filter(|m| !m.is_empty());
    let (is_deleted, edited_body) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.message_deleted(meta), slot.edited_text.get(id).cloned())
    };
    let reactions_row = if is_deleted { None } else { reaction_strip(s, p, id, meta) };
    let cards_row = if is_deleted { None } else { attachment_and_link_cards(s, p, id, meta) };
    let is_pinned = !is_deleted && is_message_pinned(s, meta);
    let pinned_tag = is_pinned.then(|| text(t!("sidebar.recent.pinned")).key(format!("teams-pinned-badge-{id}")).font(CAPTION).color(p.info));
    let is_copied = !is_deleted && s.kernel.slots.get(&TEAMS).copied_message.as_deref() == Some(id);
    let copied_tag = is_copied.then(|| {
        row()
            .key(format!("teams-copied-badge-{id}"))
            .px(6.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.info.alpha(0.16))
            .child(text(t!("common.copied")).font(CAPTION).color(p.info))
    });
    let compact = is_compact_density(s);
    let divider = date_divider(p, id, meta);
    let (button, context) = message_menu(s, p, id, incoming, edited_body.as_deref());
    let actions = row()
        .key(format!("teams-actions-{id}"))
        .center_y()
        .gap(2.0)
        .child(button);
    let mine = incoming.is_none();
    let floating = msg_id_str.filter(|_| !is_deleted).map(|mid| {
        opencode_ui::style::hover_reveal(quick_reactions(s, p, id, mid).pin(None, Some(-30.0), Some(0.0), None))
            .group_motion(rune::Curve::linear(0.15), rune::Curve::linear(0.08))
    });
    let highlighted = s.kernel.slots.get(&TEAMS).highlighted_message.as_deref() == Some(id);
    let highlight_tag = highlighted.then(|| {
        let label = if super::saved::contains(s, meta) { t!("rune.teams.savedLabel") } else { t!("rune.teams.match") };
        text(label).key(format!("teams-search-highlight-{id}")).font(CAPTION).color(p.info)
    });
    let edited_tag = edited_body.as_ref().map(|_| text(t!("rune.teams.edited")).key(format!("teams-edited-{id}")).font(CAPTION).color(p.muted));
    let translated_tag = (meta["translated"] == true).then(|| {
        text(t!("rune.teams.translated")).key(format!("teams-translated-{id}")).font(CAPTION).color(p.info)
    });
    let receipt = (mine && !is_deleted).then(|| {
        let (label, color, reveal) = match meta["receipt"].as_str() {
            Some("sent") if active_session_id(s).is_some_and(|sid| s.kernel.slots.get(&TEAMS).realtime
                .seen(sid, meta["at"].as_u64().unwrap_or_default())) => (t!("rune.teams.seen"), p.info, true),
            Some("seen") => (t!("rune.teams.seen"), p.info, true),
            Some("failed") => (t!("rune.teams.failed"), p.danger, false),
            Some("sending") => (t!("rune.teams.sendingState"), p.muted, false),
            _ => (t!("rune.teams.sent"), p.muted, true),
        };
        let tag = text(label).key(format!("teams-receipt-{id}")).font(CAPTION).color(color);
        if reveal { opencode_ui::style::hover_reveal(tag) } else { tag }
    });
    let undo = (is_deleted && mine && msg_id_str.is_some_and(|mid| !s.kernel.slots.get(&TEAMS).deleted_ids.contains(mid))).then(|| {
        let id = id.to_owned();
        row().key(format!("teams-undo-delete-{id}")).role("button").label(t!("desktop.menu.undo")).px(6.0).py(1.0).radius(4.0)
            .fill(p.layer1).hover(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| run_message_action(s, &id, "undo", String::new(), tx))
            .child(text(t!("desktop.menu.undo")).font(CAPTION).color(p.info))
    });
    let body = if is_deleted {
        let placeholder = text(t!("rune.teams.deletedMessage")).key(format!("teams-deleted-{id}")).font(CAPTION).color(p.muted);
        if let Some(undo) = undo {
            row().center_y().gap(8.0).child(placeholder).child(undo)
        } else {
            placeholder
        }
    } else if let Some(rich) = super::formatting::render(s, p, id, meta, edited_body.is_some()) {
        rich
    } else if let Some(value) = edited_body {
        text(value).key(format!("teams-edited-body-{id}")).font(BODY).color(p.text)
    } else if meta["gifs"].as_array().is_some_and(|items| !items.is_empty()) {
        super::gif::inline(s, p, id, meta, body)
    } else if let Some(items) = meta["jumbo"].as_array().filter(|items| !items.is_empty()) {
        jumbo_row(s, p, id, items)
    } else {
        body
    };
    let sender = meta["sender"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(t!("rune.teams.unknown"));
    let u_divider = if mine { None } else { unread_divider(s, p, id) };
    let forwarded = meta["forwarded"].as_str().filter(|_| !is_deleted).map(|label| {
        text(label.to_owned()).key(format!("teams-forwarded-{id}")).font(CAPTION).color(p.info).wrap()
    });
    let priority = (!is_deleted).then(|| super::importance::message_mark(p, meta, id)).flatten();
    let stacked = meta["stacked"] == true && u_divider.is_none() && divider.is_none() && forwarded.is_none() && priority.is_none();
    let size = if compact { 22.0 } else { 30.0 };
    let avatar = if stacked { el().w(size) } else { super::profile_card::avatar_button(s, p, meta["senderId"].as_str(), sender, size).key("teams-avatar") };
    let header = row().key("teams-sender").center_y().gap(if compact { 5.0 } else { 8.0 }).wrap()
        .children((!stacked).then(|| text(sender.to_owned()).font(BODY_MED).color(p.text).shrink().truncate())).children(stamp)
        .children(copied_tag)
        .children(pinned_tag)
        .children(highlight_tag)
        .children(translated_tag)
        .children(super::reminders::mark(s, p, id, meta))
        .children(edited_tag).children(receipt)
        .children((!is_deleted).then(|| opencode_ui::style::hover_reveal(actions)));
    let bubble = col().grow(1.0).key(if mine { "teams-outgoing" } else { "teams-incoming" }).min_w(0.0).shrink().gap(if compact { 2.0 } else { 5.0 }).px(if compact { 8.0 } else { 12.0 }).py(if stacked { 1.0 } else if compact { 4.0 } else { 9.0 })
        .corners(if compact { [3.0, 8.0, 8.0, 8.0] } else { [3.0, 12.0, 12.0, 12.0] }).fill(if highlighted { p.info.alpha(0.14) } else { p.bg_base.alpha(0.0) }).hover(p.hover).hover_group_focus()
        .child(if stacked { opencode_ui::style::hover_reveal(header.pin(None, Some(0.0), Some(0.0), None)) } else { header })
        .children(priority).children(forwarded).child(body).children(cards_row).children(reactions_row).children(floating);
    let bubble = if is_deleted { bubble } else { bubble.on_secondary_press(context) };
    let inc_row = row().w_full().child(row().w_frac(0.86).gap(if compact { 6.0 } else { 9.0 }).child(avatar).child(bubble));

    if divider.is_some() || u_divider.is_some() {
        return col()
            .w_full()
            .gap(if compact { 3.0 } else { 6.0 })
            .children(divider)
            .children(u_divider)
            .child(inc_row);
    }
    inc_row
}

pub(crate) fn url_host(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without_scheme.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

pub(crate) fn file_badge(name: &str, kind: &str) -> String {
    if let Some((_, ext)) = name.rsplit_once('.') {
        let clean: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect();
        if !clean.is_empty() {
            return clean.to_ascii_uppercase();
        }
    }
    let clean_kind: String = kind.chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect();
    if !clean_kind.is_empty() {
        return clean_kind.to_ascii_uppercase();
    }
    "FILE".to_string()
}

fn attachment_and_link_cards(s: &App, p: &Pal, id: &str, meta: &serde_json::Value) -> Option<El> {
    let mut cards: Vec<El> = Vec::new();
    if let Some(attachments) = meta["attachments"].as_array() {
        for (idx, att) in attachments.iter().enumerate() {
            let name = att["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(t!("rune.teams.sharedFile")).to_string();
            let badge = att["ext"].as_str().filter(|s| !s.is_empty()).unwrap_or("FILE").to_string();
            let host = att["host"].as_str().unwrap_or("");
            let size = att["size"].as_str().unwrap_or("");
            let subtitle = match (host.is_empty(), size.is_empty()) {
                (false, false) => format!("{host} · {size}"),
                (false, true) => host.to_string(),
                (true, false) => size.to_string(),
                (true, true) => t!("rune.teams.sharedFile").to_string(),
            };
            let target_id = id.to_string();
            let preview_name = name.clone();
            let preview_url = att["url"].as_str().unwrap_or("").to_string();
            let open = att["url"].as_str().filter(|url| url.starts_with("https://")).map(|url| {
                let url = url.to_owned();
                row().key("teams-open-attachment").role("button").label(format!("Open {name}"))
                    .px(8.0).h(28.0).center().radius(5.0).hover(p.hover)
                    .on_press(move |_: &mut App, tx: &mut Tx| { crate::open_in::open_external(tx, &url); })
                    .child(text(t!("common.open")).font(BODY_MED).color(p.info))
            });
            cards.push(
                row()
                    .key(format!("teams-attachment-{id}-{idx}"))
                    .role("button")
                    .label(format!("Inspect attachment {name}"))
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(7.0)
                    .radius(8.0)
                    .fill(p.bg_base)
                    .hover(p.hover)
                    .on_press(move |s: &mut App, tx: &mut Tx| {
                        if teams_core::client::file_preview::is_previewable(&preview_name) && preview_url.starts_with("https://") {
                            super::file_preview::open(s, tx, preview_name.clone(), preview_url.clone());
                            return;
                        }
                        let slot = s.kernel.slots.get_mut(&TEAMS);
                        slot.inspector_visible = Some(true);
                        slot.inspector_tab = "shared".to_string();
                        slot.highlighted_message = Some(target_id.clone());
                        slot.reaction_version = slot.reaction_version.wrapping_add(1);
                        tx.instant();
                    })
                    .child(
                        row()
                            .key(format!("teams-attachment-badge-{id}-{idx}"))
                            .px(6.0)
                            .py(3.0)
                            .radius(4.0)
                            .fill(p.info.alpha(0.16))
                            .child(text(badge).font(CAPTION).color(p.info)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(text(name).font(BODY_MED).color(p.text).truncate())
                            .child(text(subtitle).font(CAPTION).color(p.muted).truncate()),
                    )
                    .children(open),
            );
        }
    }
    cards.extend(super::previews::transcript(s, p, id, meta));
    if cards.is_empty() {
        return None;
    }
    Some(col().key(format!("teams-cards-{id}")).gap(6.0).pt(4.0).children(cards))
}
