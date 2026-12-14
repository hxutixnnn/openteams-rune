//! Teams read client boundary. All wire parsing lives here; views only see
//! domain types. Endpoints, headers, and field names mirror the original
//! Swift client measured in its TeamsCore models and services. Live field
//! behaviour is unverified until a real sign-in pass on this Mac.

use std::collections::HashSet;

use serde_json::Value;

use crate::domain::{Attachment, ChannelRef, Chat, Folder, Mention, Message, Person, Reaction, ReplyRef, Session, SharedItem, TeamSection};

pub trait TeamsRead {
    fn chats(&self, continuation: Option<&str>) -> Result<(Vec<Chat>, Option<String>), String>;
    fn folders(&self) -> Result<Vec<Folder>, String>;
    fn messages(
        &self,
        chat_id: &str,
        page_token: Option<&str>,
    ) -> Result<(Vec<Message>, Option<String>), String>;
    fn mark_read(&self, chat_id: &str, message: &Message) -> Result<(), String>;
}

pub struct HttpTeamsRead {
    session: Session,
    agent: ureq::Agent,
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

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

fn parse_person(v: &Value) -> Person {
    let id = s(v, "mri").or_else(|| s(v, "objectId")).unwrap_or_default();
    let name = s(v, "displayName")
        .or_else(|| s(v, "friendlyName"))
        .unwrap_or_default();
    let name = match name.strip_prefix("Bot-") {
        Some(rest) if rest.len() == 36 && rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') => {
            "Bot".to_string()
        }
        _ => name,
    };
    Person { id, name }
}

fn props_json(v: &Value) -> Option<Value> {
    match v {
        Value::String(text) => serde_json::from_str(text).ok(),
        Value::Array(_) | Value::Object(_) => Some(v.clone()),
        _ => None,
    }
}

fn parse_mentions(props: &Value) -> Vec<Mention> {
    let Some(list) = props.get("mentions").and_then(props_json).and_then(|v| v.as_array().cloned()) else {
        return Vec::new();
    };
    let mut out: Vec<Mention> = Vec::new();
    for entry in &list {
        let mri = s(entry, "mri")
            .or_else(|| s(entry, "id"))
            .or_else(|| s(entry, "mriId"))
            .unwrap_or_default();
        let name = s(entry, "name")
            .or_else(|| s(entry, "displayName"))
            .or_else(|| s(entry, "userDisplayName"))
            .or_else(|| s(entry, "text"))
            .unwrap_or_default();
        if mri.is_empty() && name.is_empty() {
            continue;
        }
        if !out.iter().any(|m| m.mri == mri && m.name == name) {
            out.push(Mention { name, mri });
        }
    }
    out
}

fn parse_reply(props: &Value) -> Option<ReplyRef> {
    let list = props.get("qtdMsgs").and_then(props_json)?;
    let first = list.as_array()?.first()?;
    let message_id = s(first, "messageId").or_else(|| s(first, "id"))?;
    if message_id.is_empty() {
        return None;
    }
    let sender_id = s(first, "sender")
        .or_else(|| s(first, "senderId"))
        .or_else(|| s(first, "mri"))
        .unwrap_or_default();
    let time_ms = match first.get("time") {
        Some(Value::Number(n)) => n.as_f64().map(|v| if v > 100_000_000_000.0 { v as u64 } else { (v * 1000.0) as u64 }).unwrap_or(0),
        Some(Value::String(text)) => arrival_ms(text).unwrap_or(0),
        _ => 0,
    };
    Some(ReplyRef { message_id, sender_id, time_ms })
}

fn parse_attachments(props: &Value) -> Vec<Attachment> {
    let Some(list) = props.get("files").and_then(props_json).and_then(|v| v.as_array().cloned()) else {
        return Vec::new();
    };
    let mut out: Vec<Attachment> = Vec::new();
    for entry in &list {
        let url = s(entry, "webUrl")
            .or_else(|| s(entry, "fileUrl"))
            .or_else(|| s(entry, "downloadUrl"))
            .or_else(|| s(entry, "url"))
            .unwrap_or_default();
        if url.is_empty() {
            continue;
        }
        let name = s(entry, "fileName")
            .or_else(|| s(entry, "name"))
            .or_else(|| s(entry, "title"))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Shared file".to_string());
        let kind = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).filter(|ext| !ext.is_empty() && ext.len() <= 8).unwrap_or_else(|| "file".to_string());
        let size = match entry.get("fileSize").or_else(|| entry.get("size")) {
            Some(Value::Number(n)) => n.as_f64().map(|v| format_size(v)).unwrap_or_default(),
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let att = Attachment { name, url, kind, size };
        if !out.iter().any(|a| a.url == att.url && a.name == att.name) {
            out.push(att);
        }
    }
    out
}

fn format_size(bytes: f64) -> String {
    if bytes >= 1_000_000.0 {
        format!("{:.1} MB", bytes / 1_000_000.0).replace(".0 MB", " MB")
    } else if bytes >= 1_000.0 {
        format!("{:.0} KB", bytes / 1_000.0)
    } else if bytes > 0.0 {
        format!("{bytes:.0} B")
    } else {
        String::new()
    }
}

