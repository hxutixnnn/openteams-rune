use std::sync::mpsc::Sender;
use std::time::Duration;

use teams_core::cache::Cache;
use teams_core::client::{HttpTeamsRead, TeamsRead};
use teams_core::domain::{Chat, Folder, Message, Session};

use crate::App;

use super::{TEAMS, TeamsSlot, TeamsUpdate, enabled};
use super::util::session_id_for;
use super::fixture::fixture_from_cache;

pub(crate) fn synthetic_teams_dir() -> Option<std::path::PathBuf> {
    (crate::headless() && std::env::var_os("OPENTEAMS_RUNE_CACHE_DIR").is_some())
        .then(|| std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_TEAMS"))
        .flatten()
        .map(std::path::PathBuf::from)
}

pub(crate) fn synthetic_session() -> Session {
    Session {
        account_id: "synthetic-account".to_string(),
        tenant_id: "synthetic-tenant".to_string(),
        display_name: "Synthetic User".to_string(),
        csa_base: "https://teams.cloud.microsoft/api/csa/synthetic".to_string(),
        csa_token: "synthetic".to_string(),
        messaging_base: "https://teams.cloud.microsoft/api/chatsvc".to_string(),
        messaging_token: "synthetic".to_string(),
        refresh_token: "synthetic".to_string(),
        client_id: "synthetic".to_string(),
        graph_token: "synthetic-graph".to_string(),
        ..Session::default()
    }
}

fn synthetic_array<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Vec<T> {
    std::fs::read(path)
        .ok()
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

fn synthetic_delay() {
    let delay = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_LATENCY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(75);
    if delay > 0 {
        std::thread::sleep(Duration::from_millis(delay));
    }
}

fn synthetic_sidebar(dir: &std::path::Path, cache: &Cache) -> (Vec<Chat>, Vec<Folder>) {
    rune::marks::mark("teams.fetch.start");
    synthetic_delay();
    let mut chats: Vec<Chat> = if let Ok(bytes) = std::fs::read(dir.join("chat-page.json")) {
        let page = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default();
        let client = HttpTeamsRead::new(synthetic_session());
        page["items"].as_array().into_iter().flatten().filter_map(|v| client.parse_chat(v)).collect()
    } else {
        synthetic_array(&dir.join("chats.json"))
    };
    let mut folders: Vec<Folder> = synthetic_array(&dir.join("folders.json"));
    folders.retain(|folder| !folder.is_deleted);
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    rune::marks::mark("teams.fetch.chats");
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    (chats, folders)
}

fn synthetic_messages(dir: &std::path::Path, cache: &Cache, chat_id: &str) -> Result<Vec<Message>, String> {
    synthetic_delay();
    let bytes = std::fs::read(dir.join(format!("messages/{chat_id}.json"))).map_err(|e| e.to_string())?;
    let list: Vec<Message> = if bytes.first() == Some(&b'{') {
        let page: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let client = HttpTeamsRead::new(synthetic_session());
        page["messages"].as_array().ok_or("Missing synthetic messages")?.iter()
            .filter_map(|v| client.parse_message(chat_id, v)).collect()
    } else {
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
    };
    let _ = cache.save_messages(chat_id, &list);
    rune::marks::mark("teams.fetch.history");
    Ok(list)
}

fn synthetic_outbound_failure(attempt: u32) -> Option<String> {
    let raw = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND_FAIL")?.to_string_lossy().to_string();
    let (error, count) = match raw.split_once('|') {
        Some((error, count)) => (error.to_string(), count.parse::<u32>().ok()),
        None => (raw, None),
    };
    if error.is_empty() || count.is_some_and(|limit| attempt >= limit) {
        return None;
    }
    Some(error)
}

fn synthetic_undo_failure() -> Option<String> {
    std::env::var("OPENTEAMS_RUNE_SYNTHETIC_UNDO_FAIL").ok().filter(|error| !error.is_empty())
}

fn retry_delay_ms(attempts: u32) -> Option<i64> {
    if synthetic_teams_dir().is_some()
        && let Some(ms) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOX_BACKOFF_MS")
            .and_then(|value| value.to_string_lossy().parse::<i64>().ok())
    {
        return (attempts < teams_core::outbox::MAX_ATTEMPTS).then_some(ms);
    }
    teams_core::outbox::backoff_ms(attempts)
}

fn append_sent(cache: &Cache, session: &Session, record: &teams_core::outbox::OutboxRecord) {
    let Some(mut message) = teams_core::outbox::pending_messages(std::slice::from_ref(record), &record.chat_id, session)
        .into_iter()
        .next()
    else {
        return;
    };
    message.id = format!("sent{}", record.id);
    message.delivery = String::new();
    let mut list = cache.load_messages(&record.chat_id);
    list.push(message);
    let _ = cache.save_messages(&record.chat_id, &list);
}

fn reload_messages(session: &Session, cache: &Cache, chat_id: &str) {
    if synthetic_teams_dir().is_some() {
        return;
    }
    if let Ok((messages, _)) = HttpTeamsRead::new(session.clone()).messages(chat_id, None) {
        let _ = cache.save_messages(chat_id, &messages);
    }
}

fn set_deleted(cache: &Cache, chat_id: &str, message_id: &str, deleted: bool) {
    let mut messages = cache.load_messages(chat_id);
    let mut changed = false;
    for message in messages.iter_mut().filter(|message| message.id == message_id) {
        let mut properties = message.properties.as_deref()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if deleted {
            properties["deletetime"] = serde_json::json!(teams_core::client::now_ms());
        } else if let Some(map) = properties.as_object_mut() {
            map.remove("deletetime");
            map.remove("deleteTime");
        }
        message.properties = Some(properties.to_string());
        changed = true;
    }
    if changed {
        let _ = cache.save_messages(chat_id, &messages);
    }
}

fn finish_outbox(
    session: &Session,
    cache: &Cache,
    tx: &Sender<TeamsUpdate>,
    record: &teams_core::outbox::OutboxRecord,
    failed: bool,
) {
    if record.kind == teams_core::outbox::OutboxKind::Send {
        if synthetic_teams_dir().is_some() {
            if !failed { append_sent(cache, session, record); }
        } else {
            reload_messages(session, cache, &record.chat_id);
        }
    }
    if !failed {
        match record.kind {
            teams_core::outbox::OutboxKind::Delete => set_deleted(cache, &record.chat_id, &record.message_id, true),
            teams_core::outbox::OutboxKind::Undo => set_deleted(cache, &record.chat_id, &record.message_id, false),
            _ => {}
        }
    }
    let revert = failed.then(|| (record.message_id.clone(), record.kind));
    let confirmed = (!failed).then(|| (record.message_id.clone(), record.kind));
    let json = fixture_from_cache(cache, Some(session), Some(&record.chat_id)).map(|(json, _)| json).unwrap_or_default();
    let _ = tx.send(TeamsUpdate { target: Some(record.chat_id.clone()), json, revert, confirmed,
        completed_write: Some(record.id.clone()), ..Default::default() });
}

pub(crate) fn deliver_outbox(
    session: Session,
    cache: Cache,
    tx: Sender<TeamsUpdate>,
    mut record: teams_core::outbox::OutboxRecord,
) {
    let own = format!("8:orgid:{}", session.account_id);
    let mut attempts = record.attempts;
    loop {
        if !teams_core::outbox::contains(&cache, &record.id) {
            let _ = tx.send(TeamsUpdate { completed_write: Some(record.id), ..Default::default() });
            return;
        }
        if record.kind == teams_core::outbox::OutboxKind::Send
            && teams_core::outbox::duplicate_message_id(&record, &cache.load_messages(&record.chat_id), &own).is_some()
        {
            let _ = teams_core::outbox::remove(&cache, &record.id);
            finish_outbox(&session, &cache, &tx, &record, false);
            return;
        }
        let outcome = match synthetic_undo_failure().filter(|_| record.kind == teams_core::outbox::OutboxKind::Undo) {
            Some(error) => Err(error),
            None => match synthetic_outbound_failure(attempts) {
                Some(error) => Err(error),
                None => teams_core::outbox::deliver(&session, &cache, &mut record, synthetic_teams_dir().as_deref()),
            },
        };
        match outcome {
            Ok(()) => {
                let _ = teams_core::outbox::remove(&cache, &record.id);
                finish_outbox(&session, &cache, &tx, &record, false);
                return;
            }
            Err(error) => {
                if teams_core::outbox::is_permanent(&error) {
                    let _ = teams_core::outbox::mark_failed(&cache, &record.id, &error);
                    finish_outbox(&session, &cache, &tx, &record, true);
                    return;
                }
                attempts = attempts.saturating_add(1);
                let _ = teams_core::outbox::mark_attempt(&cache, &record.id);
                match retry_delay_ms(attempts) {
                    Some(delay) if delay > 0 => std::thread::sleep(Duration::from_millis(delay as u64)),
                    Some(_) => {}
                    None => {
                        let _ = teams_core::outbox::mark_failed(&cache, &record.id, &error);
                        finish_outbox(&session, &cache, &tx, &record, true);
                        return;
                    }
                }
            }
        }
    }
}

pub(crate) fn pump_outbox(session: Session, cache: Cache, tx: Sender<TeamsUpdate>) {
    for record in teams_core::outbox::load(&cache) {
        if record.state == teams_core::outbox::OutboxState::Sending {
            deliver_outbox(session.clone(), cache.clone(), tx.clone(), record);
        }
    }
}

pub(crate) fn push_transcript(s: &App, chat_id: &str) {
    let slot = s.kernel.slots.get(&TEAMS);
    if let (Some(session), Some(cache), Some(tx)) = (slot.session.clone(), slot.cache.clone(), slot.tx.clone())
        && let Some((json, _)) = fixture_from_cache(&cache, Some(&session), Some(chat_id))
    {
        let _ = tx.send(TeamsUpdate { target: Some(chat_id.to_string()), json, ..Default::default() });
    }
}

pub(crate) fn fetch_sidebar(session: &Session, cache: &Cache) -> Result<(Vec<Chat>, Vec<Folder>), String> {
    if let Some(dir) = synthetic_teams_dir() {
        return Ok(synthetic_sidebar(&dir, cache));
    }
    let client = HttpTeamsRead::new(session.clone());
    let (mut chats, _) = client.chats(None)?;
    let mut folders = client.folders()?;
    folders.retain(|folder| !folder.is_deleted);
    for chat in chats.iter_mut() {
        chat.folder_id = folders
            .iter()
            .find(|f| f.chat_ids.contains(&chat.id))
            .map(|f| f.id.clone());
    }
    let _ = cache.save_chats(&chats);
    let _ = cache.save_folders(&folders);
    Ok((chats, folders))
}

pub(crate) fn fetch_messages(session: &Session, cache: &Cache, chat_id: &str) -> Result<Vec<Message>, String> {
    if let Some(dir) = synthetic_teams_dir() {
        return synthetic_messages(&dir, cache, chat_id);
    }
    let client = HttpTeamsRead::new(session.clone());
    let (messages, _) = client.messages(chat_id, None)?;
    let _ = cache.save_messages(chat_id, &messages);
    Ok(messages)
}

pub(crate) fn mark_read_after(session: &Session, cache: &Cache, chat_id: &str, messages: &[Message], send_receipt: bool) {
    if send_receipt && synthetic_teams_dir().is_some() {
        return;
    }
    let mut chats = cache.load_chats();
    let Some(chat) = chats.iter_mut().find(|chat| chat.id == chat_id) else {
        return;
    };
    if !chat.unread {
        return;
    }
    let Some(latest) = messages.iter().max_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0)) else {
        return;
    };
    if !send_receipt || HttpTeamsRead::new(session.clone()).mark_read(chat_id, latest).is_ok() {
        chat.unread = false;
        chat.unread_count = 0;
        let _ = cache.save_chats(&chats);
    }
}

