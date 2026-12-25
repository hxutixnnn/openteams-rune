use opencode_i18n::t;
use rune::{El, Tx, col, el, row, text};

use crate::App;
use crate::palette::Pal;

use super::{CAPTION, TEAMS, enabled};
use super::controls::{is_chat_muted, is_chat_pinned, toggle_chat_pin, toggle_chat_mute};
use super::images::photo_version;
use super::composer::active_session_id;
use super::lanes::synthetic_teams_dir;

pub(super) fn load_hidden(cache: &teams_core::cache::Cache) -> std::collections::HashSet<String> {
    cache.load_json::<Vec<String>>("teams_hidden_chats.json")
        .map(|items| items.into_iter().collect())
        .unwrap_or_default()
}

fn save_hidden(slot: &mut super::TeamsSlot) {
    if let Some(cache) = &slot.cache {
        let mut ids: Vec<String> = slot.hidden_chats.iter().cloned().collect();
        ids.sort();
        let _ = cache.save_json("teams_hidden_chats.json", &ids);
    }
}

pub fn is_chat_hidden(s: &App, session_id: &str) -> bool {
    let slot = s.kernel.slots.get(&TEAMS);
    slot.chat_by_session.get(session_id).is_some_and(|chat| slot.hidden_chats.contains(chat))
}

pub fn hide_chat(s: &mut App, session_id: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(chat) = slot.chat_by_session.get(session_id).cloned() else { return };
    if slot.hidden_chats.insert(chat) {
        save_hidden(slot);
        slot.unread_version = slot.unread_version.wrapping_add(1);
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
}

pub fn unhide_chat(s: &mut App, session_id: &str) {
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let Some(chat) = slot.chat_by_session.get(session_id).cloned() else { return };
    if slot.hidden_chats.remove(&chat) {
        save_hidden(slot);
        slot.unread_version = slot.unread_version.wrapping_add(1);
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
}

pub fn is_meeting_chat(s: &App, session_id: &str) -> bool {
    let ext = &s.fixture_run.fixture["teams"]["chats"][session_id];
    ext["meeting"] == true
        || ext["chatType"].as_str().is_some_and(|kind| kind.to_ascii_lowercase().contains("meeting"))
}

pub fn hidden_chats_section(s: &App, p: &Pal) -> Option<El> {
    let hidden: Vec<(String, String)> = s.sessions.iter()
        .filter(|info| is_chat_hidden(s, info.id.as_str()))
        .map(|info| (info.id.to_string(), info.title.to_string()))
        .collect();
    if hidden.is_empty() {
        return None;
    }
    let mut section = col().key("teams-hidden-section").w_full().gap(2.0).pt(8.0)
        .child(row().key("teams-hidden-header").w_full().h(24.0).px(8.0).center_y()
            .child(text(t!("rune.teams.hiddenChats")).font(CAPTION).color(p.muted)));
    for (sid, title) in hidden {
        let target = sid.clone();
        section = section.child(row().key(format!("teams-hidden-{sid}")).w_full().min_h(30.0).px(8.0).py(3.0).gap(8.0).center_y()
            .child(text(title).font(CAPTION).color(p.muted).grow(1.0).shrink().truncate())
            .child(row().key(format!("teams-unhide-{sid}")).role("button").label(t!("rune.teams.unhideChat")).px(7.0).py(2.0).radius(5.0)
                .fill(p.layer1).hover(p.hover)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    unhide_chat(s, &target);
                    tx.instant();
                })
                .child(text(t!("sidebar.recent.unhide")).font(CAPTION).color(p.info))));
    }
    Some(section)
}

pub fn total_unread(s: &App) -> usize {
    s.sessions.iter()
        .filter(|info| !is_chat_hidden(s, info.id.as_str()) && !is_chat_muted(s, info.id.as_str()))
        .map(|info| unread_count(s, info.id.as_str()))
        .sum()
}