fn parse_reactions(props: &Value) -> Vec<Reaction> {
    if let Some(list) = props.get("reactions").and_then(|v| v.as_array()) {
        let mut out: Vec<Reaction> = Vec::new();
        for item in list {
            let key = s(item, "key").or_else(|| s(item, "type")).or_else(|| item.as_str().map(str::to_string));
            let Some(key) = key.filter(|k| !k.is_empty()) else {
                continue;
            };
            let count = item.get("count").and_then(|n| n.as_u64()).map(|n| n as u32).unwrap_or(1);
            if let Some(r) = out.iter_mut().find(|r| r.key == key) {
                r.count += count;
            } else {
                out.push(Reaction { key, count });
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    let Some(emotions) = props.get("emotions") else {
        return Vec::new();
    };
    let mut out: Vec<Reaction> = Vec::new();
    let mut add = |key: String| {
        if let Some(r) = out.iter_mut().find(|r| r.key == key) {
            r.count += 1;
        } else {
            out.push(Reaction { key, count: 1 });
        }
    };
    match emotions {
        Value::Array(items) => {
            for item in items {
                if let Some(k) = item.as_str() {
                    add(k.to_string());
                } else if let Some(k) = s(item, "key") {
                    add(k);
                }
            }
        }
        Value::Object(map) => {
            for k in map.keys() {
                add(k.clone());
            }
        }
        _ => {}
    }
    out
}

/// Milliseconds for a Teams arrival value: ISO text or a numeric string in
/// seconds or milliseconds, mirroring the original's resolveArrivalDate.
pub fn arrival_ms(value: &str) -> Option<u64> {
    if let Ok(n) = value.parse::<f64>() {
        if n <= 0.0 {
            return None;
        }
        let ms = if n > 100_000_000_000.0 { n } else { n * 1000.0 };
        return Some(ms as u64);
    }
    // ISO 8601: YYYY-MM-DDTHH:MM:SS(.fff)(Z|+HH:MM|-HH:MM), days-from-civil.
    let b = value.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, z: usize| value.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (
        num(0, 4)?,
        num(5, 7)?,
        num(8, 10)?,
        num(11, 13)?,
        num(14, 16)?,
        num(17, 19)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut ms = (((days * 24 + h) * 60 + mi) * 60 + sec) * 1000;
    let mut idx = 19;
    if b.get(idx) == Some(&b'.') {
        let start = idx + 1;
        let mut end = start;
        while b.get(end).is_some_and(|c| c.is_ascii_digit()) {
            end += 1;
        }
        let frac = &value[start..end];
        let scaled = format!("{frac:0<3}")[..3].to_string();
        ms += scaled.parse::<i64>().ok()?;
        idx = end;
    }
    match b.get(idx) {
        Some(b'Z') => Some(ms.max(0) as u64),
        Some(sign @ (b'+' | b'-')) => {
            let oh = num(idx + 1, idx + 3)? * 60 + num(idx + 4, idx + 6)?;
            let off = oh * 60_000;
            Some(if *sign == b'+' { ms - off } else { ms + off }.max(0) as u64)
        }
        _ => None,
    }
}

#[cfg(unix)]
fn local_parts(ms: u64) -> Option<(i64, u32, u32)> {
    let secs = (ms / 1000) as libc::time_t;
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    let got = unsafe { libc::localtime_r(&secs, tm.as_mut_ptr()) };
    if got.is_null() {
        return None;
    }
    let tm = unsafe { tm.assume_init() };
    let days = ((ms as i64) + tm.tm_gmtoff * 1000).div_euclid(86_400_000);
    Some((days, tm.tm_hour.max(0) as u32, tm.tm_min.max(0) as u32))
}

#[cfg(not(unix))]
fn local_parts(ms: u64) -> Option<(i64, u32, u32)> {
    let days = (ms / 86_400_000) as i64;
    let secs = (ms / 1000) % 86_400;
    Some((days, (secs / 3600) as u32, ((secs % 3600) / 60) as u32))
}

pub fn local_day(ms: u64) -> i64 {
    local_parts(ms).map(|(days, _, _)| days).unwrap_or((ms / 86_400_000) as i64)
}

pub fn local_time_label(ms: u64) -> String {
    let (_, hour, minute) = local_parts(ms).unwrap_or((0, 0, 0));
    let suffix = if hour >= 12 { "PM" } else { "AM" };
    let hour12 = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour12}:{minute:02} {suffix}")
}

impl HttpTeamsRead {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            agent: ureq::Agent::new_with_defaults(),
        }
    }

    pub fn validate_csa_base(base: &str) -> bool {
        let Some(rest) = base.strip_prefix("https://teams.cloud.microsoft/api/csa/") else {
            return false;
        };
        let region = rest.trim_end_matches('/');
        !region.is_empty()
            && region
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    }

    fn get_json(&self, url: &str, token: &str, message_token: Option<&str>) -> Result<Value, String> {
        let mut req = self
            .agent
            .get(url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/json");
        if let Some(t) = message_token {
            req = req.header("x-ms-messageToken", t);
        }
        let mut resp = req
            .call()
            .map_err(|e| match e {
                ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
                other => other.to_string(),
            })?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("Teams HTTP {status}"));
        }
        resp.body_mut()
            .read_json::<Value>()
            .map_err(|e| e.to_string())
    }

    fn parse_chat(&self, v: &Value) -> Option<Chat> {
        let id = s(v, "id")?;
        let mut members: Vec<Person> = v
            .get("members")
            .and_then(|m| m.as_array())
            .map(|arr| arr.iter().map(parse_person).collect())
            .unwrap_or_default();
        let mut seen_ids = HashSet::new();
        members.retain(|p| p.id.is_empty() || seen_ids.insert(p.id.clone()));
        let title = s(v, "title").filter(|t| !t.trim().is_empty()).or_else(|| {
            let mut names: Vec<&str> = members
                .iter()
                .map(|p| p.name.as_str())
                .filter(|n| !n.is_empty())
                .collect();
            let mut seen_names = HashSet::new();
            names.retain(|n| seen_names.insert(*n));
            if names.is_empty() {
                None
            } else {
                Some(names.join(", "))
            }
        });
        let (preview, ts, last_id, last_sender) = match v.get("lastMessage") {
            Some(lm) if lm.get("id").and_then(|i| i.as_str()).is_some_and(|i| !i.is_empty()) => {
                let sender = match lm.get("from") {
                    Some(Value::String(x)) => x.clone(),
                    Some(obj) => s(obj, "mri")
                        .or_else(|| s(obj, "id"))
                        .or_else(|| s(obj, "objectId"))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                (
                    lm.get("content")
                        .and_then(|c| c.as_str())
                        .map(|c| crate::html::one_line(&crate::html::plain_text(c)))
                        .unwrap_or_default(),
                    s(lm, "originalArrivalTime").unwrap_or_default(),
                    s(lm, "id").unwrap_or_default(),
                    sender,
                )
            }
            _ => (String::new(), String::new(), String::new(), String::new()),
        };
        let unread = v.get("isRead").and_then(|b| b.as_bool()) == Some(false);
        let unread_count = ["unreadMessageCount", "unreadCount", "unreadMessagesCount"]
            .iter()
            .filter_map(|key| v.get(*key).and_then(|n| n.as_u64()))
            .next()
            .map(|n| n as u32)
            .unwrap_or(if unread { 1 } else { 0 });
        Some(Chat {
            id,
            title: title.unwrap_or_else(|| "Teams chat".to_string()),
            preview,
            unread: unread || unread_count > 0,
            unread_count,
            ts,
            folder_id: None,
            members,
            muted: v.get("isMuted").and_then(|b| b.as_bool()) == Some(true),
            pinned: v.get("isPinned").and_then(|b| b.as_bool()) == Some(true),
            thread_type: s(v, "threadType").unwrap_or_default(),
            team_name: String::new(),
            last_id,
            last_sender,
            presence: String::new(),
            typing: None,
            read_horizon: String::new(),
        })
    }

    fn parse_message(&self, chat_id: &str, v: &Value) -> Option<Message> {
        let id = s(v, "id")?;
        let html = s(v, "content").unwrap_or_default();
        let sender_id = match v.get("from") {
            Some(Value::String(x)) => x.clone(),
            Some(obj) => s(obj, "mri")
                .or_else(|| s(obj, "id"))
                .or_else(|| s(obj, "objectId"))
                .unwrap_or_default(),
            _ => String::new(),
        };
        let empty = Value::Object(Default::default());
        let props = v.get("properties").unwrap_or(&empty);
        let own_mri = format!("8:orgid:{}", self.session.account_id);
        let mentions = parse_mentions(props);
        let mentions_me = mentions.iter().any(|m| {
            m.mri.eq_ignore_ascii_case(&own_mri) || m.mri.eq_ignore_ascii_case(&self.session.account_id)
        });
        let pinned = match props.get("pinned") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_f64().map(|x| x > 0.0) == Some(true),
            Some(Value::String(text)) => serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|p| p.get("pinnedTime").and_then(|t| t.as_f64()))
                .map(|t| t > 0.0)
                .unwrap_or(false),
            _ => false,
        };
        Some(Message {
            id,
            chat_id: chat_id.to_string(),
            sender_name: s(v, "imDisplayName").unwrap_or_default(),
            sender_id,
            html: html.clone(),
            arrival: s(v, "originalArrivalTime")
                .or_else(|| s(v, "composeTime"))
                .unwrap_or_default(),
            client_message_id: s(v, "clientMessageId").or_else(|| s(v, "clientmessageid")),
            reactions: parse_reactions(props),
            links: crate::html::links(&html),
            mentions_me,
            mentions,
            reply_to: parse_reply(props),
            attachments: parse_attachments(props),
            pinned,
            compose_time: s(v, "composeTime").unwrap_or_default(),
            delivery: String::new(),
            properties: match props.as_object() {
                Some(obj) if !obj.is_empty() => Some(props.to_string()),
                _ => None,
            },
        })
    }
}

