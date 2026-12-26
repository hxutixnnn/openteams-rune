use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use rune::Tx;

use teams_core::cache::Cache;
use teams_core::domain::Session;

use crate::App;

use super::{LaneKind, TEAMS, TeamsUpdate, enabled};
use super::util::session_id_for;
use super::images::{PHOTO_DIR, install_image_fetch, photo_scope, start_avatar_pump, sync_image_state};
use super::fixture::{append_pending, fixture_from_cache, fixture_json, fixture_with_pending};
use super::lanes::{auth_live_context, fetch_messages, fetch_sidebar, mark_read_after, pump_outbox, run_lane, shared_for_chat, spawn_renew, synthetic_session, synthetic_teams_dir};
use super::sidebar::{load_hidden, sync_draft};

pub fn startup_fixture(app: &mut App) -> Option<String> {
    if !enabled() || crate::demo::requested() {
        return None;
    }
    let synthetic = synthetic_teams_dir().is_some();
    let session = if synthetic {
        Some(synthetic_session())
    } else if crate::headless() {
        None
    } else {
        teams_core::keychain::load_session().filter(|s| s.is_signed_in())
    };
    let (json, mapping, live_session, cache, auth_failed) = match session {
        Some(sess) => {
            let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
            rune::marks::mark("teams.fixture.cache");
            match fixture_from_cache(&cache, Some(&sess), None) {
                Some((json, mapping)) => (Some(json), mapping, Some(sess), cache, false),
                None => {
                    let (json, mapping) = fixture_json(&[], &[], &HashMap::new(), &sess.display_name, &sess.account_id);
                    (Some(json), mapping, Some(sess), cache, false)
                }
            }
        }
        None => {
            let cache = Cache::unpartitioned();
            match fixture_from_cache(&cache, None, None) {
                Some((json, mapping)) => (Some(json), mapping, None, cache, false),
                None => (None, HashMap::new(), None, cache, false),
            }
        }
    };
    rune::marks::mark("teams.fixture.catalog");
    let (tx, rx) = channel();
    let renew_at_startup = !synthetic
        && live_session
            .as_ref()
            .is_some_and(|sess| !auth_failed && teams_core::client::proactive_renew_due(sess, teams_core::client::now_epoch_secs()));
    {
        let slot = app.kernel.slots.get_mut(&TEAMS);
        slot.session = live_session.clone();
        if let Some(session) = &live_session {
            slot.realtime.connect(session);
        }
        slot.cache = Some(cache.clone());
        slot.tx = Some(tx.clone());
        slot.rx = Some(rx);
        slot.chat_by_session = mapping;
        slot.recent_emoji = teams_core::recent_emoji::load(&cache);
        slot.hidden_chats = load_hidden(&cache);
        slot.watch = super::watch::from_cache(Some(&cache));
        slot.priority = super::priority::from_cache(Some(&cache));
        slot.blocked_contacts = super::block_contacts::from_cache(Some(&cache));
        slot.badge_count = None;
        if live_session.is_some() {
            slot.lanes.sidebar.force();
            slot.lanes.messages.force();
            slot.lanes.reactions.force();
            slot.lanes.settings.force();
        }
        slot.auth_failed = auth_failed;
        slot.next_renew_at = if live_session.is_some() && !auth_failed {
            Some(Instant::now() + Duration::from_secs(45 * 60))
        } else {
            None
        };
        slot.renewing = renew_at_startup;
    }
    if let Some(sess) = live_session.clone() {
        let pump_tx = tx.clone();
        std::thread::spawn(move || pump_outbox(sess, cache, pump_tx));
    }
    if renew_at_startup {
        if let Some(sess) = live_session {
            spawn_renew(sess, tx);
        }
    }
    rune::marks::mark("teams.fixture.ready");
    if synthetic
        && let Some(json) = &json
    {
        let sessions = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|v| v["sessions"].as_array().map(|items| items.len()))
            .unwrap_or(0);
        println!("teams-fixture\t{sessions}");
    }
    json
}

