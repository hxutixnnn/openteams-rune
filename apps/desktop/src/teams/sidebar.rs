use rune::{El, Tx, el, row, text};

use crate::App;
use crate::palette::Pal;

use super::{CAPTION, TEAMS, enabled};
use super::images::photo_version;
use super::composer::active_session_id;

pub fn unread_version(s: &App) -> u64 {
    s.kernel.slots.get(&TEAMS).unread_version
}

pub fn unread_only(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).unread_only
}

pub fn sidebar_filter_query(s: &App) -> String {
    s.kernel.slots.get(&TEAMS).sidebar_filter.text.trim().to_ascii_lowercase()
}

pub fn sidebar_preview(s: &App, session_id: &str) -> Option<String> {
    if let Some(name) = s.kernel.slots.get(&TEAMS).realtime.typing(session_id) {
        return Some(format!("{name} is typing..."));
    }
    s.fixture_run.fixture["teams"]["chats"][session_id]["preview"].as_str()
        .filter(|line| !line.is_empty()).map(str::to_owned)
}

pub fn sidebar_activity(s: &App, p: &Pal, sid: &str) -> Option<El> {
    let slot = s.kernel.slots.get(&TEAMS);
    let chat = slot.chat_by_session.get(sid)?;
    let teams = &s.fixture_run.fixture["teams"];
    let last = teams["chats"][sid]["lastId"].as_str().filter(|id| !id.is_empty())?;
    let mid = format!("msg_teams{}", &teams_core::cache::digest_of(&[chat, last])[..24]);
    let meta = &teams["messages"][mid];
    if meta["deleted"] == true { return None; }
    let label = if meta["receipt"] == "sent" && slot.realtime.seen(sid, meta["at"].as_u64()?) {
        "Seen"
    } else if meta["reactions"].as_array().is_some_and(|reactions| !reactions.is_empty()) {
        "Reacted"
    } else {
        return None;
    };
    Some(text(label).key(format!("teams-activity-{sid}")).font(CAPTION).color(p.info))
}

pub fn sidebar_chat_matches_filter(s: &App, session_id: &str) -> bool {
    let q = sidebar_filter_query(s);
    if q.is_empty() {
        return true;
    }
    let title = s
        .sessions
        .iter()
        .find(|info| info.id.as_str() == session_id)
        .map(|info| &*info.title)
        .unwrap_or("");
    if title.to_ascii_lowercase().contains(&q) {
        return true;
    }
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let ext_title = ext["title"].as_str().unwrap_or("");
    if ext_title.to_ascii_lowercase().contains(&q) {
        return true;
    }
    let preview = ext["preview"].as_str().unwrap_or("");
    preview.to_ascii_lowercase().contains(&q)
}

pub fn sidebar_filter_bar(s: &App, p: &Pal) -> El {
    let query_state = &s.kernel.slots.get(&TEAMS).sidebar_filter;
    let has_text = !query_state.text.is_empty();
    let k = &opencode_ui::palette::kit(p);
    let input = rune_kit::TextInput::new(query_state)
        .placeholder("Filter chats")
        .label("Filter chats")
        .spellcheck(false)
        .width(None)
        .height(26.0)
        .plain()
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).sidebar_filter)
        .build(k)
        .key("teams-sidebar-filter-input")
        .radius(6.0)
        .fill(p.layer1);
    row()
        .key("teams-sidebar-filter-bar")
        .w_full()
        .px(8.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .center_y()
        .on_key(|s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx| {
            if ev.key == rune::Key::Escape && !s.kernel.slots.get(&TEAMS).sidebar_filter.text.is_empty() {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.sidebar_filter.replace_text("");
                slot.unread_version = slot.unread_version.wrapping_add(1);
                tx.instant();
                return true;
            }
            false
        })
        .child(input.grow(1.0).shrink())
        .children(has_text.then(|| {
            row()
                .key("teams-sidebar-filter-clear")
                .role("button")
                .label("Clear filter")
                .px(6.0)
                .py(3.0)
                .radius(4.0)
                .fill(p.layer1)
                .hover(p.hover)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    let slot = s.kernel.slots.get_mut(&TEAMS);
                    slot.sidebar_filter.replace_text("");
                    slot.unread_version = slot.unread_version.wrapping_add(1);
                    tx.instant();
                })
                .child(text("Clear").font(CAPTION).color(p.muted))
        }))
}