impl TeamsRead for HttpTeamsRead {
    fn chats(&self, continuation: Option<&str>) -> Result<(Vec<Chat>, Option<String>), String> {
        if !Self::validate_csa_base(&self.session.csa_base) {
            return Err("Unsafe Teams base URL".to_string());
        }
        let mut url = format!("{}/api/v2/teams/users/me/chats?pageSize=50", self.session.csa_base.trim_end_matches('/'));
        if let Some(c) = continuation {
            url.push_str(&format!("&continuationToken={}", esc(c)));
        }
        let page = self.get_json(&url, &self.session.csa_token, None)?;
        let items = page.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
        let chats = items.iter().filter_map(|v| self.parse_chat(v)).collect();
        Ok((chats, s(&page, "continuationToken")))
    }

    fn folders(&self) -> Result<Vec<Folder>, String> {
        let url = format!(
            "{}/api/v1/teams/users/me/conversationFolders?supportsAdditionalSystemGeneratedFolders=true&supportsSliceItems=true",
            self.session.csa_base.trim_end_matches('/')
        );
        let payload = self.get_json(&url, &self.session.csa_token, None)?;
        let Some(all) = payload.get("conversationFolders").and_then(|f| f.as_array()) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for f in all {
            let ftype = s(f, "folderType").unwrap_or_default();
            if !matches!(ftype.as_str(), "Favorites" | "UserCreated") {
                continue;
            }
            let Some(id) = s(f, "id") else { continue };
            let chat_ids: Vec<String> = f
                .get("conversationFolderItems")
                .and_then(|i| i.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter(|it| {
                            it.get("itemType").and_then(|t| t.as_str()).is_none_or(|t| t == "Conversation")
                        })
                        .filter_map(|it| s(it, "conversationId"))
                        .collect()
                })
                .unwrap_or_default();
            out.push(Folder {
                id,
                name: s(f, "name").unwrap_or_default(),
                chat_ids,
            });
        }
        Ok(out)
    }

    fn messages(
        &self,
        chat_id: &str,
        page_token: Option<&str>,
    ) -> Result<(Vec<Message>, Option<String>), String> {
        let url = format!(
            "{}/api/v1/chats/{}/messages?messagePageSize=50",
            self.session.csa_base.trim_end_matches('/'),
            esc(chat_id)
        );
        let page = self.get_json(&url, &self.session.csa_token, page_token)?;
        let items = page.get("messages").and_then(|m| m.as_array()).cloned().unwrap_or_default();
        let messages = items
            .iter()
            .filter_map(|v| self.parse_message(chat_id, v))
            .collect();
        Ok((messages, s(&page, "messageToken")))
    }

    fn mark_read(&self, chat_id: &str, message: &Message) -> Result<(), String> {
        let arrival = arrival_ms(&message.arrival).ok_or("missing arrival time")?;
        let client = message
            .client_message_id
            .as_deref()
            .and_then(|c| c.split('_').next_back())
            .unwrap_or("0");
        if client.is_empty() || client.len() > 30 || !client.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid message for mark-read".to_string());
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis() as u64;
        let value = format!("{arrival};{now_ms};{client}");
        let url = format!(
            "{}/v1/users/ME/conversations/{}/properties?name=consumptionhorizon",
            self.session.messaging_base.trim_end_matches('/'),
            esc(chat_id)
        );
        let body = serde_json::json!({ "consumptionhorizon": value });
        let resp = self
            .agent
            .put(&url)
            .header("Authorization", format!("Bearer {}", self.session.messaging_token))
            .header("Accept", "application/json")
            .send_json(body)
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("mark-read HTTP {status}"))
        }
    }
}

fn exchange_refresh(
    agent: &ureq::Agent,
    tenant: &str,
    refresh_token: &str,
    client_id: &str,
    scope: &str,
) -> Result<(String, Option<String>, Option<String>), String> {
    let url = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token");
    let body = format!(
        "client_id={}&grant_type=refresh_token&refresh_token={}&scope={}",
        esc(client_id),
        esc(refresh_token),
        esc(scope)
    );
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Origin", "https://teams.cloud.microsoft")
        .send(body)
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("refresh HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = resp.status().as_u16();
    let v: Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("refresh HTTP {status}"));
    }
    let access = s(&v, "access_token").ok_or("refresh response missing token")?;
    let new_refresh = s(&v, "refresh_token");
    let expiry = v
        .get("expires_in")
        .and_then(|x| x.as_f64())
        .map(|secs| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            (now as f64 + secs).to_string()
        });
    Ok((access, new_refresh, expiry))
}