fn adopt_session(s: &mut App, sess: Session, via_sheet: bool) -> bool {
    super::schedule::reset(s);
    super::reminders::reset(s);
    super::gif::reset(s);
    super::saved::reset(s);
    super::contacts::reset(s);
    super::activity::reset(s);
    super::calls::reset(s);
    super::chat_tabs::reset(s);
    super::profile_photo::reset(s);
    super::file_preview::reset(s);
    super::channels::reset(s);
    super::priority::reset(s);
    super::block_contacts::reset(s);
    super::custom_emoji::reset(s);
    super::translate::reset(s);
    super::own_status::reset(s);
    super::profile_card::reset(s);
    let slot = s.kernel.slots.get_mut(&TEAMS);
    if slot.session.as_ref().is_some_and(|old| old.account_id != sess.account_id || old.tenant_id != sess.tenant_id) {
        slot.left_chats.clear();
        slot.links = Default::default();
        if slot.new_chat.take().is_some() {
            opencode_kernel::AppOverlays::on_overlay_closed(s, super::NEW_CHAT_OVERLAY_ID);
        }
        super::formatting::reset(s);
    }
    let _ = teams_core::keychain::save_session(&sess);
    teams_core::signin::silent_stop();
    let cache = Cache::for_session(&sess.account_id, &sess.tenant_id);
    let cached = fixture_from_cache(&cache, Some(&sess), None);
    let pump_tx = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.uploads.clear();
        slot.realtime = Default::default();
        slot.controls = Default::default();
        slot.importance = Default::default();
        slot.lanes.settings.finish();
        slot.unread_version = slot.unread_version.wrapping_add(1);
        super::search::reset(slot);
        slot.realtime.connect(&sess);
        slot.session = Some(sess.clone());
        slot.cache = Some(cache.clone());
        slot.hidden_chats = load_hidden(&cache);
        slot.watch = super::watch::from_cache(Some(&cache));
        slot.priority = super::priority::from_cache(Some(&cache));
        slot.blocked_contacts = super::block_contacts::from_cache(Some(&cache));
        slot.badge_count = None;
        slot.selected_chat = None;
        slot.generation += 1;
        slot.history = None;
        slot.auth_failed = false;
        slot.silent_running = false;
        slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
        slot.recent_emoji = teams_core::recent_emoji::load(&cache);
        slot.lanes.sidebar.force();
        slot.lanes.messages.force();
        slot.lanes.reactions.force();
        slot.lanes.settings.force();
        if via_sheet {
            slot.just_signed_in = true;
            slot.signin_timed_out = false;
        } else {
            slot.signin_sheet = false;
            slot.just_signed_in = false;
        }
        if let Some((_, mapping)) = &cached {
            slot.chat_by_session = mapping.clone();
        }
        slot.tx.clone()
    };
    if let Some((json, _)) = cached {
        s.load_fixture(&json);
    }
    if let Some(tx) = pump_tx {
        let session = sess.clone();
        std::thread::spawn(move || pump_outbox(session, cache, tx));
    }
    sync_image_state(s);
    true
}

