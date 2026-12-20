use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{arrival_ms, deleted, esc, group::same_person, message_envelope, new_client_message_id, now_ms,
    prepare_message, props_json, status::{parse_input, timestamp}, synthetic_response, time::local_day};
use crate::{domain::Session, html::plain_text, lanes::messaging_base, outbox::OutboxRecord};

const READ: &str = "Could not load scheduled messages.";
const WRITE: &str = "Teams did not confirm this change.";

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Draft {
    pub id: Option<String>,
    pub chat: String,
    pub at: i64,
    pub failed: bool,
    message: Value,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Action { Save, Delete, SendNow }

pub enum Outcome { Saved(Draft), Deleted, Sent, CancelledButNotSent }

pub fn send_time(input: &str) -> Result<i64, &'static str> {
    let at = parse_input(input).ok_or("Use a valid local date and time (YYYY-MM-DD HH:MM).")?;
    let now = now_ms();
    if at <= now { return Err("Choose a future time."); }
    if local_day(at as u64) > local_day(now as u64) + 120 { return Err("Choose a date within 120 days."); }
    Ok(at)
}

impl Draft {
    pub fn new(session: &Session, record: &OutboxRecord, at: i64) -> Result<Self, String> {
        let message = prepare_message(session, &record.chat_id, &record.text, record.reply.as_ref(), &record.mentions,
            &record.client_id, &record.uploads, record.formatted.as_deref(), record.preview.as_ref(), record.importance)?;
        Ok(Self { id: None, chat: record.chat_id.clone(), at, message, failed: false })
    }

    fn read(session: &Session, mut message: Value) -> Option<Self> {
        let chat = message["innerThreadId"].as_str()?.to_owned();
        let id = message["id"].as_str()?.to_owned();
        let sender = message["fromUserId"].as_str().or_else(|| message["from"].as_str()?.rsplit('/').next())
            .or_else(|| message["from"]["mri"].as_str())?;
        let props = props_json(&message["properties"]).unwrap_or_else(|| json!({}));
        if chat.is_empty() || chat.contains(";messageid=") || !valid_id(&id) || !same_person(sender, &session.account_id)
            || message["isDeleted"] == true || deleted(&props) || !props.is_object() || !message["messagetype"].is_string()
            || message["draftType"].as_str().is_some_and(|t| t != "ScheduledDraft")
            || !(message["draftType"] == "ScheduledDraft" || message["threadtype"] == "streamofdrafts"
                || message["conversationid"] == "drafts"
                || message["conversationLink"].as_str().is_some_and(|link| link.ends_with("/drafts"))) {
            return None;
        }
        let send = &message["draftDetails"]["sendAt"];
        let at = send.as_i64().or_else(|| i64::try_from(arrival_ms(send.as_str()?)?).ok())?;
        if !(1..253402300800000).contains(&at) || message["content"].as_str()?.is_empty() { return None; }
        let failed = props.get("deliveryState").is_some_and(|v| !v.is_null() && v != "" && v != 0);
        message["properties"] = props;
        Some(Self { id: Some(id), chat, at, message, failed })
    }

    pub fn client_id(&self) -> &str { self.message["clientmessageid"].as_str().unwrap_or_default() }

    pub fn content(&self) -> &str { self.message["content"].as_str().unwrap_or_default() }

    pub fn html(&self) -> bool { self.message["messagetype"] == "RichText/Html" }

    pub fn text(&self) -> String {
        if !self.html() { return self.content().to_owned(); }
        let text = plain_text(self.content());
        if text.is_empty() { "Media message".into() } else { text }
    }

    pub fn editable(&self) -> bool {
        let body = self.content().to_lowercase();
        let props = &self.message["properties"];
        (self.html() || self.message["messagetype"] == "Text")
            && !["<img", "<readonly", "schema.skype.com/", "<at "].iter().any(|tag| body.contains(tag))
            && ["mentions", "files", "qtdMsgs"].iter().all(|k| props_json(&props[*k]).is_none_or(|v| v == json!([])))
    }

    pub fn edit(&mut self, content: &str) {
        self.message["content"] = json!(content);
        self.message["properties"]["links"] = json!("[]");
    }

    pub fn unscheduled(&self, session: &Session) -> Self {
        Self { id: None, message: self.send_body(session), failed: false, ..self.clone() }
    }

    fn send_body(&self, session: &Session) -> Value {
        let mut props = self.message["properties"].clone();
        if let Some(map) = props.as_object_mut() {
            for key in ["draftId", "sendAt", "deliveryState", "edittime", "deletetime"] { map.remove(key); }
        }
        let mut message = message_envelope(session, &self.chat, &new_client_message_id(), self.content(),
            self.message["messagetype"].as_str().unwrap_or("Text"), &[], props);
        if self.message["amsreferences"].is_array() { message["amsreferences"] = self.message["amsreferences"].clone(); }
        message
    }

    fn body(&self) -> Value {
        let mut message = self.message.clone();
        let chat = &self.chat;
        message["draftDetails"] = json!({"sendAt":timestamp(self.at)});
        message["innerThreadId"] = json!(chat);
        message["threadtype"] = json!("streamofdrafts");
        message["properties"]["draftId"] = json!(self.id.as_deref().unwrap_or(self.client_id()));
        if let Some(id) = &self.id {
            message["id"] = json!(id);
            message["conversationid"] = json!("drafts");
            message["conversationLink"] = json!("v1/users/ME/drafts");
            message["properties"]["edittime"] = json!(now_ms());
            if let Some(map) = message["properties"].as_object_mut() { map.remove("deliveryState"); }
        }
        json!({"draftType":"ScheduledDraft","innerThreadId":chat,"draftDetails":{"sendAt":self.at.to_string()},"message":message})
    }

