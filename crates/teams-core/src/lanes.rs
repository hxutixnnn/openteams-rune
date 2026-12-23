use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::cache::Cache;
use crate::client::HttpTeamsRead;
use crate::domain::{Folder, Reaction, Session};

pub const SIDEBAR_INTERVAL_SECS: u64 = 120;
pub const MESSAGES_INTERVAL_SECS: u64 = 30;
pub const REACTION_GROUPS_MAX: usize = 10;
pub const REACTION_PAGE_SIZE: usize = 200;

const ANNOTATION_KEYS: [&str; 3] = ["follow", "star", "acks"];
const CONVERSATION_PAGE_SIZE: usize = 200;
const CONVERSATION_PAGES_MAX: usize = 100;
const FOLDER_QUERY: &str = "supportsAdditionalSystemGeneratedFolders=true&supportsSliceItems=true";
const MESSAGING_BASE_PREFIX: &str = "https://teams.cloud.microsoft/api/chatsvc";
const BODY_LIMIT: u64 = 4_000_000;

#[derive(Clone, Copy, Debug)]
pub struct Lane {
    interval: Duration,
    last: Option<Instant>,
    running: bool,
}

impl Lane {
    pub fn new(secs: u64) -> Self {
        Self {
            interval: Duration::from_secs(secs),
            last: None,
            running: false,
        }
    }

    pub fn due(&self, polling: bool) -> bool {
        !self.running && self.last.is_none_or(|last| polling && last.elapsed() >= self.interval)
    }

    pub fn start(&mut self) {
        self.running = true;
        self.last = Some(Instant::now());
    }