/// Renew the CSA and messaging access tokens from the stored refresh token.
/// Mirrors the original exchange: tenant token endpoint, form grant, scopes
/// for chatsvcagg and ic3. Returns the updated session to persist.
pub fn renew_session(session: &Session) -> Result<Session, String> {
    if session.tenant_id.is_empty() || session.refresh_token.is_empty() {
        return Err("no refresh token to renew with".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let mut out = session.clone();
    let client_id = if session.client_id.is_empty() {
        "5e3ce6c0-2b1f-4285-8d4b-75ee78787346"
    } else {
        session.client_id.as_str()
    };
    let (csa, rt, expiry) =
        exchange_refresh(&agent, &session.tenant_id, &session.refresh_token, client_id, "https://chatsvcagg.teams.microsoft.com/.default")?;
    out.csa_token = csa;
    if expiry.is_some() {
        out.csa_expiry = expiry;
    }
    if let Some(rt) = rt {
        out.refresh_token = rt;
    }
    if !session.messaging_token.is_empty() {
        if let Ok((token, rt2, _)) = exchange_refresh(
            &agent,
            &session.tenant_id,
            &out.refresh_token,
            client_id,
            "https://ic3.teams.office.com/.default",
        ) {
            out.messaging_token = token;
            if let Some(rt2) = rt2 {
                out.refresh_token = rt2;
            }
        }
    }
    if let Ok((token, rt3, exp3)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://outlook.office.com/.default",
    ) {
        out.search_token = token;
        if exp3.is_some() {
            out.search_expiry = exp3;
        }
        if let Some(rt3) = rt3 {
            out.refresh_token = rt3;
        }
    }
    if let Ok((token, rt4, exp4)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://api.spaces.skype.com/.default",
    ) {
        out.directory_token = token;
        if exp4.is_some() {
            out.directory_expiry = exp4;
        }
        if let Some(rt4) = rt4 {
            out.refresh_token = rt4;
        }
    }
    if let Ok((token, rt5, exp5)) = exchange_refresh(
        &agent,
        &session.tenant_id,
        &out.refresh_token,
        client_id,
        "https://graph.microsoft.com/.default",
    ) {
        out.graph_token = token;
        if exp5.is_some() {
            out.graph_expiry = exp5;
        }
        if let Some(rt5) = rt5 {
            out.refresh_token = rt5;
        }
    }
    Ok(out)
}

pub fn now_epoch_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn token_expiring_within(expiry: &Option<String>, within_secs: f64, now_secs: f64) -> bool {
    match expiry {
        None => true,
        Some(s) => s.parse::<f64>().map(|exp| exp <= now_secs + within_secs).unwrap_or(true),
    }
}

pub fn token_stale(expiry: &Option<String>) -> bool {
    token_expiring_within(expiry, 60.0, now_epoch_secs())
}

pub fn proactive_renew_due(session: &Session, now_secs: f64) -> bool {
    !session.refresh_token.is_empty() && token_expiring_within(&session.csa_expiry, 600.0, now_secs)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthTier {
    Live,
    ProactiveRenew,
    SilentWebAuth,
    VisibleSignIn,
}

pub fn auth_tier(session: Option<&Session>, now_secs: f64) -> AuthTier {
    let Some(session) = session.filter(|s| s.is_signed_in()) else {
        return AuthTier::SilentWebAuth;
    };
    if proactive_renew_due(session, now_secs) {
        AuthTier::ProactiveRenew
    } else if token_expiring_within(&session.csa_expiry, 600.0, now_secs) {
        AuthTier::SilentWebAuth
    } else {
        AuthTier::Live
    }
}

#[derive(Clone)]
pub struct SkypeCred {
    pub token: String,
    pub expires: i64,
    pub hosts: Vec<String>,
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split('/').next()?.split(':').next()?.split('?').next()?;
    if host.is_empty() || host.contains('@') {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn skype_credential(directory_token: &str) -> Result<SkypeCred, String> {
    if directory_token.is_empty() {
        return Err("no directory token".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let mut resp = agent
        .post("https://teams.microsoft.com/api/authsvc/v1.0/authz")
        .header("Authorization", format!("Bearer {directory_token}"))
        .send_empty()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("authsvc HTTP {code}"),
            other => other.to_string(),
        })?;
    let v: Value = resp.body_mut().read_json().map_err(|e| e.to_string())?;
    let token = s(&v, "skypeToken")
        .or_else(|| v.get("tokens").and_then(|t| s(t, "skypeToken")))
        .ok_or("authsvc response missing skype token")?;
    let expires_in = v
        .get("expiresIn")
        .and_then(|n| n.as_f64())
        .or_else(|| v.get("tokens").and_then(|t| t.get("expiresIn")).and_then(|n| n.as_f64()))
        .unwrap_or(3600.0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut hosts = Vec::new();
    if let Some(gtms) = v.get("regionGtms") {
        for key in ["ams", "amsV2"] {
            if let Some(host) = gtms.get(key).and_then(|u| u.as_str()).and_then(host_of) {
                if host.ends_with(".asm.skype.com") && !hosts.contains(&host) {
                    hosts.push(host);
                }
            }
        }
    }
    if hosts.is_empty() {
        hosts.push("us-api.asm.skype.com".to_string());
    }
    Ok(SkypeCred {
        token,
        expires: now + expires_in as i64,
        hosts,
    })
}

pub fn fullsize_image_url(url: &str) -> String {
    let (path, suffix) = match url.find('?') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    match path.rfind("/views/") {
        Some(i) => {
            let view = if path.ends_with("_anim") {
                "imgpsh_fullsize_anim"
            } else {
                "imgpsh_fullsize"
            };
            format!("{}{}{}", &path[..i + 7], view, suffix)
        }
        None => url.to_string(),
    }
}

fn media_is_plain_cdn(host: &str) -> bool {
    host.ends_with(".teams.cdn.office.net") || host.ends_with(".giphy.com")
}

/// How a media URL is fetched: with the signed-in person's Skype token (Teams' own image hosts,
/// including the regional AsyncGW ones), or as a plain public CDN read (Giphy, Teams' public
/// static host).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAccess {
    Skype,
    Public,
}

/// What `url` needs before it can be read, from its host alone. A host outside the two families
/// is refused, so a lookalike (`asyncgw.teams.microsoft.com.evil.example`) never gets a token or
/// a read.
pub fn media_access(url: &str) -> Result<MediaAccess, String> {
    let target = fullsize_image_url(url);
    let host = host_of(&target).ok_or("unsafe media URL")?;
    if media_is_plain_cdn(&host) || crate::emoji::fluent_asset(&target) {
        return Ok(MediaAccess::Public);
    }
    if host.ends_with(".asm.skype.com") || host == "asyncgw.teams.microsoft.com" || host.ends_with(".asyncgw.teams.microsoft.com") {
        return Ok(MediaAccess::Skype);
    }
    Err("media host not allowed".to_string())
}

/// Fetches `url` through `get`, which takes the URL and the `Authorization` header to send (`None`
/// for a public read), so a proof can stand a mock transport in for the network. The host decides
/// the header: a public GIF is read with no credential and needs none, and a Teams image host
/// requires the Skype token.
pub fn fetch_image_with(url: &str, cred: Option<&SkypeCred>, get: impl Fn(&str, Option<&str>) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let target = fullsize_image_url(url);
    match media_access(&target)? {
        MediaAccess::Public => get(&target, None),
        MediaAccess::Skype => {
            let cred = cred.ok_or("no media credential")?;
            get(&target, Some(&format!("skype_token {}", cred.token)))
        }
    }
}

pub fn fetch_image(url: &str, cred: Option<&SkypeCred>) -> Result<Vec<u8>, String> {
    fetch_image_with(url, cred, |target, authorization| {
        let agent = ureq::Agent::new_with_defaults();
        let mut req = agent.get(target).header("Accept", "image/*");
        if let Some(authorization) = authorization {
            req = req.header("Authorization", authorization);
        }
        let mut resp = req.call().map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("media HTTP {code}"),
            other => other.to_string(),
        })?;
        resp.body_mut()
            .with_config()
            .limit(8_000_000)
            .read_to_vec()
            .map_err(|e| e.to_string())
    })
}

pub fn shared_items(session: &Session, chat_id: &str) -> Result<Vec<SharedItem>, String> {
    if session.search_token.is_empty() {
        return Err("no search token".to_string());
    }
    let anchor = format!("OID:{}@{}", session.account_id, session.tenant_id);
    let url = format!(
        "https://substrate.office.com/AllFiles/api/users('{anchor}')/AllShared?ThreadId={}&ItemTypes=File&ItemTypes=Link&PageSize=50",
        esc(chat_id)
    );
    let agent = ureq::Agent::new_with_defaults();
    let mut resp = agent
        .get(&url)
        .header("Authorization", format!("Bearer {}", session.search_token))
        .header("Accept", "application/json")
        .header("X-AnchorMailbox", &anchor)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("shared HTTP {code}"),
            other => other.to_string(),
        })?;
    let v: Value = resp
        .body_mut()
        .with_config()
        .limit(5_000_000)
        .read_json()
        .map_err(|e| e.to_string())?;
    let safe_url = |text: Option<&str>| -> String {
        match text {
            Some(t) if t.starts_with("https://") && t.len() <= 8192 => t.to_string(),
            _ => String::new(),
        }
    };
    let mut out = Vec::new();
    if let Some(items) = v.get("Items").and_then(|i| i.as_array()) {
        for item in items {
            let shared_by = s(item, "SharedByDisplayName").unwrap_or_default();
            let shared_date = s(item, "SharedDateTime").unwrap_or_default();
            if let Some(file) = item.get("FileData") {
                let title = s(file, "FileName").unwrap_or_default();
                if title.is_empty() {
                    continue;
                }
                let url = {
                    let u = safe_url(s(file, "WebUrl").as_deref());
                    if u.is_empty() { safe_url(s(file, "FileUrl").as_deref()) } else { u }
                };
                out.push(SharedItem {
                    kind: "file".to_string(),
                    title,
                    url,
                    shared_by,
                    shared_date,
                });
            } else if let Some(link) = item.get("WeblinkData") {
                let url = safe_url(s(link, "WebUrl").as_deref());
                if url.is_empty() {
                    continue;
                }
                let title = s(link, "Title")
                    .filter(|t| !t.is_empty())
                    .or_else(|| host_of(&url))
                    .unwrap_or_else(|| "Link".to_string());
                out.push(SharedItem {
                    kind: "link".to_string(),
                    title,
                    url,
                    shared_by,
                    shared_date,
                });
            }
        }
    }
    Ok(out)
}

fn validated_directory_base(base: &str) -> Option<String> {
    let rest = base.strip_prefix("https://teams.cloud.microsoft/api/mt/")?;
    let region = rest.trim_end_matches('/');
    if region.is_empty()
        || !region
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    Some(format!("https://teams.cloud.microsoft/api/mt/{region}"))
}

pub fn directory_base(session: &Session) -> Option<String> {
    if let Some(base) = validated_directory_base(&session.directory_base) {
        return Some(base);
    }
    for source in [&session.csa_base, &session.messaging_base] {
        for prefix in [
            "https://teams.cloud.microsoft/api/csa/",
            "https://teams.cloud.microsoft/api/chatsvc/",
        ] {
            if let Some(rest) = source.strip_prefix(prefix) {
                let region: String = rest
                    .trim_end_matches('/')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if let Some(base) =
                    validated_directory_base(&format!("https://teams.cloud.microsoft/api/mt/{region}"))
                {
                    return Some(base);
                }
            }
        }
    }
    None
}

pub fn oid_of(person_id: &str) -> Option<String> {
    let raw = person_id
        .strip_prefix("8:orgid:")
        .unwrap_or(person_id)
        .trim()
        .to_lowercase();
    let bytes = raw.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (i, b) in bytes.iter().enumerate() {
        let ok = if matches!(i, 8 | 13 | 18 | 23) {
            *b == b'-'
        } else {
            b.is_ascii_hexdigit()
        };
        if !ok {
            return None;
        }
    }
    Some(raw)
}

fn fetch_directory_image(session: &Session, url: &str) -> Result<Vec<u8>, String> {
    if session.directory_token.is_empty() {
        return Err("no directory token".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let mut resp = agent
        .get(url)
        .header("Authorization", format!("Bearer {}", session.directory_token))
        .header("Accept", "image/*")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(code) => format!("photo HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("photo HTTP {status}"));
    }
    resp.body_mut()
        .with_config()
        .limit(1_000_000)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

pub fn fetch_profile_photo(session: &Session, oid: &str) -> Result<Vec<u8>, String> {
    let Some(oid) = oid_of(oid) else {
        return Err("not a person id".to_string());
    };
    let base = directory_base(session).ok_or("no directory address")?;
    let url = format!(
        "{base}/beta/users/{}/profilepicturev2/8:orgid:{oid}",
        esc(&session.account_id)
    );
    fetch_directory_image(session, &url)
}

pub fn merged_users_json(members: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = members.iter().collect();
    sorted.sort_by(|a, b| a.1.cmp(&b.1));
    let users: Vec<Value> = sorted
        .iter()
        .take(3)
        .map(|(oid, name)| {
            serde_json::json!({
                "userId": format!("8:orgid:{oid}"),
                "displayName": name.chars().take(200).collect::<String>(),
            })
        })
        .collect();
    Value::Array(users).to_string()
}

pub fn fetch_group_photo(session: &Session, users_json: &str) -> Result<Vec<u8>, String> {
    let base = directory_base(session).ok_or("no directory address")?;
    let url = format!(
        "{base}/beta/users/{}/mergedProfilePicturev2?usersInfo={}&size=48",
        esc(&session.account_id),
        esc(users_json)
    );
    fetch_directory_image(session, &url)
}

pub fn teams_channels(session: &Session) -> Result<Vec<TeamSection>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    let agent = ureq::Agent::new_with_defaults();
    let get = |url: &str| -> Result<Value, String> {
        let mut resp = agent
            .get(url)
            .header("Authorization", format!("Bearer {}", session.graph_token))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| match e {
                ureq::Error::StatusCode(code) => format!("teams HTTP {code}"),
                other => other.to_string(),
            })?;
        resp.body_mut()
            .with_config()
            .limit(2_000_000)
            .read_json()
            .map_err(|e| e.to_string())
    };
    let mut teams: Vec<(String, String)> = Vec::new();
    let mut next: Option<String> = Some("https://graph.microsoft.com/beta/me/joinedTeams".to_string());
    for _ in 0..5 {
        let Some(url) = next.take() else { break };
        let page = get(&url)?;
        if let Some(items) = page.get("value").and_then(|v| v.as_array()) {
            for t in items {
                if let (Some(id), Some(name)) = (s(t, "id"), s(t, "displayName")) {
                    teams.push((id, name));
                }
            }
        }
        next = s(&page, "@odata.nextLink");
    }
    let mut out = Vec::new();
    for (team_id, team_name) in teams {
        let page = get(&format!(
            "https://graph.microsoft.com/beta/teams/{}/channels",
            esc(&team_id)
        ))?;
        let mut channels = Vec::new();
        if let Some(items) = page.get("value").and_then(|v| v.as_array()) {
            for c in items {
                if let (Some(id), Some(name)) = (s(c, "id"), s(c, "displayName")) {
                    channels.push(ChannelRef { id, name });
                }
            }
        }
        out.push(TeamSection {
            name: team_name,
            channels,
        });
    }
    Ok(out)
}

fn search_correlation() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mixed = nanos ^ (pid.wrapping_mul(0x9e3779b97f4a7c15));
    format!("{mixed:032x}")
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReplyQuote {
    pub message_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub arrival_ms: i64,
    pub preview: String,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn iso_now() -> String {
    let total = now_ms().div_euclid(1000);
    let days = total.div_euclid(86_400);
    let rem = total.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

static CLIENT_ID_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn new_client_message_id() -> String {
    let sequence = CLIENT_ID_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut state = (now_ms() as u64)
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_add((std::process::id() as u64).wrapping_mul(0x2545f4914f6cdd1d))
        .wrapping_add(sequence.wrapping_mul(0xd6e8feb86659fd93));
    let mut out = String::with_capacity(19);
    for i in 0..19 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut digit = (state % 10) as u64;
        if i == 0 && digit == 0 {
            digit = 1;
        }
        out.push(char::from_digit(digit as u32, 10).unwrap_or('0'));
    }
    out
}

fn messaging_perform(
    session: &Session,
    chat_id: &str,
    suffix: &str,
    method: &str,
    query: Option<&str>,
    body: Option<Value>,
) -> Result<(String, Option<String>), String> {
    if session.messaging_token.is_empty() {
        return Err("no messaging token".to_string());
    }
    let mut url = format!(
        "{}/v1/users/ME/conversations/{}{}",
        session.messaging_base.trim_end_matches('/'),
        esc(chat_id),
        suffix
    );
    if let Some(q) = query {
        url.push('?');
        url.push_str(q);
    }
    let agent = ureq::Agent::new_with_defaults();
    let corr = search_correlation();
    fn hdrs<T>(req: ureq::RequestBuilder<T>, token: &str, corr: &str) -> ureq::RequestBuilder<T> {
        req.header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/json")
            .header("x-ms-request-priority", "10")
            .header("x-ms-client-request-id", corr)
    }
    let token = &session.messaging_token;
    let mut resp = match (method, body) {
        ("POST", Some(b)) => hdrs(agent.post(&url), token, &corr)
            .header("Content-Type", "application/json")
            .send_json(b),
        ("PUT", Some(b)) => hdrs(agent.put(&url), token, &corr)
            .header("Content-Type", "application/json")
            .send_json(b),
        ("DELETE", _) => hdrs(agent.delete(&url), token, &corr).call(),
        ("POST", None) => hdrs(agent.post(&url), token, &corr).send_empty(),
        ("PUT", None) => hdrs(agent.put(&url), token, &corr).send_empty(),
        _ => hdrs(agent.get(&url), token, &corr).call(),
    }
    .map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("write HTTP {code}"),
        other => other.to_string(),
    })?;
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(|x| x.to_string());
    let text = resp
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok((text, location))
}

fn emoji_paragraphs(text: &str) -> Option<String> {
    if text.is_ascii() { return None; }
    let mut found = false;
    let html = crate::emoji::map_prose(&escape_html(text), |key, glyph| {
        if crate::emoji::artwork(key).is_some_and(|url| url.starts_with(crate::emoji::FLUENT)) {
            return glyph.to_owned();
        }
        found = true;
        let url = crate::emoji::cdn_url(key);
        format!(r#"<img itemscope="" itemtype="http://schema.skype.com/Emoji" itemid="{key}" src="{url}" alt="{glyph}">"#)
    });
    found.then(|| html.split('\n').map(|line| format!("<p>{line}</p>")).collect())
}

fn apply_mentions_html(html: &str, mentions: &[Mention]) -> String {
    let mut out = html.to_string();
    for (idx, mention) in mentions.iter().enumerate() {
        if mention.name.is_empty() {
            continue;
        }
        let needle = format!("@{}", escape_html(&mention.name));
        let replacement = format!(r#"<at id="{idx}">{}</at>"#, escape_html(&mention.name));
        out = out.replace(&needle, &replacement);
    }
    out
}

pub fn send_message(
    session: &Session,
    chat_id: &str,
    text: &str,
    reply: Option<&ReplyQuote>,
    mentions: &[Mention],
) -> Result<String, String> {
    send_message_with_client_id(session, chat_id, text, reply, mentions, &new_client_message_id())
}

pub fn send_message_with_client_id(
    session: &Session,
    chat_id: &str,
    text: &str,
    reply: Option<&ReplyQuote>,
    mentions: &[Mention],
    client_id: &str,
) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("empty message".to_string());
    }
    let timestamp = iso_now();
    let sender = format!("8:orgid:{}", session.account_id);
    let mentions_json: Vec<Value> = mentions
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.name.is_empty())
        .map(|(idx, m)| {
            serde_json::json!({
                "id": idx,
                "mri": m.mri,
                "name": m.name,
                "mentionText": m.name,
                "mentioned": {
                    "user": {
                        "displayName": m.name,
                        "id": m.mri,
                        "userIdentityType": "aadUser"
                    }
                }
            })
        })
        .collect();
    let mentions_prop = Value::Array(mentions_json.clone()).to_string();
    let mut properties = serde_json::json!({
        "importance": "", "links": "[]", "mentions": mentions_prop, "onbehalfof": Value::Null, "files": "[]", "formatVariant": "TEAMS"
    });
    let has_mentions = !mentions_json.is_empty();
    let html_paragraphs = || -> String {
        let base = emoji_paragraphs(text).unwrap_or_else(|| {
            text.split('\n')
                .map(|line| format!("<p>{}</p>", escape_html(line)))
                .collect()
        });
        if has_mentions { apply_mentions_html(&base, mentions) } else { base }
    };
    let (content, messagetype) = match reply {
        Some(r) => {
            let quote = serde_json::json!([{"messageId": r.message_id, "sender": r.sender_id, "time": r.arrival_ms}]);
            if let Some(obj) = properties.as_object_mut() {
                obj.insert("qtdMsgs".to_string(), Value::String(quote.to_string()));
            }
            let paragraphs = html_paragraphs();
            let block = format!(
                "<blockquote itemscope=\"\" itemtype=\"http://schema.skype.com/Reply\" itemid=\"{}\"><strong itemprop=\"mri\" itemid=\"{}\">{}</strong><span itemprop=\"time\" itemid=\"{}\"></span><p itemprop=\"preview\">{}</p></blockquote>",
                r.message_id,
                escape_html(&r.sender_id),
                escape_html(&r.sender_name),
                r.arrival_ms,
                escape_html(&r.preview)
            );
            (format!("{block}{paragraphs}"), "RichText/Html")
        }
        None if has_mentions => {
            let html = html_paragraphs();
            if html.len() <= 28_000 { (html, "RichText/Html") } else { (text.to_string(), "Text") }
        }
        None => match emoji_paragraphs(text) {
            Some(html) if html.len() <= 28_000 => (html, "RichText/Html"),
            _ => (text.to_string(), "Text"),
        },
    };
    if content.len() > 28_000 {
        return Err("message too large".to_string());
    }
    let body = serde_json::json!({
        "id": "-1", "type": "Message", "conversationid": chat_id,
        "conversationLink": format!("blah/{chat_id}"), "from": sender, "fromUserId": sender,
        "composetime": timestamp, "originalarrivaltime": timestamp,
        "content": content, "messagetype": messagetype, "contenttype": "Text",
        "imdisplayname": session.display_name, "clientmessageid": if client_id.is_empty() { new_client_message_id() } else { client_id.to_string() },
        "callId": "", "state": 0, "version": "0", "amsreferences": [], "properties": properties
    });
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let reply_json = reply.map(|r| {
            serde_json::json!({
                "messageId": r.message_id,
                "senderId": r.sender_id,
                "senderName": r.sender_name,
                "arrivalMs": r.arrival_ms,
                "preview": r.preview
            })
        });
        let line = serde_json::json!({"chat": chat_id, "text": text, "messageType": messagetype, "content": content, "replyTo": reply_json, "mentions": mentions_json, "clientmessageid": body["clientmessageid"]});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return Ok("1".to_string());
    }
    let (_text, location) = messaging_perform(session, chat_id, "/messages", "POST", None, Some(body))?;
    let id = location
        .as_deref()
        .and_then(|loc| loc.rsplit('/').next())
        .unwrap_or("");
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("send outcome unknown".to_string());
    }
    Ok(id.to_string())
}