pub fn sync_badge(s: &mut App) {
    let count = total_unread(s);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.badge_count == Some(count) {
        return;
    }
    slot.badge_count = Some(count);
    if synthetic_teams_dir().is_some() {
        if std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_DOCK_BADGE").is_some()
            && let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND")
        {
            teams_core::client::record_dock_badge(&path, count);
        }
    } else {
        teams_core::notify::set_badge(count);
    }
}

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
        return Some(t!("rune.teams.typing", name = name));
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
        t!("rune.teams.seen")
    } else if meta["reactions"].as_array().is_some_and(|reactions| !reactions.is_empty()) {
        t!("rune.teams.reacted")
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
        .placeholder(t!("rune.teams.filterChats"))
        .label(t!("rune.teams.filterChats"))
        .spellcheck(false)
        .width(None)
        .height(26.0)
        .plain()
        .on_edit(|s: &mut App| &mut s.kernel.slots.get_mut(&TEAMS).sidebar_filter)
        .build(k)
        .key("teams-sidebar-filter-input")
        .radius(6.0)
        .fill(p.layer1);
    col()
        .key("teams-sidebar-filter-bar")
        .w_full()
        .gap(3.0)
        .child(
            row()
                .key("teams-sidebar-filter-row")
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
                .child(super::sections::new_section_button(p))
                .children(has_text.then(|| {
                    row()
                        .key("teams-sidebar-filter-clear")
                        .role("button")
                        .label(t!("rune.teams.clearFilter"))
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
                        .child(text(t!("common.clear")).font(CAPTION).color(p.muted))
                })),
        )
        .child(
            row()
                .key("teams-sidebar-tools")
                .w_full()
                .px(8.0)
                .py(2.0)
                .gap(4.0)
                .center_y()
                .children(super::saved::button(s, p))
                .children(super::contacts::button(s, p))
                .children(super::activity::button(s, p))
                .children(super::calls::button(s, p)),
        )
}

pub fn sidebar_filter_empty(p: &Pal) -> El {
    row()
        .key("teams-sidebar-filter-empty")
        .w_full()
        .px(10.0)
        .py(12.0)
        .justify_center()
        .child(text(t!("rune.teams.noMatchingChats")).font(CAPTION).color(p.muted))
}

pub fn unread_count(s: &App, session_id: &str) -> usize {
    if is_chat_muted(s, session_id) { return 0; }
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
    if let Some(chat) = slot.chat_by_session.get(session_id) {
        slot.importance.read(chat, super::importance::now());
    }
    slot.unread_overrides.insert(session_id.to_string(), 0);
    slot.unread_version = slot.unread_version.wrapping_add(1);
    slot.reaction_version = slot.reaction_version.wrapping_add(1);
}

pub fn toggle_unread(s: &mut App, session_id: &str) {
    let next = if unread_count(s, session_id) > 0 { 0 } else { 1 };
    if next == 0 { return mark_read(s, session_id); }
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
        t!("rune.teams.unreadCount", count = total_unread)
    } else {
        t!("rune.teams.unread").to_string()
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
                .label(t!("rune.teams.filterUnreadChats"))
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
    if total_unread > 0 {
        bar = bar.child(
            row()
                .key("teams-mark-all-read")
                .role("button")
                .label(t!("sidebar.view.markAllRead"))
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .fill(p.layer1)
                .hover(p.hover)
                .on_press(|s: &mut App, tx: &mut Tx| {
                    super::controls::mark_all_read(s);
                    tx.instant();
                })
                .child(text(t!("sidebar.view.markAllRead")).font(CAPTION).color(p.muted)),
        );
    }
    if let Some(target) = first_unread {
        bar = bar.child(
            row()
                .key("teams-jump-unread")
                .role("button")
                .label(t!("rune.teams.jumpToUnread"))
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
                .child(text(t!("rune.teams.jumpToUnread")).font(CAPTION).color(p.muted)),
        );
    }
    bar
}

