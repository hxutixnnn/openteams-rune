use rune::{El, Tx, col, el, row, text};

use crate::App;
use crate::palette::Pal;

use super::{CAPTION, TEAMS, enabled};
use super::util::slug;
use super::lanes::{deliver_outbox, push_transcript};

pub(crate) fn active_session_id(s: &App) -> Option<&str> {
    match &*s.route {
        crate::Route::Session { id, .. } => Some(id.as_str()),
        _ => None,
    }
}

fn mention_query(s: &App) -> Option<(usize, &str)> {
    let (start, end) = s.composer.range();
    if start != end || s.composer.is_composing() {
        return None;
    }
    let before = s.composer.text.get(..end)?;
    if before.matches('`').count() % 2 != 0 {
        return None;
    }
    let at = before.rfind('@')?;
    if at > 0 && !before[..at].chars().next_back().is_some_and(char::is_whitespace) {
        return None;
    }
    let query = &before[at + 1..];
    if query.contains('\n') || query.contains('`') {
        return None;
    }
    Some((at, query))
}

fn session_people(s: &App, session_id: &str) -> Vec<(String, String)> {
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    let ids = ext["peopleIds"].as_object();
    ext["people"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|name| !name.is_empty())
        .map(|name| {
            let mri = ids
                .and_then(|map| map.get(name))
                .and_then(|v| v.as_str())
                .filter(|id| !id.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("8:orgid:{}", slug(name)));
            (name.to_string(), mri)
        })
        .collect()
}

fn mention_candidates(s: &App, query: &str) -> Vec<(String, String)> {
    let Some(sid) = active_session_id(s) else {
        return Vec::new();
    };
    let needle = query.to_ascii_lowercase();
    session_people(s, sid)
        .into_iter()
        .filter(|(name, _)| needle.is_empty() || name.to_ascii_lowercase().contains(&needle))
        .take(6)
        .collect()
}

fn insert_mention(s: &mut App, tx: &mut Tx, name: &str) {
    let Some((at, _)) = mention_query(s) else {
        return;
    };
    let end = s.composer.range().1;
    s.composer.set_selection(at, end);
    s.composer.insert(&format!("@{name} "));
    s.composer.focused = true;
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.mention_index = 0;
        slot.mention_dismissed = None;
    }
    use session_view::composer::ComposerHost as _;
    s.composer_on_change(tx);
}

pub fn mention_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    let Some((at, query)) = mention_query(s).map(|(at, q)| (at, q.to_string())) else {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.mention_index = 0;
        slot.mention_dismissed = None;
        return false;
    };
    if s.kernel.slots.get(&TEAMS).mention_dismissed == Some(at) {
        return false;
    }
    let candidates = mention_candidates(s, &query);
    if candidates.is_empty() {
        return false;
    }
    match ev.key {
        rune::Key::Down => {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.mention_index = (slot.mention_index + 1) % candidates.len();
            true
        }
        rune::Key::Up => {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.mention_index = if slot.mention_index == 0 {
                candidates.len() - 1
            } else {
                slot.mention_index - 1
            };
            true
        }
        rune::Key::Enter | rune::Key::Tab if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.shift && !ev.mods.alt => {
            let idx = s.kernel.slots.get(&TEAMS).mention_index.min(candidates.len() - 1);
            let name = candidates[idx].0.clone();
            insert_mention(s, tx, &name);
            true
        }
        rune::Key::Escape => {
            s.kernel.slots.get_mut(&TEAMS).mention_dismissed = Some(at);
            true
        }
        _ => false,
    }
}

fn shortcut_char(ev: &rune::KeyEvent) -> Option<char> {
    match &ev.key {
        rune::Key::Command(c) => Some(c.to_ascii_lowercase()),
        rune::Key::Text(t) if t.chars().count() == 1 => t.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    }
}

pub(super) fn open_search_shortcut(s: &mut App, tx: &mut Tx) -> bool {
    if active_session_id(s).is_none() {
        return false;
    }
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.inspector_visible = Some(true);
        slot.inspector_tab = "search".to_string();
        slot.search_query.focused = true;
    }
    tx.focus("teams-search-input", false);
    tx.instant();
    true
}