pub(crate) fn shared_for_chat(session: &Session, chat_id: &str) -> Option<(String, Vec<String>)> {
    let items = teams_core::client::shared_items(session, chat_id).ok()?;
    let lines: Vec<String> = items
        .iter()
        .filter_map(|item| {
            let title = if item.title.is_empty() { item.url.clone() } else { item.title.clone() };
            if title.is_empty() {
                None
            } else if item.shared_by.is_empty() {
                Some(format!("{} - {}", item.kind, title))
            } else {
                Some(format!("{} - {} ({})", item.kind, title, item.shared_by))
            }
        })
        .collect();
    Some((session_id_for(chat_id), lines))
}

pub(crate) fn run_lane<T>(
    session: &Session,
    cache: &Cache,
    lane: impl Fn(&Session, &Cache) -> Result<T, String>,
) -> Result<(T, Option<Session>), String> {
    match lane(session, cache) {
        Ok(value) => Ok((value, None)),
        Err(e) if e.contains("HTTP 401") || e.contains("HTTP 403") => match teams_core::client::renew_session(session) {
            Ok(renewed) => {
                let _ = teams_core::keychain::save_session(&renewed);
                match lane(&renewed, cache) {
                    Ok(value) => Ok((value, Some(renewed))),
                    Err(e2) => Err(format!("{e}; retry: {e2}")),
                }
            }
            Err(re) => Err(format!("{e}; renewal: {re}")),
        },
        Err(e) => Err(e),
    }
}

pub(crate) fn spawn_renew(session: Session, tx: Sender<TeamsUpdate>) {
    std::thread::spawn(move || {
        let update = match teams_core::client::renew_session(&session) {
            Ok(renewed) => {
                let _ = teams_core::keychain::save_session(&renewed);
                TeamsUpdate { session: Some(renewed), ..Default::default() }
            }
            Err(_) => TeamsUpdate { renew_failed: true, ..Default::default() },
        };
        let _ = tx.send(update);
    });
}

pub(crate) fn auth_live_context(slot: &TeamsSlot) -> bool {
    enabled() && !crate::headless() && !crate::demo::requested() && slot.cache.is_some() && slot.tx.is_some()
}