pub fn pinned_banner(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let (hit, label) = super::controls::pinned_message(s, session_id)?;
    Some(
        row()
            .key("teams-pinned-banner")
            .role("button")
            .label(t!("rune.teams.jumpToPinned"))
            .w_full()
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .center_y()
            .fill(p.layer1)
            .hover(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                super::controls::jump(s, tx, &hit);
                tx.instant();
            })
            .child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .radius(4.0)
                    .fill(p.info.alpha(0.16))
                    .child(text(t!("sidebar.recent.pinned")).font(CAPTION).color(p.info)),
            )
            .child(text(label).font(CAPTION).color(p.text).grow(1.0).shrink().truncate()),
    )
}

pub(super) fn presence_info(p: &Pal, status: &str) -> Option<(&'static str, rune::Color)> {
    match status.trim().to_ascii_lowercase().as_str() {
        "available" | "online" => Some((t!("rune.teams.presenceAvailable"), p.success)),
        "busy" => Some((t!("rune.teams.presenceBusy"), p.danger)),
        "dnd" | "donotdisturb" | "do not disturb" => Some((t!("rune.teams.presenceDnd"), p.danger)),
        "berightback" => Some((t!("rune.teams.presenceBrb"), p.warning)),
        "away" => Some((t!("rune.teams.presenceAway"), p.warning)),
        "offline" => Some((t!("rune.teams.presenceOffline"), p.muted)),
        _ => None,
    }
}

pub fn sidebar_presence_dot(s: &App, p: &Pal, session_id: &str) -> Option<El> {
    if !enabled() {
        return None;
    }
    let status = super::own_status::peer(s, session_id).map(|p| p.availability.as_str())
        .or_else(|| s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str())?;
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
    let status = super::own_status::peer(s, session_id).map(|p| p.availability.as_str())
        .or_else(|| s.fixture_run.fixture["teams"]["chats"][session_id]["presence"].as_str())?;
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
    let label = if is_unread { t!("session.markRead") } else { t!("session.markUnread") };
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
            .child(text(t!("sidebar.recent.muted")).font(CAPTION).color(p.muted)),
    )
}

pub fn has_draft(s: &App, session_id: &str) -> bool {
    s.kernel.slots.get(&TEAMS).drafts.contains_key(session_id)
}

pub fn sync_draft(s: &mut App) -> bool {
    if !enabled() {
        return false;
    }
    let current = active_session_id(s).map(str::to_string);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.active_draft_session == current {
        let Some(sid) = current else { return false };
        if slot.editing.is_some() { return false; }
        if s.composer.text.trim().is_empty() {
            if slot.drafts.remove(&sid).is_some() {
                slot.unread_version = slot.unread_version.wrapping_add(1);
                return true;
            }
            return false;
        }
        if slot.drafts.get(&sid).is_some_and(|d| d.edit == *s.composer && d.languages == slot.formatting.languages
            && d.paragraph == slot.formatting.paragraph) {
            return false;
        }
        let draft = super::formatting::Draft {
            edit: (*s.composer).clone(), languages: slot.formatting.languages.clone(), paragraph: slot.formatting.paragraph,
        };
        if slot.drafts.insert(sid, draft).is_none() {
            slot.unread_version = slot.unread_version.wrapping_add(1);
            return true;
        }
        return false;
    }
    slot.active_draft_session = current;
    slot.editing = None;
    slot.reply_to = None;
    super::formatting::restore(s);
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
            .child(text(t!("rune.teams.draft")).font(CAPTION).color(p.warning)),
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
            .child(text(t!("sidebar.recent.muted")).font(CAPTION).color(p.muted)),
    )
}

pub fn header_pin_button(s: &App, p: &Pal, session_id: &str) -> El {
    let pinned = is_chat_pinned(s, session_id);
    let label = if pinned { t!("rune.teams.unpinChat") } else { t!("rune.teams.pinChat") };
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
    let label = if muted { t!("sidebar.recent.unmute") } else { t!("sidebar.recent.mute") };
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
    let label = if compact { t!("settings.timeline.preset.compact") } else { t!("settings.timeline.row.width.comfortable") };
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