pub fn sidebar_filter_empty(p: &Pal) -> El {
    row()
        .key("teams-sidebar-filter-empty")
        .w_full()
        .px(10.0)
        .py(12.0)
        .justify_center()
        .child(text("No matching chats").font(CAPTION).color(p.muted))
}

pub fn unread_count(s: &App, session_id: &str) -> usize {
    if let Some(&count) = s.kernel.slots.get(&TEAMS).unread_overrides.get(session_id) {
        return count;
    }
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let n = ext["unreadCount"].as_u64().unwrap_or(0) as usize;
    if n > 0 {
        n
    } else if ext["unread"].as_bool().unwrap_or(false) {
        1
    } else {
        0
    }
}

pub fn mark_read(s: &mut App, session_id: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.unread_overrides.insert(session_id.to_string(), 0);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn toggle_unread(s: &mut App, session_id: &str) {
    let next = if unread_count(s, session_id) > 0 { 0 } else { 1 };
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.unread_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn sidebar_unread_bar(s: &App, p: &Pal) -> El {
    let active = unread_only(s);
    let mut total_unread = 0usize;
    let mut first_unread: Option<String> = None;
    for info in s.sessions.iter() {
        let sid = info.id.to_string();
        if unread_count(s, &sid) > 0 {
            total_unread += 1;
            if first_unread.is_none() {
                first_unread = Some(sid);
            }
        }
    }
    let filter_label = if total_unread > 0 {
        format!("Unread ({total_unread})")
    } else {
        "Unread".to_string()
    };
    let mut bar = row()
        .key("teams-unread-bar")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("teams-unread-filter")
                .role("button")
                .label("Filter unread chats")
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(if active { p.info.alpha(0.18) } else { p.layer1 })
                .hover(p.hover)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    let slot = s.kernel.slots.get_mut(&TEAMS);
                    slot.unread_only = !slot.unread_only;
                    slot.unread_version = slot.unread_version.wrapping_add(1);
                    tx.instant();
                })
                .child(text(filter_label).font(CAPTION).color(if active { p.info } else { p.text })),
        );
    if let Some(target) = first_unread {
        bar = bar.child(
            row()
                .key("teams-jump-unread")
                .role("button")
                .label("Jump to unread")
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(p.layer1)
                .hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.open_mentioned(&target, tx);
                    mark_read(s, &target);
                    tx.instant();
                })
                .child(text("Jump to unread").font(CAPTION).color(p.muted)),
        );
    }
    bar
}

pub(crate) fn is_message_pinned(s: &App, meta: &serde_json::Value) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    if let Some(mid) = meta["messageId"].as_str().filter(|m| !m.is_empty()) {
        if let Some(&override_val) = slot.pinned_overrides.get(mid) {
            return override_val;
        }
    }
    meta["pinned"].as_bool().unwrap_or(false)
}

pub fn pinned_banner(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let slot = s.kernel.slots.get(&TEAMS);
    let transcript = s.transcripts.get(session_id)?;
    let mut pinned_list: Vec<(String, String, String)> = Vec::new();
    for item in &transcript.messages {
        let row_id = match item {
            opencode_kit::model::Message::User { id, .. } => id.as_str(),
            opencode_kit::model::Message::Assistant(a) => a.id.as_str(),
            _ => continue,
        };
        let meta = &s.fixture_run.fixture["teams"]["messages"][row_id];
        if !meta.is_object() {
            continue;
        }
        if let Some(mid) = meta["messageId"].as_str().filter(|m| !m.is_empty()) {
            if slot.deleted_ids.contains(mid) {
                continue;
            }
        }
        if !is_message_pinned(s, meta) {
            continue;
        }
        let sender = meta["sender"].as_str().filter(|v| !v.is_empty()).unwrap_or("Message").to_string();
        let preview = meta["preview"].as_str().unwrap_or("").to_string();
        pinned_list.push((row_id.to_string(), sender, preview));
    }
    let count = pinned_list.len();
    let (latest_row_id, sender, preview) = pinned_list.pop()?;
    let label = if preview.is_empty() {
        format!("Pinned ({count}) · {sender}")
    } else {
        format!("Pinned ({count}) · {sender}: {preview}")
    };
    Some(
        row()
            .key("teams-pinned-banner")
            .role("button")
            .label("Jump to pinned message")
            .w_full()
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .fill(p.layer1)
            .hover(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.highlighted_message = Some(latest_row_id.clone());
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
                tx.instant();
            })
            .child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .radius(4.0)
                    .fill(p.info.alpha(0.16))
                    .child(text("Pinned").font(CAPTION).color(p.info)),
            )
            .child(text(label).font(CAPTION).color(p.text).grow(1.0).shrink().truncate()),
    )
}