fn drive_auth(s: &mut App) -> bool {
    let mut changed = false;
    let (session, tx, live) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        (slot.session.clone(), slot.tx.clone(), auth_live_context(slot))
    };
    if !live {
        return false;
    }
    let Some(tx) = tx else { return false };
    let expiring = session.as_ref().is_some_and(|sess| teams_core::client::proactive_renew_due(sess, teams_core::client::now_epoch_secs()));
    let (spawn, silent_kick) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let periodic = slot.next_renew_at.is_some_and(|t| Instant::now() >= t);
        let spawn = session.is_some() && !slot.renewing && !slot.auth_failed && (expiring || periodic);
        if spawn {
            slot.renewing = true;
            slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
        }
        let silent_kick = !slot.silent_tried && !slot.silent_running && (slot.session.is_none() || slot.auth_failed);
        if silent_kick {
            slot.silent_tried = true;
            slot.silent_running = true;
        }
        (spawn, silent_kick)
    };
    if spawn {
        if let Some(sess) = &session {
            spawn_renew(sess.clone(), tx);
        }
    }
    if silent_kick {
        teams_core::signin::silent_start();
    }
    let silent_running = s.kernel.slots.get_mut(&TEAMS).silent_running;
    if silent_running {
        match teams_core::signin::silent_poll() {
            teams_core::signin::SilentOutcome::Ready(sess) => changed |= adopt_session(s, sess, false),
            teams_core::signin::SilentOutcome::Failed => {
                teams_core::signin::silent_stop();
                let slot = s.kernel.slots.get_mut(&TEAMS);
                slot.silent_running = false;
                slot.signin_sheet = true;
                slot.signin_started = Some(Instant::now());
                slot.signin_timed_out = false;
                slot.just_signed_in = false;
                changed = true;
            }
            teams_core::signin::SilentOutcome::Pending => {}
        }
    }
    let (sheet_open, just_signed, native, started) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        (slot.signin_sheet, slot.just_signed_in, slot.native.clone(), slot.signin_started)
    };
    if sheet_open && !just_signed {
        teams_core::signin::ensure_attached(&native);
        if let Some(sess) = teams_core::signin::poll_scrape(&native) {
            changed |= adopt_session(s, sess, true);
        } else if started.is_some_and(|t| t.elapsed() >= Duration::from_secs(300)) {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if !slot.signin_timed_out {
                slot.signin_timed_out = true;
                changed = true;
            }
        }
    }
    changed
}

pub(super) fn merge_chat(s: &mut App, json: &str, target: Option<&str>, catalog: bool) -> bool {
    use opencode_kit::model;
    let Ok((mut data, transcripts)) = model::parse_fixture_json(json) else { return false };
    let selected = target.map(session_id_for);
    if catalog {
        let mut sessions = model::parse_sessions(&data["sessions"]);
        let left = &s.kernel.slots.get(&TEAMS).left_chats;
        sessions.retain(|info| !left.contains(info.id.as_str()));
        let ids: std::collections::HashSet<_> = sessions.iter().map(|v| v.id.clone()).collect();
        sessions.extend(std::mem::take(&mut *s.sessions).into_iter().filter(|v| !ids.contains(&v.id)));
        *s.sessions = sessions;
        let mut projects = model::parse_projects(&data["projects"]);
        let ids: std::collections::HashSet<_> = projects.iter().map(|v| v.id.clone()).collect();
        projects.extend(std::mem::take(&mut *s.projects).into_iter().filter(|v| !ids.contains(&v.id)));
        *s.projects = projects;
        if let Some(mapping) = data["teams"]["mapping"].as_object() {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            slot.chat_by_session.extend(mapping.iter().filter(|(k, _)| !slot.left_chats.contains(k.as_str()))
                .filter_map(|(k,v)| Some((k.clone(), v.as_str()?.to_owned()))));
        }
    }
    for (sid, messages) in transcripts {
        if selected.as_ref() == Some(&sid) || (!messages.is_empty() && catalog && s.transcripts.get(&sid).is_none()) {
            s.transcripts.insert(sid.clone(), model::Transcript::new(sid, messages));
        }
    }
    let mut emoji_urls: Vec<String> = Vec::new();
    let mut reactions_changed = false;
    let mut sidebar_changed = false;
    if catalog {
        let folders = data["teams"]["folders"].take();
        if !folders.is_null() && s.fixture_run.fixture["teams"]["folders"] != folders {
            s.fixture_run.fixture["teams"]["folders"] = folders;
            sidebar_changed = true;
        }
    }
    for key in ["messages", "chats"] {
        if let Some(values) = data["teams"][key].take().as_object() {
            let dest = &mut s.fixture_run.fixture["teams"][key];
            if !dest.is_object() { *dest = serde_json::json!({}); }
            for (id, value) in values {
                if key == "messages" {
                    reactions_changed |= dest.get(id).is_some_and(|prev| prev["reactions"] != value["reactions"] || prev["gifs"] != value["gifs"]
                        || prev["activity"] != value["activity"]
                        || prev["pinned"] != value["pinned"] || prev["pinActor"] != value["pinActor"]
                        || prev["importance"] != value["importance"]
                        || prev["forwarded"] != value["forwarded"]
                        || prev["sourceHtml"] != value["sourceHtml"]
                        || prev["previewCard"] != value["previewCard"]
                        || prev["hasPreviewProperty"] != value["hasPreviewProperty"]
                        || prev["newDay"] != value["newDay"] || prev["stacked"] != value["stacked"]
                        || prev["preview"] != value["preview"] || prev["receipt"] != value["receipt"]);
                    if let Some(emoji) = value["emoji"].as_object() {
                        emoji_urls.extend(emoji.values().filter_map(|url| url.as_str().map(str::to_owned)));
                    }
                }
                if key == "chats" && selected.is_none() {
                    sidebar_changed |= dest.get(id).is_none_or(|prev| prev["preview"] != value["preview"]
                        || prev["importance"] != value["importance"] || prev["unreadImportance"] != value["unreadImportance"]
                        || prev["lastId"] != value["lastId"] || prev["unreadCount"] != value["unreadCount"]);
                }
                if key == "messages" || dest.get(id).is_none() {
                    dest[id] = value.clone();
                } else if selected.as_ref() == Some(id) {
                    if dest[id]["latestImportance"] != value["latestImportance"] {
                        dest[id]["latestImportance"] = value["latestImportance"].clone();
                        sidebar_changed = true;
                    }
                    for field in ["messages", "incomingIds", "shared", "people", "peopleIds", "roster", "chatType", "pendingAcks"] {
                        dest[id][field] = value[field].clone();
                    }
                } else if selected.is_none() && let Some(fields) = value.as_object() {
                    for (field, value) in fields {
                        if !matches!(field.as_str(), "messages" | "incomingIds" | "shared" | "latestImportance" | "pendingAcks") {
                            dest[id][field] = value.clone();
                        }
                    }
                }
            }
        }
    }
    if reactions_changed {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.reaction_version = slot.reaction_version.wrapping_add(1);
    }
    if sidebar_changed || reactions_changed {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        slot.unread_version = slot.unread_version.wrapping_add(1);
    }
    let store = &s.composer_ext.attach.store.markdown;
    for url in emoji_urls {
        let _ = store.read_image(None, &url);
    }
    true
}