    pub fn finish(&mut self) {
        self.running = false;
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn force(&mut self) {
        self.last = None;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Lanes {
    pub sidebar: Lane,
    pub messages: Lane,
    pub reactions: Lane,
    pub settings: Lane,
}

impl Default for Lanes {
    fn default() -> Self {
        Self {
            sidebar: Lane::new(SIDEBAR_INTERVAL_SECS),
            messages: Lane::new(MESSAGES_INTERVAL_SECS),
            reactions: Lane::new(MESSAGES_INTERVAL_SECS),
            settings: Lane::new(SIDEBAR_INTERVAL_SECS),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReactionUpdate {
    pub message_id: String,
    pub reactions: Vec<Reaction>,
    pub properties: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatSetting {
    Mute(bool),
    Pin(bool),
    Move { neighbor: String, up: bool },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatSettings {
    pub muted: Option<Vec<String>>,
    pub pinned: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FolderChange {
    Create { name: String, chat_id: Option<String>, from_folder_id: Option<String> },
    Rename { folder_id: String, name: String },
    Delete { folder_id: String },
    Move { chat_id: String, from_folder_id: Option<String>, to_folder_id: Option<String> },
}

pub fn reaction_window(
    session: &Session,
    chat_id: &str,
    anchor_ms: i64,
    page_size: usize,
) -> Result<Vec<ReactionUpdate>, String> {
    if let Some(path) = synthetic_path() {
        let line = serde_json::json!({
            "type": "reaction_window",
            "chat": chat_id,
            "anchorMs": anchor_ms,
            "pageSize": page_size
        });
        record(&path, &line);
        return Ok(Vec::new());
    }
    if anchor_ms <= 0 {
        return Err("invalid reaction anchor".to_string());
    }
    let url = format!(
        "{}/v1/users/ME/conversations/{}/messages/epochTimeStamp/{anchor_ms}?pageSize={}&direction=BACKWARD&includeMetadata=true&locationType=Primary",
        messaging_base(session)?,
        esc(chat_id),
        page_size.clamp(1, REACTION_PAGE_SIZE)
    );
    let (status, body) = request(&url, messaging_token(session)?, "GET", None)?;
    ok(status)?;
    Ok(reaction_updates(&body))
}

pub fn chat_settings(session: &Session, dir: Option<&Path>) -> ChatSettings {
    if let Some(dir) = dir {
        let Some(path) = synthetic_path() else { return ChatSettings::default() };
        let line = serde_json::json!({"type": "chat_settings"});
        record(&path, &line);
        if !dir.join("favorites.json").exists() && !dir.join("alerts-0.json").exists() {
            return ChatSettings::default();
        }
    }
    ChatSettings {
        pinned: read_favorites(session, dir, "favorites").ok().map(|(_, ids)| ids),
        muted: muted_chats(session, dir).ok(),
    }
}

pub fn set_chat_setting(
    session: &Session,
    chat_id: &str,
    setting: &ChatSetting,
    dir: Option<&Path>,
) -> Result<Option<Vec<String>>, String> {
    match setting {
        ChatSetting::Mute(muted) => set_muted(session, chat_id, *muted, dir).map(|()| None),
        _ => update_favorites(session, chat_id, setting, dir).map(Some),
    }
}

pub enum ReadOutcome {
    Read(String),
    Skipped(String),
    Failed(String),
}

fn read_target(cache: &Cache, chat: &str) -> Option<(i64, String)> {
    let messages = cache.load_messages(chat);
    let latest = messages.iter().max_by_key(|m| crate::client::arrival_ms(&m.arrival).unwrap_or(0))?;
    let arrival_ms = crate::client::arrival_ms(&latest.arrival)? as i64;
    if arrival_ms <= 0 {
        return None;
    }
    let client = latest.client_message_id.as_deref().and_then(|c| c.split('_').next_back()).unwrap_or("0");
    if client.is_empty() || client.len() > 30 || !client.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((arrival_ms, client.to_string()))
}

pub fn mark_all_read(session: &Session, cache: &Cache, chats: &[String], dir: Option<&Path>, send_receipts: bool) -> Vec<ReadOutcome> {
    let mut out = Vec::new();
    if !send_receipts {
        let mut local = cache.load_chats();
        let mut changed = false;
        for chat in chats {
            if read_target(cache, chat).is_none() {
                out.push(ReadOutcome::Skipped(chat.clone()));
                continue;
            }
            if let Some(entry) = local.iter_mut().find(|entry| &entry.id == chat) {
                entry.unread = false;
                entry.unread_count = 0;
                changed = true;
            }
            out.push(ReadOutcome::Read(chat.clone()));
        }
        if changed {
            let _ = cache.save_chats(&local);
        }
        return out;
    }
    let Ok(base) = messaging_base(session) else {
        return chats.iter().map(|chat| ReadOutcome::Failed(chat.clone())).collect();
    };
    let token = messaging_token(session).unwrap_or_default();
    let now = crate::client::now_ms();
    for chat in chats {
        let Some((arrival_ms, client)) = read_target(cache, chat) else {
            out.push(ReadOutcome::Skipped(chat.clone()));
            continue;
        };
        if token.is_empty() {
            out.push(ReadOutcome::Failed(chat.clone()));
            continue;
        }
        let url = format!(
            "{base}/v1/users/ME/conversations/{}/properties?name=consumptionhorizon",
            esc(chat)
        );
        let body = json!({ "consumptionhorizon": format!("{arrival_ms};{now};{client}") });
        let op = format!("mark-all-read-{}", &crate::cache::digest_of(&[chat.as_str()])[..12]);
        match control_request(&url, token, "PUT", Some(&body), dir, &op, chat).and_then(|(status, _)| ok(status)) {
            Ok(()) => out.push(ReadOutcome::Read(chat.clone())),
            Err(_) => out.push(ReadOutcome::Failed(chat.clone())),
        }
    }
    out
}

fn reaction_updates(body: &Value) -> Vec<ReactionUpdate> {
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut updates: Vec<ReactionUpdate> = Vec::new();
    for message in messages {
        let Some(message_id) = id_text(message.get("id")) else {
            continue;
        };
        let properties = properties_of(message);
        let reactions = emotion_reactions(properties.as_ref());
        if reactions.is_empty() {
            continue;
        }
        updates.push(ReactionUpdate {
            message_id,
            reactions,
            properties: properties.map(|value| value.to_string()),
        });
    }
    updates
}

fn emotion_reactions(properties: Option<&Value>) -> Vec<Reaction> {
    let Some(entries) = properties
        .and_then(|value| value.get("emotions"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut reactions: Vec<Reaction> = Vec::new();
    for entry in entries {
        let Some(key) = entry
            .get("key")
            .and_then(Value::as_str)
            .filter(|key| !key.is_empty() && !ANNOTATION_KEYS.contains(key))
        else {
            continue;
        };
        let count = entry
            .get("users")
            .and_then(Value::as_array)
            .map_or(0, |users| users.len() as u32);
        if count == 0 {
            continue;
        }
        match reactions.iter_mut().find(|reaction| reaction.key == key) {
            Some(reaction) => reaction.count += count,
            None => reactions.push(Reaction {
                key: key.to_string(),
                count,
            }),
        }
    }
    reactions
}

fn properties_of(message: &Value) -> Option<Value> {
    let properties = message.get("properties")?;
    match properties {
        Value::String(text) => serde_json::from_str(text).ok(),
        Value::Array(_) | Value::Object(_) => Some(properties.clone()),
        _ => None,
    }
}

fn id_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && float >= 0.0 => {
                format!("{float:.0}")
            }
            _ => number.to_string(),
        }),
        _ => None,
    }
}

fn muted_chats(session: &Session, dir: Option<&Path>) -> Result<Vec<String>, String> {
    let base = messaging_base(session)?;
    let token = messaging_token(session)?;
    let mut url = format!(
        "{base}/v1/users/ME/conversations?view=msnp24Equivalent&pageSize={CONVERSATION_PAGE_SIZE}&startTime=1&targetType=All"
    );
    let mut muted: Vec<String> = Vec::new();
    for page in 0..CONVERSATION_PAGES_MAX {
        let (status, body) = control_request(&url, token, "GET", None, dir, &format!("alerts-{page}"), "")?;
        ok(status)?;
        let conversations = body["conversations"].as_array().ok_or("Invalid conversations response")?;
        if conversations.is_empty() {
            return Ok(muted);
        }
        for conversation in conversations {
            if conversation
                .pointer("/properties/alerts")
                .and_then(Value::as_str)
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("false"))
                && let Some(id) = id_text(conversation.get("id"))
            {
                muted.push(id);
            }
        }
        let Some(link) = body.pointer("/_metadata/backwardLink").and_then(Value::as_str).filter(|s| !s.is_empty())
            else { return Ok(muted) };
        let next = next_page(link, &base).ok_or("Invalid conversation page")?;
        if next == url { return Err("Repeated conversation page".into()); }
        url = next;
    }
    Err("Too many conversation pages".into())
}

fn read_favorites(session: &Session, dir: Option<&Path>, file: &str) -> Result<(Value, Vec<String>), String> {
    let (status, body) = control_request(&folders_url(session)?, csa_token(session)?, "GET", None, dir, file, "")?;
    ok(status)?;
    let folders = body["conversationFolders"].as_array().ok_or("Invalid folder response")?;
    let mut ids = Vec::new();
    if let Some(folder) = folders.iter().find(|f| f["folderType"] == "Favorites" && f["isDeleted"] != true) {
        for item in folder["conversationFolderItems"].as_array().ok_or("Invalid Favorites")? {
            let id = item["conversationId"].as_str().filter(|s| !s.is_empty()).ok_or("Missing folder item")?;
            if ids.iter().any(|value| value == id) { return Err("Duplicate folder item".into()); }
            ids.push(id.to_owned());
        }
    }
    Ok((body, ids))
}

fn set_muted(session: &Session, chat_id: &str, muted: bool, dir: Option<&Path>) -> Result<(), String> {
    let url = format!(
        "{}/v1/users/ME/conversations/{}/properties?name=alerts",
        messaging_base(session)?,
        esc(chat_id)
    );
    let alerts = if muted { "false" } else { "true" };
    let body = serde_json::json!({"alerts": alerts});
    let op = if muted { "mute_chat" } else { "unmute_chat" };
    let (status, _) = control_request(&url, messaging_token(session)?, "PUT", Some(&body), dir, op, chat_id)?;
    ok(status)
}

fn update_favorites(session: &Session, chat_id: &str, change: &ChatSetting, dir: Option<&Path>) -> Result<Vec<String>, String> {
    let url = folders_url(session)?;
    let token = csa_token(session)?;
    let op = match change {
        ChatSetting::Pin(true) => "pin_chat",
        ChatSetting::Pin(false) => "unpin_chat",
        ChatSetting::Move { .. } => "reorder_chat",
        ChatSetting::Mute(_) => unreachable!(),
    };
    for attempt in 0..2 {
        let file = if attempt == 0 { format!("before-{op}") } else { "favorites-retry".to_string() };
        let (state, mut ids) = read_favorites(session, dir, &file)?;
        let folder_id = favorites_folder(&state)
            .and_then(|folder| folder.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| "no favorites folder".to_string())?;
        let version = hierarchy_version(&state)
            .ok_or_else(|| "folder hierarchy version missing".to_string())?;
        let position = ids.iter().position(|id| id == chat_id);
        let action = match change {
            ChatSetting::Pin(pin) if *pin == position.is_some() => return Ok(ids),
            ChatSetting::Pin(true) => {
                ids.insert(0, chat_id.to_string());
                json!({"action":"AddItem", "folderId":folder_id, "itemId":chat_id, "itemIndex":0})
            }
            ChatSetting::Pin(false) => {
                ids.retain(|id| id != chat_id);
                json!({"action":"RemoveItem", "folderId":folder_id, "itemId":chat_id})
            }
            ChatSetting::Move { neighbor, up } => {
                let index = position.ok_or("Chat is no longer pinned")?;
                ids.remove(index);
                let other = ids.iter().position(|id| id == neighbor).ok_or("Pinned order changed")?;
                ids.insert(other + usize::from(!*up), chat_id.to_owned());
                json!({"action":"ReorderItems", "folderId":folder_id, "newItemsOrder":ids})
            }
            ChatSetting::Mute(_) => unreachable!(),
        };
        let body = json!({
            "folderHierarchyVersion": version,
            "supportsAdditionalSystemGeneratedFolders": true,
            "supportsSliceItems": true,
            "actions": [action]
        });
        let (status, answer) = control_request(&url, token, "POST", Some(&body), dir, op, chat_id)?;
        if (200..300).contains(&status) {
            return Ok(ids);
        }
        let code = answer.pointer("/error/errorCode").or_else(|| answer.pointer("/error/code")).and_then(Value::as_str);
        if status != 412 && !(status == 400 && matches!((change, code),
            (ChatSetting::Pin(true), Some("ConversationAlreadyLinkedWithFolder")) | (ChatSetting::Pin(false), Some("ItemNotFound")))) {
            return Err(format!("Teams HTTP {status}"));
        }
    }
    Err("Teams HTTP 412".to_string())
}

pub fn update_folder(
    session: &Session,
    cache: &Cache,
    change: &FolderChange,
    dir: Option<&Path>,
) -> Result<(), String> {
    let op = match change {
        FolderChange::Create { .. } => "create_section",
        FolderChange::Rename { .. } => "rename_section",
        FolderChange::Delete { .. } => "delete_section",
        FolderChange::Move { .. } => "move_section",
    };
    let subject = match change {
        FolderChange::Create { chat_id, .. } => chat_id.as_deref().unwrap_or(""),
        FolderChange::Rename { folder_id, .. } | FolderChange::Delete { folder_id } => folder_id,
        FolderChange::Move { chat_id, .. } => chat_id,
    };
    let (status, state) = control_request(
        &folders_url(session)?,
        csa_token(session)?,
        "GET",
        None,
        dir,
        &format!("before-{op}"),
        subject,
    )?;
    ok(status)?;
    let version = hierarchy_version(&state).ok_or_else(|| "folder hierarchy version missing".to_string())?;
    let mut folders = folder_list(&state);
    let collection = folders_url(session)?;
    let (url, method, body) = match change {
        FolderChange::Create { name, chat_id, from_folder_id } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("Section name is empty".to_string());
            }
            let mut add = json!({"action": "AddFolder"});
            if let Some(chat_id) = chat_id {
                add["itemId"] = json!(chat_id);
            }
            let mut actions = vec![add];
            if let (Some(folder_id), Some(chat_id)) = (from_folder_id, chat_id) {
                actions.push(json!({"action": "RemoveItem", "folderId": folder_id, "itemId": chat_id}));
            }
            (
                collection,
                "POST",
                json!({
                    "folderHierarchyVersion": version,
                    "supportsAdditionalSystemGeneratedFolders": true,
                    "supportsSliceItems": true,
                    "folderName": name,
                    "isExpanded": true,
                    "actions": actions,
                }),
            )
        }
        FolderChange::Rename { folder_id, name } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("Section name is empty".to_string());
            }
            let Some(folder) = folders.iter_mut().find(|folder| &folder.id == folder_id) else {
                return Err("Section no longer exists".to_string());
            };
            folder.name = name.to_owned();
            (
                folder_item_url(session, folder_id)?,
                "PUT",
                json!({
                    "id": folder_id,
                    "folderName": name,
                    "folderHierarchyVersion": version,
                    "supportsAdditionalSystemGeneratedFolders": true,
                    "supportsSliceItems": true,
                }),
            )
        }
        FolderChange::Delete { folder_id } => {
            if !folders.iter().any(|folder| &folder.id == folder_id && folder.folder_type == "UserCreated") {
                return Err("Section no longer exists".to_string());
            }
            folders.retain(|folder| &folder.id != folder_id);
            (
                folder_item_url(session, folder_id)?,
                "DELETE",
                json!({
                    "folderHierarchyVersion": version,
                    "supportsAdditionalSystemGeneratedFolders": true,
                    "supportsSliceItems": true,
                }),
            )
        }
        FolderChange::Move { chat_id, from_folder_id, to_folder_id } => {
            if from_folder_id == to_folder_id {
                return Ok(());
            }
            let mut actions = Vec::new();
            if let Some(destination) = to_folder_id {
                let Some(folder) = folders.iter_mut().find(|folder| {
                    &folder.id == destination && folder.folder_type == "UserCreated"
                }) else {
                    return Err("Destination section no longer exists".to_string());
                };
                if !folder.chat_ids.contains(chat_id) {
                    actions.push(json!({
                        "action": "AddItem",
                        "folderId": destination,
                        "itemId": chat_id,
                        "itemIndex": folder.chat_ids.len(),
                    }));
                    folder.chat_ids.push(chat_id.clone());
                }
            }
            if let Some(source) = from_folder_id {
                let Some(folder) = folders.iter_mut().find(|folder| &folder.id == source) else {
                    return Err("Source section no longer exists".to_string());
                };
                actions.push(json!({"action": "RemoveItem", "folderId": source, "itemId": chat_id}));
                folder.chat_ids.retain(|id| id != chat_id);
            }
            if actions.is_empty() {
                return Err("Chat is not in a section".to_string());
            }
            (
                collection,
                "POST",
                json!({
                    "folderHierarchyVersion": version,
                    "supportsAdditionalSystemGeneratedFolders": true,
                    "supportsSliceItems": true,
                    "actions": actions,
                }),
            )
        }
    };
    let (status, answer) = control_request(&url, csa_token(session)?, method, Some(&body), dir, op, subject)?;
    ok(status)?;
    let confirmed = folder_list(&answer);
    if matches!(change, FolderChange::Create { .. }) && confirmed.is_empty() {
        return Err("New folder missing from response".to_string());
    }
    let folders = if confirmed.is_empty() { folders } else { confirmed };
    cache.save_folders(&folders)?;
    let mut chats = cache.load_chats();
    for chat in &mut chats {
        chat.folder_id = folders
            .iter()
            .find(|folder| folder.chat_ids.contains(&chat.id))
            .map(|folder| folder.id.clone());
    }
    cache.save_chats(&chats)?;
    if let Some(dir) = dir {
        if let Ok(body) = serde_json::to_vec(&folders) {
            let _ = std::fs::write(dir.join("folders.json"), body);
        }
        if let Ok(body) = serde_json::to_vec(&chats) {
            let _ = std::fs::write(dir.join("chats.json"), body);
        }
    }
    Ok(())
}

fn folder_list(body: &Value) -> Vec<Folder> {
    body.get("conversationFolders")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|folder| folder["isDeleted"] != true)
        .filter_map(|folder| {
            let folder_type = folder["folderType"].as_str().unwrap_or_default().to_owned();
            if !matches!(folder_type.as_str(), "Favorites" | "UserCreated") {
                return None;
            }
            let chat_ids = folder["conversationFolderItems"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| {
                    item["itemType"].as_str().is_none_or(|kind| kind == "Conversation")
                })
                .filter_map(|item| item["conversationId"].as_str().map(str::to_owned))
                .collect();
            Some(Folder {
                id: folder["id"].as_str()?.to_owned(),
                name: folder["name"].as_str().unwrap_or_default().to_owned(),
                folder_type,
                is_deleted: false,
                chat_ids,
            })
        })
        .collect()
}

fn folder_item_url(session: &Session, folder_id: &str) -> Result<String, String> {
    Ok(format!(
        "{}/api/v1/teams/users/me/conversationFolders/{}?{FOLDER_QUERY}",
        csa_base(session)?,
        esc(folder_id)
    ))
}

fn favorites_folder(body: &Value) -> Option<&Value> {
    body.get("conversationFolders")?
        .as_array()?
        .iter()
        .find(|folder| {
            folder.get("folderType").and_then(Value::as_str) == Some("Favorites")
                && folder.get("isDeleted").and_then(Value::as_bool) != Some(true)
        })
}

fn hierarchy_version(body: &Value) -> Option<i64> {
    match body.get("folderHierarchyVersion")? {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|float| float.is_finite() && float.fract() == 0.0)
                .map(|float| float as i64)
        }),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn next_page(link: &str, base: &str) -> Option<String> {
    let page = url::Url::parse(link).ok()?;
    let host = page.host_str()?;
    (page.scheme() == "https" && page.port().is_none() && page.username().is_empty() && page.password().is_none()
        && (link.starts_with(&format!("{base}/")) || host.ends_with(".teams.microsoft.com"))
        && page.path().ends_with("/v1/users/ME/conversations")).then(|| link.to_owned())
}