fn presence_info(p: &Pal, status: &str) -> Option<(&'static str, rune::Color)> {
    match status.trim().to_ascii_lowercase().as_str() {
        "available" | "online" => Some(("Available", p.success)),
        "busy" => Some(("Busy", p.danger)),
        "dnd" | "donotdisturb" | "do not disturb" => Some(("Do not disturb", p.danger)),
        "away" | "berightback" => Some(("Away", p.warning)),
        "offline" => Some(("Offline", p.muted)),
        _ => None,
    }
}

pub fn sidebar_presence_dot(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let status = s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str()?;
    let (label, color) = presence_info(p, status)?;
    Some(
        el()
            .key(format!("teams-presence-dot-{session_id}"))
            .size(8.0, 8.0)
            .radius(4.0)
            .fill(color)
            .label(label),
    )
}

pub fn header_presence_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let status = s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str()?;
    let (label, color) = presence_info(p, status)?;
    Some(
        row()
            .key("teams-header-presence")
            .center_y()
            .gap(5.0)
            .px(7.0)
            .py(2.0)
            .radius(999.0)
            .fill(p.layer1)
            .child(el().size(7.0, 7.0).radius(3.5).fill(color))
            .child(text(label).font(CAPTION).color(p.muted)),
    )
}

pub fn header_unread_button(s: &App, p: &Pal, session_id: &str) -> El {
    let is_unread = unread_count(s, session_id) > 0;
    let label = if is_unread { "Mark as read" } else { "Mark as unread" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-unread")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(p.layer1)
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_unread(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(p.text))
}

pub fn is_chat_pinned(s: &App, session_id: &str) -> bool {
    if let Some(&pinned) = s.kernel.slots.get(&TEAMS).chat_pinned_overrides.get(session_id) {
        return pinned;
    }
    s.fixture_run.fixture["teams"]["chats"][session_id]["pinned"].as_bool().unwrap_or(false)
}

pub fn is_chat_muted(s: &App, session_id: &str) -> bool {
    if let Some(&muted) = s.kernel.slots.get(&TEAMS).chat_muted_overrides.get(session_id) {
        return muted;
    }
    s.fixture_run.fixture["teams"]["chats"][session_id]["muted"].as_bool().unwrap_or(false)
}

pub fn toggle_chat_pin(s: &mut App, session_id: &str) {
    let next = !is_chat_pinned(s, session_id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let chat_id = slot.chat_by_session.get(session_id).cloned().unwrap_or_else(|| session_id.to_string());
    slot.chat_pinned_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    match slot.session.clone() {
        Some(session) => {
            std::thread::spawn(move || {
                let _ = teams_core::lanes::set_chat_setting(&session, &chat_id, teams_core::lanes::ChatSetting::Pinned, next);
            });
        }
        None => {
            let _ = teams_core::client::set_chat_pinned(&chat_id, next);
        }
    }
}

pub fn toggle_chat_mute(s: &mut App, session_id: &str) {
    let next = !is_chat_muted(s, session_id);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let chat_id = slot.chat_by_session.get(session_id).cloned().unwrap_or_else(|| session_id.to_string());
    slot.chat_muted_overrides.insert(session_id.to_string(), next);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    match slot.session.clone() {
        Some(session) => {
            std::thread::spawn(move || {
                let _ = teams_core::lanes::set_chat_setting(&session, &chat_id, teams_core::lanes::ChatSetting::Muted, next);
            });
        }
        None => {
            let _ = teams_core::client::set_chat_muted(&chat_id, next);
        }
    }
}

pub fn sidebar_muted_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !is_chat_muted(s, session_id) {
        return None;
    }
    Some(
        row()
            .key(format!("teams-muted-badge-{session_id}"))
            .px(5.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.layer1)
            .center()
            .child(text("Muted").font(CAPTION).color(p.muted)),
    )
}

pub fn has_draft(s: &App, session_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).drafts.get(session_id).is_some_and(|d| !d.trim().is_empty())
}

