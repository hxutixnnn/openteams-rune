//! Teams read client boundary. All wire parsing lives here; views only see
//! domain types. Endpoints, headers, and field names mirror the original
//! Swift client measured in its TeamsCore models and services. Live field
//! behaviour is unverified until a real sign-in pass on this Mac.

use std::collections::HashSet;
use serde_json::Value;

use crate::domain::{Attachment, ChannelRef, Chat, Folder, Importance, Mention, Message, Person, Reaction, ReplyRef, Session, SharedItem, TeamSection};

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

    pub fn parse_chat(&self, v: &Value) -> Option<Chat> {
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
                    if deleted(&lm["properties"]) {
                        "This message has been deleted".to_string()
                    } else {
                        let content = lm["content"].as_str().unwrap_or_default();
                        group::activity(lm["messageType"].as_str().unwrap_or_default(), content, &members, &self.session.account_id)
                            .unwrap_or_else(|| crate::html::one_line(&crate::html::plain_text(content)))
                    },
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
            importance: importance::latest(v),
            unread_importance: importance::unread_mark(v),
            last_urgent_acknowledged: importance::acknowledged(&v["lastMessage"]["properties"], &self.session.account_id),
            ..Default::default()
        })
    }

    pub fn parse_message(&self, chat_id: &str, v: &Value) -> Option<Message> {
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
            parent_message_id: s(v, "parentMessageId"),
            message_type: s(v, "messageType").or_else(|| s(v, "messagetype")),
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
            version: s(v, "version").unwrap_or_default(),
            translation: None,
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
                folder_type: ftype, is_deleted: f.get("isDeleted").and_then(Value::as_bool).unwrap_or(false),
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
        let items = page.get("messages").and_then(|m| m.as_array()).ok_or("Teams response missing messages")?;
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

pub fn deleted(properties: &Value) -> bool {
    match properties.get("deletetime").or_else(|| properties.get("deleteTime")) {
        Some(Value::String(time)) => !time.is_empty() && time != "0",
        Some(Value::Number(time)) => time.as_u64().is_some_and(|t| t != 0),
        _ => false,
    }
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
    iso_time(now_ms().div_euclid(1000))
}

fn iso_time(total: i64) -> String {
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

static SYNTHETIC_OUTBOUND_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn record_notification(path: &std::ffi::OsStr, chat: &str, id: &str, title: &str, body: &str, sound: bool) {
    write_synthetic_outbound(path, &serde_json::json!({"type":"notification","chat":chat,"messageId":id,"title":title,"body":body,"sound":sound}));
}
pub fn record_dock_badge(path: &std::ffi::OsStr, count: usize) {
    write_synthetic_outbound(path, &serde_json::json!({"type":"dock_badge","count":count}));
}

pub(crate) fn write_synthetic_outbound(path: &std::ffi::OsStr, line: &Value) {
    use std::io::Write as _;
    let _guard = SYNTHETIC_OUTBOUND_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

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
        ("DELETE", Some(b)) => hdrs(agent.delete(&url).force_send_body(), token, &corr)
            .header("Content-Type", "application/json")
            .send_json(b),
        ("DELETE", None) => hdrs(agent.delete(&url), token, &corr).call(),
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
        out = out.split_inclusive('>').map(|part| {
            let (body, tag) = part.split_at(part.find('<').unwrap_or(part.len()));
            body.replace(&needle, &replacement) + tag
        }).collect();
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
    send_message_with_client_id(session, chat_id, text, reply, mentions, &new_client_message_id(), &[], None, None, Importance::Standard)
}

pub fn send_message_with_client_id(
    session: &Session,
    chat_id: &str,
    text: &str,
    reply: Option<&ReplyQuote>,
    mentions: &[Mention],
    client_id: &str,
    uploads: &[Uploaded],
    formatted: Option<&str>,
    preview: Option<&preview::Preview>,
    importance: Importance,
) -> Result<String, String> {
    let body = prepare_message(session, chat_id, text, reply, mentions, client_id, uploads, formatted, preview, importance)?;
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let reply_json = reply.map(|r| serde_json::json!({
            "messageId": r.message_id, "senderId": r.sender_id, "senderName": r.sender_name,
            "arrivalMs": r.arrival_ms, "preview": r.preview
        }));
        let mentions_json = props_json(&body["properties"]["mentions"]).unwrap_or_default();
        let mut line = serde_json::json!({"chat": chat_id, "text": text, "messageType": body["messagetype"], "content": body["content"], "replyTo": reply_json, "mentions": mentions_json, "clientmessageid": body["clientmessageid"]});
        if std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_ENVELOPE").is_some() { line["body"] = body.clone(); }
        if preview.is_some() { line["links"] = body["properties"]["links"].clone(); }
        if !uploads.is_empty() {
            line["amsreferences"] = body["amsreferences"].clone();
            line["files"] = body["properties"]["files"].clone();
        }
        write_synthetic_outbound(&path, &line);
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

fn prepare_message(
    session: &Session, chat_id: &str, text: &str, reply: Option<&ReplyQuote>, mentions: &[Mention],
    client_id: &str, uploads: &[Uploaded], formatted: Option<&str>, preview: Option<&preview::Preview>,
    importance: Importance,
) -> Result<Value, String> {
    if text.trim().is_empty() && uploads.is_empty() && formatted.is_none_or(|html| html.trim().is_empty()) {
        return Err("empty message".to_string());
    }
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
    let has_mentions = !mentions_json.is_empty();
    let mentions_prop = Value::Array(mentions_json).to_string();
    let mut properties = serde_json::json!({
        "importance": importance, "links": preview::links(preview), "mentions": mentions_prop, "onbehalfof": Value::Null, "files": "[]", "formatVariant": "TEAMS"
    });
    let html_paragraphs = || -> String {
        if text.is_empty() {
            return formatted.map(str::to_owned).unwrap_or_default();
        }
        let base = formatted.map(str::to_owned).or_else(|| emoji_paragraphs(text)).unwrap_or_else(|| {
            text.split('\n')
                .map(|line| format!("<p>{}</p>", escape_html(line)))
                .collect()
        });
        if has_mentions { apply_mentions_html(&base, mentions) } else { base }
    };
    let (mut content, messagetype) = match reply {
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
        None if formatted.is_some() || !uploads.is_empty() => (html_paragraphs(), "RichText/Html"),
        None if has_mentions => {
            let html = html_paragraphs();
            if html.len() <= 28_000 { (html, "RichText/Html") } else { (text.to_string(), "Text") }
        }
        None => match emoji_paragraphs(text) {
            Some(html) if html.len() <= 28_000 => (html, "RichText/Html"),
            _ => (text.to_string(), "Text"),
        },
    };
    let ams = append_uploads(&mut content, uploads);
    properties["files"] = Value::String(file_cards(uploads).to_string());
    if content.len() > 28_000 {
        return Err("message too large".to_string());
    }
    Ok(message_envelope(session, chat_id, client_id, &content, messagetype, &ams, properties))
}

fn message_envelope(session: &Session, chat_id: &str, client_id: &str, content: &str, kind: &str, ams: &[&str], properties: Value) -> Value {
    let timestamp = iso_now();
    let sender = format!("8:orgid:{}", session.account_id);
    serde_json::json!({
        "id": "-1", "type": "Message", "conversationid": chat_id,
        "conversationLink": format!("blah/{chat_id}"), "from": sender, "fromUserId": sender,
        "composetime": timestamp, "originalarrivaltime": timestamp,
        "content": content, "messagetype": kind, "contenttype": "Text",
        "imdisplayname": session.display_name, "clientmessageid": if client_id.is_empty() { new_client_message_id() } else { client_id.to_string() },
        "callId": "", "state": 0, "version": "0", "amsreferences": ams, "properties": properties
    })
}

pub fn set_reaction(session: &Session, chat_id: &str, message_id: &str, key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 128 || key.bytes().any(|b| b < 0x20) {
        return Err("invalid reaction".to_string());
    }
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = serde_json::json!({"type": "reaction", "action": "add", "chat": chat_id, "messageId": message_id, "key": key});
        write_synthetic_outbound(&path, &line);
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
        write_synthetic_outbound(&path, &line);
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

pub fn edit_message(session: &Session, chat_id: &str, message: &Message, text: &str, formatted: Option<&str>, preview: Option<&preview::Preview>) -> Result<(), String> {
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
    preview::update_links(&mut properties, preview);
    let sender = format!("8:orgid:{}", session.account_id);
    let compose = if message.compose_time.is_empty() {
        message.arrival.clone()
    } else {
        message.compose_time.clone()
    };
    let kind = if formatted.is_some() { "RichText/Html" } else { "Text" };
    let content = formatted.unwrap_or(text);
    let body = serde_json::json!({
        "id": message.id, "type": "Message", "conversationid": chat_id,
        "conversationLink": format!("blah/{chat_id}"), "from": sender, "fromUserId": sender,
        "composetime": compose, "originalarrivaltime": message.arrival,
        "content": content, "messagetype": kind, "contenttype": "Text",
        "imdisplayname": message.sender_name, "clientmessageid": message.client_message_id.clone().unwrap_or_else(|| message.id.clone()),
        "callId": "", "state": 0, "version": iso_now(), "amsreferences": [], "properties": Value::Object(properties)
    });
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let mut line = serde_json::json!({"type": "edit", "chat": chat_id, "messageId": message.id, "text": text,
            "messageType":kind, "content": content, "links":body["properties"]["links"]});
        if std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_ENVELOPE").is_some() { line["body"] = body.clone(); }
        write_synthetic_outbound(&path, &line);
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

mod message_actions;
pub use message_actions::*;

mod parse;
pub use parse::*;
pub mod pins;
pub mod importance;
pub mod gif;
pub mod schedule;
pub mod status;
pub mod realtime;
pub mod search;
pub mod saved;
pub mod reminders;
pub mod translate;
pub mod group;
pub mod forward;
pub mod preview;
mod reactions;
pub use reactions::*;
mod auth;
pub use auth::*;
mod media;
pub use media::*;
mod upload;
pub use upload::*;
mod shared;
pub use shared::*;
mod directory;
pub use directory::*;
mod new_chat;
pub use new_chat::*;
pub mod channels;
pub use channels::*;
mod contacts;
pub use contacts::*;
pub mod profile;
pub mod file_preview;
mod time;
pub use time::*;
pub mod links;
pub mod custom_emoji;
pub mod work_location;
pub mod invitations;
pub mod chat_tabs;
pub mod meetings;
pub mod chat_delete;