fn edit_last_own_message(s: &mut App, tx: &mut Tx) -> bool {
    let Some(sid) = active_session_id(s).map(str::to_string) else {
        return false;
    };
    let found = {
        let slot = s.kernel.slots.get(&TEAMS);
        s.transcripts
            .get(&sid)
            .into_iter()
            .flat_map(|t| t.messages.iter().rev())
            .find_map(|item| {
                let id = match item {
                    opencode_kit::model::Message::User { id, .. } => id.as_str(),
                    _ => return None,
                };
                let meta = &s.fixture_run.fixture["teams"]["messages"][id];
                let mid = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
                if slot.deleted_ids.contains(mid) {
                    return None;
                }
                Some(id.to_owned())
            })
    };
    let Some(id) = found else {
        return false;
    };
    super::formatting::start_edit(s, tx, &sid, &id);
    true
}

fn reply_latest_incoming(s: &mut App, tx: &mut Tx) -> bool {
    let Some(sid) = active_session_id(s).map(str::to_string) else {
        return false;
    };
    let found = {
        let slot = s.kernel.slots.get(&TEAMS);
        s.transcripts
            .get(&sid)
            .into_iter()
            .flat_map(|t| t.messages.iter().rev())
            .find_map(|item| {
                let id = match item {
                    opencode_kit::model::Message::Assistant(a) => a.id.as_str(),
                    _ => return None,
                };
                let meta = &s.fixture_run.fixture["teams"]["messages"][id];
                let mid = meta["messageId"].as_str().filter(|m| !m.is_empty())?;
                if slot.deleted_ids.contains(mid) {
                    return None;
                }
                Some(teams_core::client::ReplyQuote {
                    message_id: mid.to_string(),
                    sender_id: meta["senderId"].as_str().unwrap_or("").to_string(),
                    sender_name: meta["sender"].as_str().unwrap_or("Unknown").to_string(),
                    arrival_ms: meta["at"].as_i64().unwrap_or(0),
                    preview: meta["preview"].as_str().unwrap_or("").to_string(),
                })
            })
    };
    let Some(quote) = found else {
        return false;
    };
    if s.kernel.slots.get_mut(&TEAMS).editing.take().is_some() {
        super::formatting::restore(s);
    }
    {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.reply_to = Some((sid, quote));
    }
    tx.focus("prompt", false);
    tx.instant();
    true
}

fn cancel_active_state(s: &mut App, tx: &mut Tx) -> bool {
    let mut cleared_edit = false;
    let handled = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        if slot.editing.is_some() {
            slot.editing = None;
            cleared_edit = true;
            true
        } else if slot.reply_to.is_some() {
            slot.reply_to = None;
            true
        } else if slot.highlighted_message.is_some() {
            slot.highlighted_message = None;
            slot.reaction_version = slot.reaction_version.wrapping_add(1);
            true
        } else {
            false
        }
    };
    if cleared_edit {
        super::formatting::restore(s);
    }
    if handled {
        tx.instant();
    }
    handled
}

pub fn shortcut_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if !enabled() {
        return false;
    }
    let ch = shortcut_char(ev);
    if super::formatting::shortcut(s, ev, ch, tx) {
        return true;
    }
    let primary = matches!(ev.key, rune::Key::Command(_)) || ev.mods.cmd || ev.mods.ctrl;
    if primary && !ev.mods.alt && !ev.mods.shift && ch == Some('f') {
        return open_search_shortcut(s, tx);
    }
    let covered = s.settings_open()
        || !s.kernel.overlays.is_empty()
        || crate::popup::modal_open_below_popup(s)
        || s.plugins.overlay.is_open();
    if !covered && primary && !ev.mods.alt && !ev.mods.shift && ch == Some('r') {
        return s.focus_composer(tx);
    }
    if !covered && primary && ev.mods.alt && !ev.mods.shift && ch == Some('r') {
        return super::content::react_latest(s);
    }
    let reply_chord = (primary && ev.mods.shift && !ev.mods.alt && ch == Some('r'))
        || (ev.mods.alt && !ev.mods.cmd && !ev.mods.ctrl && ch == Some('r'));
    if reply_chord {
        return reply_latest_incoming(s, tx);
    }
    if ev.key == rune::Key::Escape && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt && !ev.mods.shift {
        return cancel_active_state(s, tx);
    }
    false
}