pub fn sync_draft(s: &mut App) -> bool {
    if !enabled() {
        return false;
    }
    let current = active_session_id(s).map(str::to_string);
    let (prev, is_editing) = {
        let slot = s.kernel.slots.get(&TEAMS);
        (slot.active_draft_session.clone(), slot.editing.is_some())
    };
    if is_editing {
        if prev != current {
            s.kernel.slots.get_mut(&TEAMS).active_draft_session = current;
        }
        return false;
    }
    if prev == current {
        let Some(sid) = current else { return false };
        let text_now = s.composer.text.clone();
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if text_now.trim().is_empty() {
            if slot.drafts.remove(&sid).is_some() {
                slot.unread_version = slot.unread_version.wrapping_add(1);
                return true;
            }
            return false;
        }
        let changed = slot.drafts.get(&sid).map(|d| d != &text_now).unwrap_or(true);
        if changed {
            let had = slot.drafts.contains_key(&sid);
            slot.drafts.insert(sid, text_now);
            if !had {
                slot.unread_version = slot.unread_version.wrapping_add(1);
                return true;
            }
        }
        return false;
    }
    let restored = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.active_draft_session = current.clone();
        current.as_ref().and_then(|sid| slot.drafts.get(sid).cloned()).unwrap_or_default()
    };
    let len = restored.len();
    s.composer.text = restored;
    s.composer.set_selection(len, len);
    true
}

pub fn sidebar_draft_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !has_draft(s, session_id) {
        return None;
    }
    Some(
        row()
            .key(format!("teams-draft-badge-{session_id}"))
            .px(5.0)
            .py(1.0)
            .radius(999.0)
            .fill(p.warning.alpha(0.18))
            .center()
            .child(text("Draft").font(CAPTION).color(p.warning)),
    )
}

pub fn header_muted_badge(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() || !is_chat_muted(s, session_id) {
        return None;
    }
    Some(
        row()
            .key("teams-header-muted")
            .center_y()
            .px(7.0)
            .py(2.0)
            .radius(999.0)
            .fill(p.layer1)
            .child(text("Muted").font(CAPTION).color(p.muted)),
    )
}

pub fn header_pin_button(s: &App, p: &Pal, session_id: &str) -> El {
    let pinned = is_chat_pinned(s, session_id);
    let label = if pinned { "Unpin chat" } else { "Pin chat" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-pin-chat")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(if pinned { p.info.alpha(0.16) } else { p.layer1 })
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_chat_pin(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(if pinned { p.info } else { p.text }))
}

pub fn header_mute_button(s: &App, p: &Pal, session_id: &str) -> El {
    let muted = is_chat_muted(s, session_id);
    let label = if muted { "Unmute" } else { "Mute" };
    let sid = session_id.to_string();
    row()
        .key("teams-toggle-mute-chat")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(p.layer1)
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_chat_mute(s, &sid);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(p.text))
}

pub fn is_compact_density(s: &App) -> bool {
    s.kernel.slots.get(&TEAMS).compact_density
}

pub fn toggle_compact_density(s: &mut App) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.compact_density = !slot.compact_density;
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn header_density_button(s: &App, p: &Pal) -> El {
    let compact = is_compact_density(s);
    let label = if compact { "Compact" } else { "Comfortable" };
    row()
        .key("teams-toggle-density")
        .role("button")
        .label(label)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .fill(if compact { p.info.alpha(0.16) } else { p.layer1 })
        .hover(p.hover)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            toggle_compact_density(s);
            tx.instant();
        })
        .child(text(label).font(CAPTION).color(if compact { p.info } else { p.text }))
}

pub fn reaction_version(s: &App) -> u64 {
    s.kernel.slots.get(&TEAMS).reaction_version.wrapping_add(photo_version(s))
}