fn folders_url(session: &Session) -> Result<String, String> {
    Ok(format!(
        "{}/api/v1/teams/users/me/conversationFolders?{FOLDER_QUERY}",
        csa_base(session)?
    ))
}

pub(crate) fn messaging_base(session: &Session) -> Result<String, String> {
    let base = session.messaging_base.trim_end_matches('/');
    if base == MESSAGING_BASE_PREFIX {
        return Ok(base.to_string());
    }
    let region = base
        .strip_prefix(MESSAGING_BASE_PREFIX)
        .and_then(|rest| rest.strip_prefix('/'))
        .ok_or_else(|| "Unsafe Teams base URL".to_string())?;
    if region.is_empty()
        || !region
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("Unsafe Teams base URL".to_string());
    }
    Ok(base.to_string())
}

fn csa_base(session: &Session) -> Result<String, String> {
    if !HttpTeamsRead::validate_csa_base(&session.csa_base) {
        return Err("Unsafe Teams base URL".to_string());
    }
    Ok(session.csa_base.trim_end_matches('/').to_string())
}

fn messaging_token(session: &Session) -> Result<&str, String> {
    if session.messaging_token.is_empty() {
        return Err("no messaging token".to_string());
    }
    Ok(session.messaging_token.as_str())
}

fn csa_token(session: &Session) -> Result<&str, String> {
    if session.csa_token.is_empty() {
        return Err("no csa token".to_string());
    }
    Ok(session.csa_token.as_str())
}