pub fn composer_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if !enabled() {
        return false;
    }
    if super::slash::key(s, ev, tx) {
        return true;
    }
    if ev.key == rune::Key::Up
        && !ev.mods.cmd
        && !ev.mods.ctrl
        && !ev.mods.alt
        && !ev.mods.shift
        && s.composer.text.is_empty()
        && !s.composer.is_composing()
    {
        return edit_last_own_message(s, tx);
    }
    emoji_typing_key(s, ev, tx) || shortcut_key(s, ev, tx)
}

fn emoji_typing_key(s: &mut App, ev: &rune::KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || s.composer.is_composing() {
        return false;
    }
    let (start, end) = s.composer.range();
    if start != end {
        return false;
    }
    let Some(typed) = shortcut_char(ev) else {
        return false;
    };
    let Some(before) = s.composer.text.get(..end) else {
        return false;
    };
    let probe = format!("{before}{typed}");
    let replacement = match typed {
        ':' => teams_core::typing::closing_code(&probe, probe.len())
            .and_then(|(from, to, code)| teams_core::typing::lookup(&code).map(|glyph| (from, to, glyph.to_string()))),
        ' ' => teams_core::typing::smiley_before_space(&probe, probe.len())
            .map(|(from, to, glyph)| (from, to, format!("{glyph} "))),
        _ => None,
    };
    let Some((from, to, text)) = replacement else {
        return false;
    };
    s.composer.set_selection(from, to);
    s.composer.insert(&text);
    {
        use session_view::composer::ComposerHost as _;
        s.composer_on_change(tx);
    }
    true
}

fn mention_popover(s: &App, p: &Pal) -> Option<El> {
    let (at, query) = mention_query(s)?;
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.mention_dismissed == Some(at) {
        return None;
    }
    let candidates = mention_candidates(s, query);
    if candidates.is_empty() {
        return None;
    }
    let selected = slot.mention_index.min(candidates.len() - 1);
    let mut rows: Vec<El> = Vec::with_capacity(candidates.len());
    for (idx, (name, _)) in candidates.into_iter().enumerate() {
        let active = idx == selected;
        let pick_name = name.clone();
        rows.push(
            row()
                .key(format!("teams-mention-{}", slug(&name)))
                .role("button")
                .label(format!("Mention {name}"))
                .w_full()
                .center_y()
                .gap(8.0)
                .px(8.0)
                .py(5.0)
                .radius(4.0)
                .fill(if active { p.hover } else { rune::Color::TRANSPARENT })
                .hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    insert_mention(s, tx, &pick_name);
                })
                .child(text(format!("@{name}")).font(CAPTION).color(p.text)),
        );
    }
    Some(
        col()
            .key("teams-mention-popover")
            .w_full()
            .gap(2.0)
            .px(4.0)
            .py(4.0)
            .radius(6.0)
            .fill(p.layer1)
            .children(rows),
    )
}

