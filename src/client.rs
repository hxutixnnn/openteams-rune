//! Teams read client boundary. All wire parsing lives here; views only see
//! domain types. Endpoints, headers, and field names mirror the original
//! Swift client measured in its TeamsCore models and services. Live field
//! behaviour is unverified until a real sign-in pass on this Mac.

use std::collections::HashSet;

use serde_json::Value;

use crate::domain::{Chat, Folder, Message, Person, Reaction, Session};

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

fn parse_reactions(props: &Value) -> Vec<Reaction> {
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
        let (preview, ts) = match v.get("lastMessage") {
            Some(lm) if lm.get("id").and_then(|i| i.as_str()).is_some_and(|i| !i.is_empty()) => (
                lm.get("content")
                    .and_then(|c| c.as_str())
                    .map(|c| crate::html::one_line(&crate::html::plain_text(c)))
                    .unwrap_or_default(),
                s(lm, "originalArrivalTime").unwrap_or_default(),
            ),
            _ => (String::new(), String::new()),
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
    Ok(out)
}