pub fn set_reaction(session: &Session, chat_id: &str, message_id: &str, key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 128 || key.bytes().any(|b| b < 0x20) {
        return Err("invalid reaction".to_string());
    }
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = serde_json::json!({"type": "reaction", "action": "add", "chat": chat_id, "messageId": message_id, "key": key});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return Ok(());
    }
    let body = serde_json::json!({"emotions": {"key": key, "value": now_ms()}});
    messaging_perform(
        session,
        chat_id,
        &format!("/messages/{}/properties", esc(message_id)),
        "PUT",
        Some("name=emotions&replace=true"),
        Some(body),
    )?;
    Ok(())
}

pub fn remove_reaction(session: &Session, chat_id: &str, message_id: &str, key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 128 || key.bytes().any(|b| b < 0x20) {
        return Err("invalid reaction".to_string());
    }
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = serde_json::json!({"type": "reaction", "action": "remove", "chat": chat_id, "messageId": message_id, "key": key});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return Ok(());
    }
    messaging_perform(
        session,
        chat_id,
        &format!("/messages/{}/properties", esc(message_id)),
        "DELETE",
        Some(&format!("name=emotions&key={}", esc(key))),
        None,
    )?;
    Ok(())
}

pub fn edit_message(session: &Session, chat_id: &str, message: &Message, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("empty message".to_string());
    }
    let mut properties = message
        .properties
        .as_deref()
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    properties.insert("edittime".to_string(), Value::from(now_ms()));
    properties.insert("formatVariant".to_string(), Value::String("TEAMS".to_string()));
    let sender = format!("8:orgid:{}", session.account_id);
    let compose = if message.compose_time.is_empty() {
        message.arrival.clone()
    } else {
        message.compose_time.clone()
    };
    let body = serde_json::json!({
        "id": message.id, "type": "Message", "conversationid": chat_id,
        "conversationLink": format!("blah/{chat_id}"), "from": sender, "fromUserId": sender,
        "composetime": compose, "originalarrivaltime": message.arrival,
        "content": text, "messagetype": "Text", "contenttype": "Text",
        "imdisplayname": message.sender_name, "clientmessageid": message.client_message_id.clone().unwrap_or_else(|| message.id.clone()),
        "callId": "", "state": 0, "version": iso_now(), "amsreferences": [], "properties": Value::Object(properties)
    });
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = serde_json::json!({"type": "edit", "chat": chat_id, "messageId": message.id, "text": text});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return Ok(());
    }
    messaging_perform(
        session,
        chat_id,
        &format!("/messages/{}", esc(&message.id)),
        "PUT",
        None,
        Some(body),
    )?;
    Ok(())
}