pub fn reply_banner(s: &App, p: &Pal) -> Option<El> {
    if let Some(popover) = super::slash::popover(s, p) {
        return Some(popover);
    }
    if let Some(popover) = mention_popover(s, p) {
        return Some(popover);
    }
    let active = active_session_id(s)?;
    let slot = s.kernel.slots.get(&TEAMS);
    if let Some((sid, _, _, _)) = &slot.editing {
        if sid == active {
            return Some(
                row()
                    .key("teams-edit-banner")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(p.layer1)
                    .child(text("Editing message").font(CAPTION).color(p.text).grow(1.0).shrink().truncate())
                    .child(
                        row()
                            .key("teams-edit-cancel")
                            .role("button")
                            .label("Cancel edit")
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .on_press(|s: &mut App, _tx: &mut Tx| {
                                s.kernel.slots.get_mut(&TEAMS).editing = None;
                                super::formatting::restore(s);
                            })
                            .child(text("Cancel").font(CAPTION).color(p.muted)),
                    ),
            );
        }
    }
    if let Some((sid, quote)) = slot.reply_to.as_ref() {
        if sid == active {
            let summary = if quote.preview.is_empty() {
                format!("Replying to {}", quote.sender_name)
            } else {
                format!("Replying to {}: {}", quote.sender_name, quote.preview)
            };
            return Some(
                row()
                    .key("teams-reply-banner")
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .px(10.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(p.layer1)
                    .child(text(summary).font(CAPTION).color(p.text).grow(1.0).shrink().truncate())
                    .child(
                        row()
                            .key("teams-reply-cancel")
                            .role("button")
                            .label("Cancel reply")
                            .px(6.0)
                            .py(2.0)
                            .radius(4.0)
                            .on_press(|s: &mut App, _tx: &mut Tx| {
                                s.kernel.slots.get_mut(&TEAMS).reply_to = None;
                            })
                            .child(text("Cancel").font(CAPTION).color(p.muted)),
                    ),
            );
        }
    }
    if !slot.typing_cleared.contains(active) {
        if let Some(who) = slot.realtime.typing(active)
            .or_else(|| s.fixture_run.fixture["teams"]["chats"][active]["typing"].as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            return Some(
                row()
                    .key("teams-typing-indicator")
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .px(10.0)
                    .py(4.0)
                    .child(el().size(6.0, 6.0).radius(3.0).fill(p.info))
                    .child(text(format!("{who} is typing...")).font(CAPTION).color(p.muted)),
            );
        }
    }
    None
}

fn edit_fixture(s: &mut App, session_id: &str, text: &str, formatted: Option<String>, preview: Option<teams_core::client::preview::Preview>) -> bool {
    let (session, cache, tx, chat_id, edit) = {
        let slot = s.kernel.slots.get(&TEAMS);
        let Some((_, msg_id, _, arrival)) = slot.editing.as_ref().filter(|(sid, ..)| sid == session_id) else {
            return false;
        };
        (
            slot.session.clone(),
            slot.cache.clone(),
            slot.tx.clone(),
            slot.chat_by_session.get(session_id).cloned(),
            (msg_id.clone(), arrival.clone()),
        )
    };
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session, cache, tx, chat_id) else {
        return false;
    };
    let (msg_id, arrival) = edit;
    let now = teams_core::client::now_ms();
    let record = teams_core::outbox::OutboxRecord {
        id: teams_core::outbox::new_id(now),
        chat_id,
        kind: teams_core::outbox::OutboxKind::Edit,
        importance: Default::default(),
        message_id: msg_id,
        formatted,
        preview,
        text: text.to_string(),
        arrival,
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
        slot.editing = None;
        slot.formatting.inflight = Some(record.id.clone());
        let id = super::util::message_id_for(&record.chat_id, &record.message_id);
        slot.previews.edited.insert(id.clone(), record.preview.clone());
        slot.edited_text.insert(id.clone(), text.to_string());
        if let Some(html) = &record.formatted {
            slot.formatting.edited.insert(id, html.clone());
        } else {
            slot.formatting.edited.remove(&id);
        }
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
        std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
        return true;
    }
    false
}

pub(crate) fn submit_composer(s: &mut App, tx: &mut Tx) -> bool {
    if super::slash::submit(s, tx) { return true; }
    if s.kernel.slots.get(&TEAMS).schedule.open() { return true; }
    submit(s, tx, None)
}

pub(super) fn submit(s: &mut App, tx: &mut Tx, send_at: Option<i64>) -> bool {
    let Some(sid) = active_session_id(s).map(str::to_owned) else { return false };
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.session.is_none() { return false; }
    if slot.active_draft_session.as_ref() != Some(&sid) || slot.formatting.form.is_some() {
        crate::status_toast::fail(s, "Message not sent", "Check the active conversation and finish formatting.");
        return true;
    }
    if slot.formatting.inflight.is_some() {
        crate::status_toast::say(s, "Still sending", "Wait for the previous message before submitting again.");
        return true;
    }
    let editing = slot.editing.is_some();
    if editing && send_at.is_some() { return true; }
    let text = s.composer.text.clone();
    if (text.trim().is_empty() && (editing || !super::uploads::has_uploads(s))) || super::uploads::blocked(s) {
        return true;
    }
    let (edit, preview) = super::previews::snapshot(s);
    let formatted = super::formatting::html(&edit, &slot.formatting);
    if formatted.as_deref().unwrap_or(&text).len() > 28_000 {
        crate::status_toast::fail(s, "Message too long", "Shorten the message or remove formatting.");
        return true;
    }
    let queued = if editing {
        edit_fixture(s, &sid, &text, formatted, preview)
    } else {
        send_fixture(s, &sid, &text, formatted, preview, send_at)
    };
    if queued {
        if !editing { s.kernel.slots.get_mut(&TEAMS).previews.drafts.remove(&sid); }
        super::formatting::restore(s);
        tx.follow_edge();
        tx.focus("prompt", false);
    } else {
        crate::status_toast::fail(s, "Could not queue message", "Your draft is still in the composer.");
    }
    true
}