    pub fn apply(mut self, session: &Session, action: Action, dir: Option<&Path>) -> Result<Outcome, String> {
        if self.chat.is_empty() || self.id.as_deref().is_some_and(|id| !valid_id(id)) { return Err(WRITE.into()); }
        let base = format!("{}/v1/users/ME", messaging_base(session)?);
        let path = format!("{base}/drafts");
        let url = self.id.as_ref().map(|id| format!("{path}/{id}"));
        if action == Action::Save {
            if self.at <= now_ms() { return Err("Choose a future time.".into()); }
            let body = self.body();
            if let Some(url) = url {
                request(session, "PUT", &url, Some(&body), dir, "schedule-update")?;
            } else {
                let (_, id) = request(session, "POST", &path, Some(&body), dir, "schedule-create")?;
                self.id = Some(id.ok_or(WRITE)?);
            }
            self.failed = false;
            return Ok(Outcome::Saved(self));
        }
        if action == Action::SendNow && self.at <= now_ms() && !self.failed {
            return Err("Delivery may already be in progress. Refresh the chat.".into());
        }
        request(session, "DELETE", &url.ok_or(WRITE)?, None, dir, "schedule-delete")?;
        if action == Action::Delete { return Ok(Outcome::Deleted); }
        let url = format!("{base}/conversations/{}/messages", esc(&self.chat));
        match request(session, "POST", &url, Some(&self.send_body(session)), dir, "schedule-send") {
            Ok((_, Some(_))) => Ok(Outcome::Sent),
            _ => Ok(Outcome::CancelledButNotSent),
        }
    }
}

fn valid_id(id: &str) -> bool { !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) }

fn request(session: &Session, method: &str, url: &str, body: Option<&Value>, dir: Option<&Path>, op: &str)
    -> Result<(Value, Option<String>), String> {
    let headers = [("X-MS-Migration", "True"), ("X-Ms-Test-User", "False"), ("x-ms-request-priority", "10")];
    let (result, location) = if let Some(dir) = dir {
        let mut headers = headers.into_iter().collect::<std::collections::BTreeMap<_, _>>();
        if body.is_some() { headers.insert("content-type", "application/json"); }
        let reply = synthetic_response(dir, &format!("{op}.json"), json!({
            "type":op, "method":method, "url":url, "headers":headers, "body":body
        })).map_err(|_| WRITE)?;
        if !matches!(reply["status"].as_u64(), Some(200..=299)) { return Err(WRITE.into()); }
        (reply["body"].clone(), reply["location"].as_str().unwrap_or_default().to_owned())
    } else {
        if session.messaging_token.is_empty() { return Err(WRITE.into()); }
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15))).max_redirects(0).build());
        fn auth<T>(mut req: ureq::RequestBuilder<T>, session: &Session, headers: [(&str, &str); 3]) -> ureq::RequestBuilder<T> {
            for (key, value) in headers { req = req.header(key, value); }
            req.header("Authorization", format!("Bearer {}", session.messaging_token))
        }
        let mut response = match (method, body) {
            ("POST", Some(value)) => auth(agent.post(url), session, headers).send_json(value),
            ("PUT", Some(value)) => auth(agent.put(url), session, headers).send_json(value),
            ("DELETE", None) => auth(agent.delete(url), session, headers).call(),
            ("GET", None) => auth(agent.get(url), session, headers).call(),
            _ => return Err(WRITE.into()),
        }.map_err(|_| WRITE)?;
        if !response.status().is_success() { return Err(WRITE.into()); }
        let location = response.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let result = if method == "GET" {
            response.body_mut().with_config().limit(8_000_000).read_json::<Value>().map_err(|_| READ)?
        } else { Value::Null };
        (result, location)
    };
    let id = location.rsplit('/').next().filter(|id| valid_id(id)).map(str::to_owned);
    Ok((result, id))
}

pub fn list(session: &Session, dir: Option<&Path>) -> Result<Vec<Draft>, String> {
    let base = messaging_base(session)?;
    let mut seen = HashSet::new();
    let mut tokens = HashSet::new();
    let mut next = String::new();
    let mut items = Vec::new();
    for page in 0..100 {
        let url = format!("{base}/v1/users/ME/drafts?view=msnp24Equivalent|supportsMessageProperties&pageSize=200{next}&startTime=1");
        let (mut data, _) = request(session, "GET", &url, None, dir, &format!("schedule-list-{page}")).map_err(|_| READ)?;
        for message in data["messages"].as_array_mut().ok_or(READ)?.drain(..) {
            if let Some(id) = message["id"].as_str() && seen.insert(id.to_owned())
                && let Some(item) = Draft::read(session, message) { items.push(item); }
        }
        let meta = &data["_metadata"];
        if meta["backwardLink"].as_str().is_none_or(str::is_empty) { return Ok(items); }
        let token = meta["syncState"].as_str().and_then(|v| v.split_once("syncState="))
            .and_then(|(_, suffix)| suffix.split('&').next()).filter(|v| !v.is_empty()).ok_or(READ)?;
        if !tokens.insert(token.to_owned()) { return Err(READ.into()); }
        next = format!("&syncState={}", esc(token));
    }
    Err(READ.into())
}