pub fn poll(s: &mut App, _now: f64, _tx: &mut Tx) -> bool {
    if !enabled() || (crate::headless() && synthetic_teams_dir().is_none()) {
        return false;
    }
    start_avatar_pump(s);
    let uploads_changed = super::uploads::poll(s, _tx);
    let gif_changed = super::gif::poll(s, _tx);
    let new_chat_changed = super::new_chat::poll_new_chat(s, _tx);
    let search_changed = super::search::poll(s, _tx);
    let links_changed = super::links::poll(s, _tx);
    let saved_changed = super::saved::poll(s, _tx);
    let translate_changed = super::translate::poll(s, _tx);
    let status_changed = super::own_status::poll(s, _tx);
    let profile_card_changed = super::profile_card::poll(s, _tx);
    let watch_changed = super::watch::poll(s, _tx);
    let contacts_changed = super::contacts::poll(s, _tx);
    let profile_photo_changed = super::profile_photo::poll(s, _tx);
    let file_preview_changed = super::file_preview::poll(s, _tx);
    let channels_changed = super::channels::poll(s, _tx);
    let chat_tabs_changed = super::chat_tabs::poll(s, _tx);
    let calls_changed = super::calls::poll(s, _tx);
    let emoji_changed = super::custom_emoji::poll(s, _tx);
    let draft_changed = sync_draft(s);
    let schedule_changed = super::schedule::poll(s, _tx);
    let reminders_changed = super::reminders::poll(s, _tx);
    let preview_changed = super::previews::poll(s, _tx);
    let live_changed = super::realtime::poll(s.kernel.slots.get_mut(&TEAMS), _tx);
    let controls_changed = super::controls::poll(s, _tx);
    let sections_changed = super::sections::poll(s, _tx);
    let importance_changed = super::importance::poll(s, _tx);
    let delete_changed = super::delete_chat_poll(s, _tx);
    let chat_changed = poll_chat(s);
    let changed = delete_changed || chat_changed || live_changed || controls_changed || sections_changed || importance_changed || draft_changed || preview_changed || new_chat_changed || uploads_changed
        || search_changed || saved_changed || status_changed || profile_card_changed || watch_changed || contacts_changed || profile_photo_changed || file_preview_changed || channels_changed || chat_tabs_changed || calls_changed || emoji_changed || gif_changed || schedule_changed || reminders_changed || translate_changed || links_changed;
    super::sidebar::sync_badge(s);
    super::auto_start::sync(s);
    if synthetic_teams_dir().is_some() {
        _tx.wake_after(Duration::from_millis(40));
    }
    changed
}