fn esc(id: &str) -> String {
    let mut out = String::new();
    for b in id.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn synthetic_path() -> Option<std::ffi::OsString> {
    std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND")
}

fn record(path: &std::ffi::OsString, line: &Value) {
    crate::client::write_synthetic_outbound(path, line);
}

pub(crate) fn control_request(url: &str, token: &str, method: &str, body: Option<&Value>, dir: Option<&Path>,
    op: &str, chat: &str) -> Result<(u16, Value), String> {
    if let Some(dir) = dir {
        let mut line = json!({"type":op,"method":method,"url":url,"chat":chat,
            "headers":headers(url, body).into_iter().collect::<std::collections::BTreeMap<_, _>>()});
        if let Some(value) = body { line["body"] = value.clone(); }
        let response = crate::client::synthetic_response(dir, &format!("{op}.json"), line)?;
        let status = response["status"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or("Missing status")?;
        return Ok((status, response["body"].clone()));
    }
    request(url, token, method, body)
}

fn headers(url: &str, body: Option<&Value>) -> Vec<(&'static str, &'static str)> {
    let mut headers = vec![("Accept", "application/json")];
    if !url.contains("/api/csa/") {
        headers.extend([("X-MS-Migration", "True"), ("X-Ms-Test-User", "False")]);
    }
    if body.is_some() { headers.push(("content-type", "application/json")); }
    headers
}

fn authorized<T>(mut request: ureq::RequestBuilder<T>, token: &str, url: &str, body: Option<&Value>) -> ureq::RequestBuilder<T> {
    for (name, value) in headers(url, body) { request = request.header(name, value); }
    request.header("Authorization", format!("Bearer {token}"))
}

fn request(
    url: &str,
    token: &str,
    method: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(15)))
            .build(),
    );
    let sent = match (method, body) {
        ("PUT", Some(value)) => authorized(agent.put(url), token, url, body).send_json(value),
        ("POST", Some(value)) => authorized(agent.post(url), token, url, body).send_json(value),
        ("DELETE", Some(value)) => authorized(agent.delete(url).force_send_body(), token, url, body).send_json(value),
        ("DELETE", None) => authorized(agent.delete(url), token, url, body).call(),
        _ => authorized(agent.get(url), token, url, body).call(),
    };
    let mut response = sent.map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
        other => other.to_string(),
    })?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn ok(status: u16) -> Result<(), String> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("Teams HTTP {status}"))
    }
}
