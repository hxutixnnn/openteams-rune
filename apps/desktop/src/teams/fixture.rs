use std::collections::HashMap;

use teams_core::cache::Cache;
use teams_core::domain::{Chat, Folder, Importance, Message, Session};

use super::util::{is_mine, project_key, session_id_for, slug};
use super::images::chat_avatar_key;
use super::content::{body_markdown, glyph_key, reaction_metadata, shortcode_keys};
use super::message::{file_badge, url_host};
use super::sidebar::unread_count;

pub(crate) fn fixture_json(
    chats: &[Chat],
    folders: &[Folder],
    messages: &HashMap<String, Vec<Message>>,
    self_name: &str,
    self_id: &str,
) -> (String, HashMap<String, String>) {
    let now = crate::wall_ms();
    let mut projects: Vec<serde_json::Value> = Vec::new();
    let mut project_ids: HashMap<String, String> = HashMap::new();
    let mut ensure_project = |key: &str, name: &str, projects: &mut Vec<serde_json::Value>| {
        if let Some(id) = project_ids.get(key) {
            return id.clone();
        }
        let id = format!("teams_{}", slug(key));
        project_ids.insert(key.to_string(), id.clone());
        projects.push(serde_json::json!({
            "id": id,
            "canonical": format!("/teams/{}", slug(name)),
            "vcs": "git",
            "time": {"created": now - 86_400_000, "updated": now, "active": now},
            "sandboxes": []
        }));
        id
    };
    for folder in folders {
        if !folder.id.is_empty() && !folder.name.is_empty() {
            ensure_project(&format!("folder-{}", folder.id), &folder.name, &mut projects);
        }
    }
    let mut sessions: Vec<serde_json::Value> = Vec::new();
    let mut out_messages: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut teams_ext: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut headers = serde_json::Map::new();
    let mut chat_by_session: HashMap<String, String> = HashMap::new();
    for (idx, chat) in chats.iter().enumerate() {
        let sid = session_id_for(&chat.id);
        chat_by_session.insert(sid.clone(), chat.id.clone());
        let (pkey, pname) = project_key(chat, folders);
        let pid = ensure_project(&pkey, &pname, &mut projects);
        let updated = teams_core::client::arrival_ms(&chat.ts)
            .map(|v| v as i64)
            .unwrap_or_else(|| now - (idx as i64) * 3_600_000);
        let created = updated.saturating_sub(86_400_000).max(0);
        sessions.push(serde_json::json!({
            "id": sid,
            "projectID": pid,
            "agent": "build",
            "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
            "cost": 0,
            "tokens": {"input": 0, "output": 0, "reasoning": 0, "cache": {"read": 0, "write": 0}},
            "time": {"created": created, "updated": updated, "idle": updated, "viewed": if chat.unread { created } else { updated }, "archived": chat.archived.then_some(now)},
            "title": chat.title,
            "location": {"directory": format!("/teams/{}", slug(&pname))}
        }));
        let mut people: Vec<String> = Vec::new();
        let mut people_ids: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
        let mut search_msgs: Vec<serde_json::Value> = Vec::new();
        let mut shared_items: Vec<serde_json::Value> = Vec::new();
        for member in &chat.members {
            if !member.name.is_empty() && !people.contains(&member.name) {
                people.push(member.name.clone());
            }
            if !member.name.is_empty() && !member.id.is_empty() {
                people_ids.entry(member.name.clone()).or_insert_with(|| serde_json::Value::String(member.id.clone()));
            }
        }
        let raw = messages.get(&chat.id);
        let mut latest_importance = None;
        let mut pending_acks = Vec::new();
        let mut items: Vec<serde_json::Value> = Vec::new();
        if let Some(list) = raw {
            let pin_actors: HashMap<_, _> = list.iter()
                .filter(|m| m.message_type.as_deref() == Some("ThreadActivity/PinnedItemsUpdate"))
                .filter_map(|m| teams_core::client::pins::activity(&m.html, &chat.members, self_id))
                .filter_map(|(actor, added, time)| added.then_some((time?, actor))).collect();
            let mut sorted: Vec<&Message> = list.iter().collect();
            sorted.sort_by_key(|m| teams_core::client::arrival_ms(&m.arrival).unwrap_or(0));
            let by_id: HashMap<String, &Message> = sorted.iter().map(|m| (m.id.clone(), *m)).collect();
            let mut previous = None;
            for first in sorted {
                let activity = teams_core::client::group::activity(first.message_type.as_deref().unwrap_or_default(), &first.html, &chat.members, self_id);
                let first_mine = activity.is_none() && is_mine(first, self_id, self_name);
                let first_ms = teams_core::client::arrival_ms(&first.arrival).unwrap_or(0);
                let props = first.properties.as_deref().and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()).unwrap_or_default();
                let translation = teams_core::client::translate::showing(first);
                let translated = translation.map(|t| {
                    let mut copy = (*first).clone();
                    copy.html = t.body.clone();
                    copy
                });
                let source = translated.as_ref().unwrap_or(first);
                let deleted = teams_core::client::deleted(&props);
                let importance = if deleted || activity.is_some() { Importance::Standard } else { Importance::parse(&props["importance"]) };
                latest_importance = Some((importance, first_ms));
                let first_day = if first_ms > 0 { teams_core::client::local_day(first_ms) } else { i64::MIN };
                let mut gifs = Vec::new();
                let mut text = if deleted { "This message has been deleted".to_owned() }
                    else { activity.clone().unwrap_or_else(|| body_markdown(source, &by_id, &mut gifs)) };
                let gif_only = text.is_empty() && !gifs.is_empty();
                if gif_only { text = "GIF".into(); }
                if text.is_empty() {
                    continue;
                }
                let at = teams_core::client::arrival_ms(&first.arrival).map(|v| v as i64).unwrap_or(updated);
                let mid = super::util::message_id_for(&chat.id, &first.id);
                if importance == Importance::Urgent && !teams_core::client::group::same_person(&first.sender_id, self_id)
                    && !first_mine && !teams_core::client::importance::acknowledged(&props, self_id) {
                    pending_acks.push(mid.clone());
                }
                let new_day = previous.map(|(_, _, day)| day) != Some(first_day);
                let stacked = !new_day && !first.sender_id.is_empty() && previous.is_some_and(|(sender, ms, _)| {
                    sender == first.sender_id.as_str() && ms > 0 && first_ms - ms <= 300_000
                });
                previous = Some((if activity.is_some() { "" } else { first.sender_id.as_str() }, first_ms, first_day));
                let mut emoji: HashMap<String, String> = teams_core::html::inline_emojis(&source.html).into_iter()
                    .filter(|(_, url)| teams_core::client::media_access(url).is_ok()).collect();
                for key in shortcode_keys(&text) {
                    if let Some(url) = teams_core::emoji::artwork(&key) {
                        emoji.entry(key).or_insert(url);
                    }
                }
                let preview: String = teams_core::html::one_line(&text).chars().take(120).collect();
                let reactions_meta = reaction_metadata(first, chat, self_id);
                let mut attachments_meta: Vec<serde_json::Value> = Vec::new();
                for att in first.attachments.iter().filter(|_| !deleted) {
                    if att.name.is_empty() && att.url.is_empty() {
                        continue;
                    }
                    let name = if att.name.is_empty() { "Shared file".to_string() } else { att.name.clone() };
                    let ext = file_badge(&name, &att.kind);
                    let host = url_host(&att.url);
                    attachments_meta.push(serde_json::json!({
                        "name": name,
                        "url": att.url,
                        "size": att.size,
                        "ext": ext,
                        "host": host
                    }));
                    shared_items.push(serde_json::json!({
                        "kind": "file",
                        "title": name,
                        "url": att.url,
                        "ext": ext,
                        "host": host,
                        "size": att.size,
                        "by": first.sender_name,
                        "messageId": mid
                    }));
                }
                let mut links_meta: Vec<serde_json::Value> = Vec::new();
                let properties = first.properties.as_deref().unwrap_or_default();
                let has_preview_property = properties.contains("\"links\"") || properties.contains("\"urlpreviews\"");
                let preview_card = if !deleted && has_preview_property {
                    teams_core::client::preview::Preview::received(properties)
                } else { None };
                if let Some(card) = &preview_card && !first.links.iter().any(|link| link.url == card.url) {
                    let host = url_host(&card.url);
                    let title = match &card.status {
                        teams_core::client::preview::Status::Ready(data) => data.title.as_deref().unwrap_or(&host),
                        _ => &host,
                    };
                    shared_items.push(serde_json::json!({"kind":"link", "title":title, "url":card.url, "ext":"LINK",
                        "host":host, "by":first.sender_name, "messageId":mid}));
                }
                for link in first.links.iter().filter(|_| !deleted) {
                    if link.url.is_empty() {
                        continue;
                    }
                    let host = url_host(&link.url);
                    let title = if link.text.trim().is_empty() {
                        if host.is_empty() { link.url.clone() } else { host.clone() }
                    } else {
                        link.text.trim().to_string()
                    };
                    links_meta.push(serde_json::json!({
                        "title": title,
                        "url": link.url,
                        "host": host
                    }));
                    shared_items.push(serde_json::json!({
                        "kind": "link",
                        "title": title,
                        "url": link.url,
                        "ext": "LINK",
                        "host": host,
                        "by": first.sender_name,
                        "messageId": mid
                    }));
                }
                let read_horizon_ms = teams_core::client::arrival_ms(&chat.read_horizon).unwrap_or(0);
                let receipt = if !first_mine {
                    ""
                } else if !first.delivery.is_empty() {
                    first.delivery.as_str()
                } else if read_horizon_ms > 0 && first_ms > 0 && first_ms <= read_horizon_ms {
                    "seen"
                } else {
                    "sent"
                };
                let jumbo_meta: Vec<serde_json::Value> = teams_core::jumbo::detect(&source.html)
                    .map(|items| {
                        items
                            .iter()
                            .map(|item| {
                                let key = item.id.clone().or_else(|| glyph_key(&item.glyph));
                                let url = key
                                    .as_deref()
                                    .and_then(|key| emoji.get(key).cloned())
                                    .or_else(|| key.as_deref().and_then(teams_core::emoji::artwork));
                                serde_json::json!({"glyph": item.glyph, "url": url})
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                headers.insert(mid.clone(), serde_json::json!({
                    "activity": activity,
                    "sender": first.sender_name,
                    "senderId": first.sender_id,
                    "messageId": first.id,
                    "importance": importance,
                    "gifs": gifs,
                    "gifOnly": gif_only,
                    "chatId": chat.id,
                    "parentMessageId": first.parent_message_id,
                    "sourceHtml": (!deleted && (first_mine || super::formatting::rich_message(&source.html))).then_some(&source.html),
                    "forwarded": teams_core::client::forward::attribution(first, chats, self_id, self_name),
                    "arrival": first.arrival,
                    "preview": preview,
                    "deleted": deleted,
                    "at": first_ms,
                    "newDay": new_day,
                    "stacked": stacked,
                    "emoji": emoji,
                    "jumbo": jumbo_meta,
                    "reactions": reactions_meta,
                    "attachments": attachments_meta,
                    "links": links_meta,
                    "previewCard": preview_card,
                    "hasPreviewProperty": has_preview_property,
                    "pinned": first.pinned,
                    "pinActor": first.pinned.then(|| teams_core::client::pins::pinned_time(first)
                        .and_then(|time| pin_actors.get(&time))).flatten(),
                    "receipt": receipt,
                    "version": first.version,
                    "messageType": first.message_type,
                    "translated": translation.is_some(),
                    "hasTranslation": first.translation.is_some(),
                    "mentionsMe": first.mentions_me,
                    "isReply": first.reply_to.is_some()
                }));
                if first_mine {
                    items.push(serde_json::json!({
                        "id": mid,
                        "type": "user",
                        "text": text,
                        "time": {"created": at}
                    }));
                } else {
                    let name = if first.sender_name.is_empty() { "Unknown".to_string() } else { first.sender_name.clone() };
                    if activity.is_none() && !people.contains(&name) {
                        people.push(name.clone());
                    }
                    items.push(serde_json::json!({
                        "id": mid,
                        "type": "assistant",
                        "agent": "build",
                        "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
                        "content": [{"type": "text", "text": text}],
                        "time": {"created": at, "completed": at + 5_000}
                    }));
                }
            }
        }
        if raw.is_none() && !chat.preview.is_empty() {
            let sender = chat
                .members
                .iter()
                .find(|m| m.id == chat.last_sender)
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Teams".to_string());
            if !people.contains(&sender) {
                people.push(sender.clone());
            }
            let mid = format!("msg_teams{}", &teams_core::cache::digest_of(&[&chat.id, "preview"])[..24]);
            headers.insert(mid.clone(), serde_json::json!({"sender": sender, "at": teams_core::client::arrival_ms(&chat.ts), "newDay": true}));
            search_msgs.push(serde_json::json!({"id": mid, "text": chat.preview, "sender": sender}));
            items.push(serde_json::json!({
                "id": mid,
                "type": "assistant",
                "agent": "build",
                "model": {"id": "teams-chat", "providerID": "teams", "variant": ""},
                "content": [{"type": "text", "text": chat.preview}],
                "time": {"created": updated, "completed": updated + 5_000}
            }));
        }
        for item in &items {
            if let Some(mid) = item["id"].as_str() {
                let text = item["content"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| {
                        item["content"]
                            .as_array()
                            .and_then(|arr| arr.iter().find_map(|c| c["text"].as_str()))
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
                let clean = text.trim().to_string();
                if !clean.is_empty() && !search_msgs.iter().any(|m| m["id"].as_str() == Some(mid)) {
                    search_msgs.push(serde_json::json!({"id": mid, "text": clean}));
                }
            }
        }
        let incoming_ids: Vec<String> = items
            .iter()
            .filter(|it| it["type"].as_str() == Some("assistant"))
            .filter_map(|it| it["id"].as_str().map(str::to_string))
            .collect();
        out_messages.insert(sid.clone(), serde_json::Value::Array(items));
        let unread_count = if chat.unread_count > 0 { chat.unread_count } else if chat.unread { 1 } else { 0 };
        let meeting = chat.thread_type.to_ascii_lowercase().contains("meeting")
            || chat.id.to_ascii_lowercase().starts_with("19:meeting_");
        teams_ext.insert(
            sid.clone(),
            serde_json::json!({
                "people": people,
                "roster": chat.members,
                "chatType": chat.thread_type,
                "meeting": meeting,
                "preview": chat.preview,
                "lastId": chat.last_id,
                "lastTime": teams_core::client::arrival_ms(&chat.ts),
                "lastSender": chat.last_sender,
                "importance": chat.importance,
                "lastUrgentAcknowledged": chat.last_urgent_acknowledged,
                "unreadImportance": chat.unread_importance,
                "latestImportance": latest_importance.map(|(value, at)| serde_json::json!({"value":value,"at":at})),
                "pendingAcks": pending_acks,
                "peopleIds": people_ids,
                "messages": search_msgs,
                "shared": shared_items,
                "incomingIds": incoming_ids,
                "unread": chat.unread || unread_count > 0,
                "unreadCount": unread_count,
                "muted": chat.muted,
                "pinned": chat.pinned,
                "presence": chat.presence,
                "typing": chat.typing,
                "photoKey": chat_avatar_key(chat, self_id, self_name)
            }),
        );
    }
    let open = sessions.first().and_then(|s| s["id"].as_str().map(str::to_string));
    let tabs: Vec<serde_json::Value> = sessions
        .iter()
        .take(8)
        .filter_map(|s| s["id"].as_str().map(serde_json::Value::from))
        .collect();
    let root = serde_json::json!({
        "now": now,
        "home": std::env::var("HOME").unwrap_or_else(|_| "/Users/demo".to_string()),
        "agents": ["build"],
        "agent_list": [{"id": "build", "name": "build", "mode": "primary", "description": "The default agent."}],
        "files": [],
        "commands": [
            {"name": "new-chat", "description": "Start a new chat"},
            {"name": "search", "description": "Search chats and people"},
            {"name": "settings", "description": "Open settings"}
        ],
        "skills": [],
        "models": [{"id": "teams-chat", "provider": "teams", "group": "Teams", "name": "Teams Chat", "variants": [], "limit": {"context": 0}}],
        "projects": projects,
        "sessions": sessions,
        "messages": out_messages,
        "open": open,
        "tabs": tabs,
        "running": [],
        "requests": [],
        "status_events": [],
        "stream": {"events": []},
        "reply": [],
        "question": {},
        "vcs": {},
        "diffs": {},
        "file_contents": {},
        "teams": {"chats": teams_ext, "messages": headers, "mapping": chat_by_session, "folders": folders}
    });
    (root.to_string(), chat_by_session)
}

pub(crate) fn fixture_from_cache(cache: &Cache, session: Option<&Session>, selected: Option<&str>) -> Option<(String, HashMap<String, String>)> {
    let chats = cache.load_chats();
    if chats.is_empty() {
        return None;
    }
    let folders = cache.load_folders();
    let mut messages: HashMap<String, Vec<Message>> = HashMap::new();
    if let Some(chat) = selected.map_or_else(|| chats.first(), |id| chats.iter().find(|c| c.id == id)) {
        let list = cache.load_messages(&chat.id);
        if !list.is_empty() {
            messages.insert(chat.id.clone(), list);
        }
    }
    if let Some(session) = session {
        append_pending(cache, session, &mut messages);
    }
    let (name, id) = session
        .map(|s| (s.display_name.clone(), s.account_id.clone()))
        .unwrap_or_default();
    Some(fixture_json(&chats, &folders, &messages, &name, &id))
}

pub(crate) fn append_pending(cache: &Cache, session: &Session, messages: &mut HashMap<String, Vec<Message>>) {
    let records = teams_core::outbox::load(cache);
    for record in records.iter().filter(|record| record.kind == teams_core::outbox::OutboxKind::Send) {
        let pending = teams_core::outbox::pending_messages(std::slice::from_ref(record), &record.chat_id, session);
        messages.entry(record.chat_id.clone()).or_default().extend(pending);
    }
}

pub(crate) fn fixture_with_pending(
    cache: &Cache,
    session: &Session,
    chats: &[Chat],
    folders: &[Folder],
    messages: &HashMap<String, Vec<Message>>,
) -> (String, HashMap<String, String>) {
    let mut merged = messages.clone();
    append_pending(cache, session, &mut merged);
    fixture_json(chats, folders, &merged, &session.display_name, &session.account_id)
}