fn poll_chat(s: &mut App) -> bool {
    let send_receipt = s.settings.teams_read_receipts;
    let active = match &*s.route {
        crate::Route::Session { id, .. } => s.kernel.slots.get(&TEAMS).chat_by_session.get(id.as_str()).cloned(),
        _ => None,
    };
    let (update, switched, generation) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let switched = slot.selected_chat != active;
        if switched {
            slot.search.leave_chat(active.as_deref());
            slot.selected_chat = active.clone();
            slot.controls.refresh_pins();
            slot.generation += 1;
            slot.history = None;
            slot.lanes.messages.force();
            slot.lanes.reactions.force();
            if let (Some(cache), Some(id)) = (slot.cache.clone(), active.clone()) {
                let (send, recv) = channel();
                slot.history = Some(recv);
                let session = slot.session.clone();
                std::thread::spawn(move || {
                    let chats = cache.load_chats();
                    let Some(chat) = chats.into_iter().find(|c| c.id == id) else { return };
                    let list = cache.load_messages(&id);
                    if list.is_empty() { return; }
                    let (name, account) = session.as_ref().map(|s| (s.display_name.as_str(), s.account_id.as_str())).unwrap_or_default();
                    let mut messages = HashMap::from([(id.clone(), list)]);
                    if let Some(session) = &session {
                        append_pending(&cache, session, &mut messages);
                    }
                    let (json, _) = fixture_json(&[chat], &[], &messages, name, account);
                    let _ = send.send(json);
                });
            }
        }
        let update = slot.rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(u) = &update {
            if let Some(lane) = u.lane {
                match lane {
                    LaneKind::Sidebar => slot.lanes.sidebar.finish(),
                    LaneKind::Messages => slot.lanes.messages.finish(),
                    LaneKind::Reactions => slot.lanes.reactions.finish(),
                }
            }
            if u.session.is_some() || u.renew_failed { slot.renewing = false; }
        }
        (update, switched, slot.generation)
    };
    if let Some(update) = update {
        {
            let slot = s.kernel.slots.get_mut(&TEAMS);
            if update.completed_write.is_some() && update.completed_write == slot.formatting.inflight {
                slot.formatting.inflight = None;
            }
            if update.renew_failed {
                slot.auth_failed = true;
            }
            if let Some(sess) = &update.session {
                slot.realtime.connect(sess);
                slot.session = Some(sess.clone());
                slot.auth_failed = false;
                slot.next_renew_at = Some(Instant::now() + Duration::from_secs(45 * 60));
            }
            if update.generation.is_none_or(|g| g == generation) && let Some((sid, lines)) = &update.shared {
                slot.shared_lines.insert(sid.clone(), lines.clone());
            }
            if let Some((message_id, kind)) = &update.confirmed {
                match kind {
                    teams_core::outbox::OutboxKind::Delete => {
                        slot.deleted_ids.remove(message_id);
                    }
                    teams_core::outbox::OutboxKind::Undo => {
                        slot.restored_ids.remove(message_id);
                        slot.deleted_ids.remove(message_id);
                    }
                    _ => {}
                }
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
            }
            if let Some((message_id, kind)) = &update.revert {
                match kind {
                    teams_core::outbox::OutboxKind::Edit => {
                        if let Some(chat) = &update.target {
                            let id = super::util::message_id_for(chat, message_id);
                            slot.edited_text.remove(&id);
                            slot.formatting.edited.remove(&id);
                            slot.previews.edited.remove(&id);
                        }
                    }
                    teams_core::outbox::OutboxKind::Delete => {
                        slot.deleted_ids.remove(message_id);
                    }
                    teams_core::outbox::OutboxKind::Undo => {
                        slot.restored_ids.remove(message_id);
                    }
                    teams_core::outbox::OutboxKind::Send => {}
                }
                slot.reaction_version = slot.reaction_version.wrapping_add(1);
            }
        }
        if update.session.is_some() { sync_image_state(s); }
        if let Some(landed) = &update.avatars {
            let scope = photo_scope(s.kernel.slots.get(&TEAMS).session.as_ref());
            let store = &s.composer_ext.attach.store.markdown;
            for key in landed {
                store.forget(Some(&format!("{PHOTO_DIR}{scope}:{key}")), "avatar.jpg");
            }
            s.kernel.slots.get_mut(&TEAMS).avatars_pumping = false;
            install_image_fetch(s);
        }
        if !update.json.is_empty() && (update.catalog || update.target == active) && update.generation.is_none_or(|g| g == generation) {
            rune::marks::mark("teams.fetch.merged");
            if update.target.is_some() {
                s.kernel.slots.get_mut(&TEAMS).history = None;
            }
            let merged = merge_chat(s, &update.json, update.target.as_deref(), true);
            if merged && update.lane == Some(LaneKind::Sidebar) {
                super::importance::reconcile(s);
            }
            if merged && update.lane == Some(LaneKind::Messages) && let Some(chat) = &update.target {
                s.kernel.slots.get_mut(&TEAMS).search.loaded(chat);
            }
            if merged
                && synthetic_teams_dir().is_some()
                && !matches!(&*s.route, crate::Route::Session { .. })
                && let Some(sid) = serde_json::from_str::<serde_json::Value>(&update.json).ok().and_then(|v| v["tabs"][0].as_str().map(str::to_owned))
            {
                *s.route = crate::Route::here(sid);
            }
            return merged;
        }
    }
    let slot = s.kernel.slots.get_mut(&TEAMS);
    let cached = slot.history.take().and_then(|rx| match rx.try_recv() {
        Ok(json) => Some(json),
        Err(std::sync::mpsc::TryRecvError::Empty) => { slot.history = Some(rx); None }
        Err(_) => None,
    });
    if cached.is_some() {
        rune::marks::mark("teams.history.cached");
    }
    let changed = cached.is_some_and(|json| merge_chat(s, &json, active.as_deref(), false)) | drive_auth(s);
    let (session, cache, selected, tx, sidebar_due, messages_due, reactions_due) = {
        let slot = s.kernel.slots.get_mut(&TEAMS);
        let route_chat = match &*s.route {
            crate::Route::Session { id, .. } => slot.chat_by_session.get(id.as_str()).cloned(),
            _ => None,
        };
        let live = slot.session.is_some() && slot.tx.is_some();
        let polling = !slot.realtime.connected;
        let sidebar_due = live && !super::sections::writing(slot) && slot.lanes.sidebar.due(polling);
        let messages_due = live && route_chat.is_some() && slot.lanes.messages.due(polling) && !slot.lanes.reactions.is_running();
        let reactions_due = live && route_chat.is_some() && slot.lanes.reactions.due(polling) && !slot.lanes.messages.is_running() && !messages_due;
        if sidebar_due {
            slot.lanes.sidebar.start();
        }
        if messages_due {
            slot.lanes.messages.start();
        }
        if reactions_due {
            slot.lanes.reactions.start();
        }
        (
            slot.session.clone(),
            slot.cache.clone(),
            route_chat,
            slot.tx.clone(),
            sidebar_due,
            messages_due,
            reactions_due,
        )
    };
    if sidebar_due
        && let (Some(session), Some(cache), Some(tx)) = (session.clone(), cache.clone(), tx.clone())
    {
        std::thread::spawn(move || {
            let update = match run_lane(&session, &cache, fetch_sidebar) {
                Ok(((chats, folders), renewed)) => {
                    let current = renewed.clone().unwrap_or_else(|| session.clone());
                    let (json, _) = fixture_json(&chats, &folders, &HashMap::new(), &current.display_name, &current.account_id);
                    TeamsUpdate { lane: Some(LaneKind::Sidebar), catalog: true, json, session: renewed, ..Default::default() }
                }
                Err(e) => TeamsUpdate {
                    lane: Some(LaneKind::Sidebar),
                    renew_failed: e.contains("401") || e.contains("403") || e.contains("renewal"),
                    ..Default::default()
                },
            };
            let _ = tx.send(update);
        });
    }
    if messages_due
        && let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session.clone(), cache.clone(), tx.clone(), selected.clone())
    {
        let target = s.kernel.slots.get(&TEAMS).search.target.clone();
        std::thread::spawn(move || {
            let update = match run_lane(&session, &cache, |session, cache| fetch_messages(session, cache, &chat_id)) {
                Ok((mut messages, renewed)) => {
                    let current = renewed.clone().unwrap_or_else(|| session.clone());
                    if !super::importance::awaiting_view(&messages, &current.account_id) {
                        mark_read_after(&current, &cache, &chat_id, &messages, send_receipt);
                    }
                    if let Some(target) = target.filter(|m| m.chat_id == chat_id)
                        && !messages.iter().any(|m| m.id == target.id)
                        && messages.iter().all(|m| teams_core::client::arrival_ms(&m.arrival) > teams_core::client::arrival_ms(&target.arrival))
                    {
                        messages.push(target);
                        let _ = cache.save_messages(&chat_id, &messages);
                    }
                    let chats = cache.load_chats();
                    let folders = cache.load_folders();
                    let (json, _) = fixture_with_pending(&cache, &current, &chats, &folders, &HashMap::from([(chat_id.clone(), messages)]));
                    TeamsUpdate { lane: Some(LaneKind::Messages), target: Some(chat_id.clone()), json, session: renewed, ..Default::default() }
                }
                Err(e) => TeamsUpdate {
                    lane: Some(LaneKind::Messages),
                    target: Some(chat_id.clone()),
                    renew_failed: e.contains("401") || e.contains("403") || e.contains("renewal"),
                    ..Default::default()
                },
            };
            let _ = tx.send(update);
            if synthetic_teams_dir().is_none()
                && let Some(shared) = shared_for_chat(&session, &chat_id)
            {
                rune::marks::mark("teams.shared.done");
                let _ = tx.send(TeamsUpdate { shared: Some(shared), ..Default::default() });
            }
        });
    }
    if reactions_due
        && let (Some(session), Some(cache), Some(tx), Some(chat_id)) = (session.clone(), cache.clone(), tx.clone(), selected.clone())
    {
        std::thread::spawn(move || {
            let list = cache.load_messages(&chat_id);
            let anchor = list
                .iter()
                .filter_map(|message| teams_core::client::arrival_ms(&message.arrival))
                .max()
                .unwrap_or(0) as i64;
            let updates = teams_core::lanes::reaction_window(&session, &chat_id, anchor, teams_core::lanes::REACTION_PAGE_SIZE);
            let mut merged = list;
            let mut touched = false;
            if let Ok(updates) = updates {
                for update in updates {
                    if let Some(message) = merged.iter_mut().find(|message| message.id == update.message_id) {
                        message.reactions = update.reactions;
                        if update.properties.is_some() {
                            message.properties = update.properties;
                        }
                        touched = true;
                    }
                }
            }
            let update = if touched {
                let _ = cache.save_messages(&chat_id, &merged);
                let chats = cache.load_chats();
                let folders = cache.load_folders();
                let (json, _) = fixture_with_pending(&cache, &session, &chats, &folders, &HashMap::from([(chat_id.clone(), merged)]));
                TeamsUpdate { lane: Some(LaneKind::Reactions), target: Some(chat_id.clone()), json, ..Default::default() }
            } else {
                TeamsUpdate { lane: Some(LaneKind::Reactions), ..Default::default() }
            };
            let _ = tx.send(update);
        });
    }
    changed || switched
}