pub fn delete_message(session: &Session, chat_id: &str, message_id: &str) -> Result<(), String> {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = serde_json::json!({"type": "delete", "chat": chat_id, "messageId": message_id});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return Ok(());
    }
    messaging_perform(
        session,
        chat_id,
        &format!("/messages/{}", esc(message_id)),
        "DELETE",
        Some("behavior=softDelete"),
        None,
    )?;
    Ok(())
}

pub fn set_pinned(_session: &Session, chat_id: &str, message_id: &str, pinned: bool) -> Result<(), String> {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let kind = if pinned { "pin" } else { "unpin" };
        let line = serde_json::json!({"type": kind, "chat": chat_id, "messageId": message_id});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
    Ok(())
}

pub fn set_chat_pinned(chat_id: &str, pinned: bool) -> Result<(), String> {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let kind = if pinned { "pin_chat" } else { "unpin_chat" };
        let line = serde_json::json!({"type": kind, "chat": chat_id});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
    Ok(())
}

pub fn set_chat_muted(chat_id: &str, muted: bool) -> Result<(), String> {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let kind = if muted { "mute_chat" } else { "unmute_chat" };
        let line = serde_json::json!({"type": kind, "chat": chat_id});
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in(expiry: Option<f64>, refresh: &str) -> Session {
        Session {
            csa_base: "https://teams.cloud.microsoft/api/csa/emea".to_string(),
            csa_token: "token".to_string(),
            csa_expiry: expiry.map(|v| v.to_string()),
            refresh_token: refresh.to_string(),
            ..Session::default()
        }
    }

    #[test]
    fn expiry_within_window() {
        let now = 1_000_000.0;
        assert!(token_expiring_within(&None, 600.0, now));
        assert!(token_expiring_within(&Some("garbage".to_string()), 600.0, now));
        assert!(token_expiring_within(&Some((now + 599.0).to_string()), 600.0, now));
        assert!(token_expiring_within(&Some((now + 600.0).to_string()), 600.0, now));
        assert!(!token_expiring_within(&Some((now + 601.0).to_string()), 600.0, now));
        assert!(!token_expiring_within(&Some((now + 3600.0).to_string()), 600.0, now));
    }

    #[test]
    fn proactive_due_needs_refresh_token() {
        let now = 1_000_000.0;
        assert!(proactive_renew_due(&signed_in(Some(now + 60.0), "refresh"), now));
        assert!(!proactive_renew_due(&signed_in(Some(now + 3600.0), "refresh"), now));
        assert!(!proactive_renew_due(&signed_in(Some(now + 60.0), ""), now));
        assert!(proactive_renew_due(&signed_in(None, "refresh"), now));
    }

    #[test]
    fn media_host_classes() {
        let cred = SkypeCred { token: "t".to_string(), expires: 0, hosts: vec!["eu-api.asm.skype.com".to_string()] };
        assert_eq!(media_access("https://eu-api.asm.skype.com/v1/objects/1/views/imgpsh_fullsize").unwrap(), MediaAccess::Skype);
        assert_eq!(media_access("https://us-api.asm.skype.com/v1/objects/1/views/imgpsh_fullsize").unwrap(), MediaAccess::Skype);
        assert_eq!(media_access("https://us-prod.asyncgw.teams.microsoft.com/v1/objects/1/views/imgpsh_fullsize").unwrap(), MediaAccess::Skype);
        assert_eq!(media_access("https://asyncgw.teams.microsoft.com/v1/objects/1/views/imgpsh_fullsize").unwrap(), MediaAccess::Skype);
        assert!(media_access("https://asyncgw.teams.microsoft.com.evil.example.com/a.png").is_err());
        assert_eq!(media_access("https://statics.teams.cdn.office.net/a.png").unwrap(), MediaAccess::Public);
        assert!(media_access("https://evil.example.com/a.png").is_err());
        assert!(media_access("https://asm.skype.com.evil.example.com/a.png").is_err());
        assert!(media_is_plain_cdn("statics.teams.cdn.office.net"));
        assert!(media_is_plain_cdn("media2.giphy.com"));
        assert!(!media_is_plain_cdn("giphy.com.evil.example.com"));
        assert!(!media_is_plain_cdn("teams.cdn.office.net.evil.example.com"));
        assert!(!media_is_plain_cdn("asyncgw.teams.microsoft.com"));

        let public = fetch_image_with("https://media2.giphy.com/media/abc/giphy.gif", None, |url, authorization| {
            assert!(authorization.is_none());
            assert!(url.ends_with("/media/abc/giphy.gif"));
            Ok(b"gif".to_vec())
        });
        assert_eq!(public.unwrap(), b"gif");

        let protected = fetch_image_with("https://us-prod.asyncgw.teams.microsoft.com/v1/objects/1/views/imgpsh_fullsize", Some(&cred), |url, authorization| {
            assert!(url.ends_with("/views/imgpsh_fullsize"));
            assert_eq!(authorization, Some("skype_token t"));
            Ok(b"png".to_vec())
        });
        assert_eq!(protected.unwrap(), b"png");

        assert_eq!(fetch_image_with("https://us-prod.asyncgw.teams.microsoft.com/a.png", None, |_, _| Ok(Vec::new())).unwrap_err(), "no media credential");
        assert_eq!(fetch_image_with("https://evil.example.com/a.png", None, |_, _| Ok(Vec::new())).unwrap_err(), "media host not allowed");
    }

    #[test]
    fn tier_transitions() {
        let now = 1_000_000.0;
        assert_eq!(auth_tier(None, now), AuthTier::SilentWebAuth);
        assert_eq!(auth_tier(Some(&Session::default()), now), AuthTier::SilentWebAuth);
        assert_eq!(auth_tier(Some(&signed_in(Some(now + 3600.0), "refresh")), now), AuthTier::Live);
        assert_eq!(auth_tier(Some(&signed_in(Some(now + 300.0), "refresh")), now), AuthTier::ProactiveRenew);
        assert_eq!(auth_tier(Some(&signed_in(Some(now - 10.0), "refresh")), now), AuthTier::ProactiveRenew);
        assert_eq!(auth_tier(Some(&signed_in(Some(now + 300.0), "")), now), AuthTier::SilentWebAuth);
        assert_eq!(auth_tier(Some(&signed_in(None, "")), now), AuthTier::SilentWebAuth);
    }
}
