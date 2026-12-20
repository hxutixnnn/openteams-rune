use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use serde_json::{Value, json};

use super::{deleted, esc, new_chat::synthetic_response, props_json, s, search::Hit};
use crate::domain::Session;
use crate::lanes::messaging_base;

pub const STREAM: &str = "48:saved";
const READ_ERROR: &str = "Could not load saved messages.";

#[derive(Clone)]
pub struct Entry {
    pub hit: Hit,
    pub root: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15))).max_redirects(0).build())
}

fn headers<'a>() -> BTreeMap<&'static str, &'a str> {
    BTreeMap::from([("X-MS-Migration", "True"), ("X-Ms-Test-User", "False")])
}

pub fn set(session: &Session, entry: &Entry, save: bool, dir: Option<&Path>) -> Result<(), String> {
    let error = if save { "Could not save this message." } else { "Could not unsave this message." };
    let mid = entry.hit.id.parse::<u64>().map_err(|_| error)?;
    let url = format!("{}/v1/users/ME/conversations/{}/rcmetadata/{}",
        messaging_base(session)?, esc(&entry.hit.chat), esc(&entry.root));
    let body = json!({"s":u8::from(save), "mid":mid});
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| error)?;
    let correlation = format!("{}.0", STANDARD_NO_PAD.encode(random));
    let mut headers = headers();
    headers.insert("content-type", "application/json");
    headers.insert("ms-cv", &correlation);
    let status = if let Some(dir) = dir {
        synthetic_response(dir, "saved-write.json", json!({"type":"saved_write", "method":"PUT",
            "url":url, "headers":headers, "body":body})).map_err(|_| error)?["status"].as_u64()
    } else {
        if session.messaging_token.is_empty() { return Err(error.into()); }
        let mut request = agent().put(&url).header("Authorization", format!("Bearer {}", session.messaging_token));
        for (key, value) in headers { request = request.header(key, value); }
        Some(request.send_json(body).map_err(|_| error)?.status().as_u16() as u64)
    };
    if status == Some(200) { Ok(()) } else { Err(error.into()) }
}

fn number(data: &Value) -> Option<u64> {
    data.as_u64().or_else(|| data.as_str()?.parse().ok())
}

fn entries(mut messages: Vec<Value>) -> Vec<Entry> {
    messages.sort_by_key(|row| std::cmp::Reverse(number(&row["version"]).or_else(|| number(&row["id"]))));
    let mut seen = HashSet::new();
    let mut stream_ids = HashSet::new();
    messages.iter().filter_map(|row| {
        if let Some(id) = number(&row["id"]) && !stream_ids.insert(id) { return None; }
        let props = props_json(&row["properties"])?;
        let activity = props_json(&props["activity"])?;
        let chat = s(&activity, "sourceThreadId").filter(|id| !id.is_empty())?;
        let id = number(&activity["sourceMessageId"])?.to_string();
        if !seen.insert((chat.clone(), id.clone())) || deleted(&props) || row["isDeleted"] == true
            || activity["deleteActivityTimestamp"].as_str().is_some_and(|v| !v.is_empty() && v != "0")
            || number(&activity["deleteActivityTimestamp"]).is_some_and(|v| v > 0) {
            return None;
        }
        let root = number(&activity["sourceReplyChainId"]).map_or_else(|| id.clone(), |v| v.to_string());
        let sender = s(&activity, "sourceUserImDisplayName").filter(|v| !v.is_empty())
            .or_else(|| s(&activity, "sourceUserId")).unwrap_or_else(|| "Unknown".into());
        let title = s(&activity, "sourceThreadTopic").filter(|v| !v.is_empty()).unwrap_or_else(|| chat.clone());
        let preview = s(&activity, "messagePreview").filter(|v| !v.is_empty())
            .unwrap_or_else(|| "Preview unavailable".into());
        Some(Entry { hit: Hit { chat, id, sender, title, preview }, root })
    }).collect()
}

pub fn list(session: &Session, dir: Option<&Path>) -> Result<Vec<Entry>, String> {
    let base = messaging_base(session)?;
    let client = agent();
    let mut messages = Vec::new();
    let mut tokens = HashSet::new();
    let mut next = String::new();
    let mut headers = headers();
    headers.insert("x-ms-request-priority", "10");
    loop {
        let url = format!("{base}/v1/users/ME/conversations/{}/messages?view=msnp24Equivalent|supportsMessageProperties&pageSize=200{next}&startTime=1", esc(STREAM));
        let mut page = if let Some(dir) = dir {
            let file = format!("saved-{}.json", tokens.len());
            synthetic_response(dir, &file, json!({"type":"saved_list","method":"GET","url":url,"headers":headers}))
                .map_err(|_| READ_ERROR)?
        } else {
            if session.messaging_token.is_empty() { return Err(READ_ERROR.into()); }
            let mut request = client.get(&url).header("Authorization", format!("Bearer {}", session.messaging_token));
            for (&key, &value) in &headers { request = request.header(key, value); }
            request.call().map_err(|_| READ_ERROR)?.body_mut().with_config().limit(8_000_000)
                .read_json::<Value>().map_err(|_| READ_ERROR)?
        };
        messages.append(page["messages"].as_array_mut().ok_or(READ_ERROR)?);
        let meta = &page["_metadata"];
        if meta["backwardLink"].as_str().is_none_or(str::is_empty) { break; }
        let token = meta["syncState"].as_str().and_then(|v| v.split_once("syncState="))
            .and_then(|(_, suffix)| suffix.split('&').next()).filter(|v| !v.is_empty()).ok_or(READ_ERROR)?;
        if !tokens.insert(token.to_owned()) || tokens.len() > 100 { return Err(READ_ERROR.into()); }
        next = format!("&syncState={}", esc(token));
    }
    Ok(entries(messages))
}