fn send_fixture(s: &mut App, session_id: &str, text: &str, formatted: Option<String>,
    preview: Option<teams_core::client::preview::Preview>, send_at: Option<i64>) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    let reply = slot.reply_to.as_ref().filter(|(sid, _)| sid == session_id).map(|(_, q)| q.clone());
    let Some(mut uploads) = super::uploads::ready(s, session_id) else { return false };
    if let Some(gif) = slot.gif.drafts.get(session_id) {
        if slot.gif.policy.rating != Some(gif.rating) { return false; }
        uploads.push(teams_core::client::Uploaded::Gif(gif.clone()));
    }
    let mentions: Vec<teams_core::domain::Mention> = session_people(s, session_id)
        .into_iter()
        .filter(|(name, _)| text.contains(&format!("@{name}")))
        .map(|(name, mri)| teams_core::domain::Mention { name, mri })
        .collect();
    let importance = slot.importance.selection(session_id);
    if importance == teams_core::domain::Importance::Urgent && !super::importance::urgent_allowed(s, session_id) {
        return false;
    }
    if !queue_send(s, session_id, text, reply, mentions, uploads, formatted, preview, importance, send_at) {
        return false;
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    slot.importance.drafts.remove(session_id);
    slot.gif.drafts.remove(session_id);
    if slot.reply_to.as_ref().is_some_and(|(sid, _)| sid == session_id) {
        slot.reply_to = None;
    }
    slot.uploads.remove(session_id);
    slot.typing_cleared.insert(session_id.to_string());
    if slot.drafts.remove(session_id).is_some() {
        slot.unread_version = slot.unread_version.wrapping_add(1);
    }
    true
}

pub(super) fn queue_send(
    s: &mut App,
    session_id: &str,
    text: &str,
    reply: Option<teams_core::client::ReplyQuote>,
    mentions: Vec<teams_core::domain::Mention>,
    uploads: Vec<teams_core::client::Uploaded>,
    formatted: Option<String>,
    preview: Option<teams_core::client::preview::Preview>,
    importance: teams_core::domain::Importance,
    send_at: Option<i64>,
) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    if slot.formatting.inflight.is_some() { return false; }
    let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (
        slot.session.clone(), slot.cache.clone(), slot.tx.clone(), slot.chat_by_session.get(session_id).cloned(),
    ) else {
        return false;
    };
    let now = teams_core::client::now_ms();
    let record = teams_core::outbox::OutboxRecord {
        id: teams_core::outbox::new_id(now),
        chat_id: chat_id.clone(),
        kind: teams_core::outbox::OutboxKind::Send,
        importance,
        message_id: String::new(),
        formatted,
        preview,
        text: text.to_string(),
        arrival: teams_core::client::iso_now(),
        reply,
        mentions,
        uploads,
        state: teams_core::outbox::OutboxState::Sending,
        attempts: 0,
        last_error: None,
        created_at: now,
        client_id: teams_core::client::new_client_message_id(),
    };
    if let Some(at) = send_at {
        return super::schedule::admit(s, &record, at);
    }
    if teams_core::outbox::upsert(&cache, record.clone()).is_err() {
        return false;
    }
    s.kernel.slots.get_mut(&TEAMS).formatting.inflight = Some(record.id.clone());
    push_transcript(s, &chat_id);
    std::thread::spawn(move || deliver_outbox(session, cache, tx, record));
    true
}
