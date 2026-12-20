use std::path::Path;

use serde_json::{Value, json};

use super::{arrival_ms, deleted, esc, group::same_person, now_ms, props_json, write_synthetic_outbound};
use crate::domain::{Importance, Session};
use crate::lanes::{control_request, messaging_base};

impl Importance {
    pub fn parse(value: &Value) -> Self {
        match (value.as_str(), value.as_u64()) {
            (Some("high"), _) | (_, Some(2)) => Self::Important,
            (Some("urgent"), _) | (_, Some(3)) => Self::Urgent,
            _ => Self::Standard,
        }
    }
}

pub(super) fn timestamp(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| arrival_ms(value.as_str()?.split(';').next()?))
}

pub(super) fn latest(chat: &Value) -> Importance {
    let last = &chat["lastMessage"]["properties"];
    if deleted(last) { Importance::Standard } else { Importance::parse(&last["importance"]) }
}

pub(super) fn unread_mark(chat: &Value) -> Importance {
    let read = ["consumptionHorizon", "userConsumptionHorizon"].into_iter()
        .filter_map(|key| timestamp(&chat[key]).or_else(|| timestamp(&chat[key]["originalArrivalTime"]))).min();
    let recent = |key: &str| timestamp(&chat[key]).is_some_and(|t| t > read.unwrap_or_default());
    if recent("lastUrgentMessageTime") { Importance::Urgent }
    else if recent("lastImportantMessageTime") { Importance::Important }
    else { Importance::Standard }
}

pub fn acknowledged(props: &Value, account: &str) -> bool {
    props_json(&props["emotions"]).as_ref().and_then(Value::as_array).is_some_and(|items| {
        items.iter().filter(|e| e["key"] == "acks").any(|e| e["users"].as_array().is_some_and(|users| {
            users.iter().any(|user| user["id"].as_str().or_else(|| user["mri"].as_str()).is_some_and(|id| same_person(id, account)))
        }))
    })
}

pub fn acknowledge(session: &Session, chat: &str, id: &str, dir: Option<&Path>) -> Result<(), String> {
    let error = "Could not acknowledge this urgent message.";
    if session.messaging_token.is_empty() || chat.is_empty() || id.parse::<u64>().is_err() { return Err(error.into()); }
    let url = format!("{}/v1/users/ME/conversations/{}/messages/{id}/properties?name=emotions",
        messaging_base(session)?, esc(chat));
    let body = json!({"emotions":{"key":"acks","value":now_ms()}});
    let (status, _) = control_request(&url, &session.messaging_token, "PUT", Some(&body), dir, "urgent_ack", chat)
        .map_err(|_| error)?;
    if (200..300).contains(&status) { Ok(()) } else { Err(error.into()) }
}

pub fn record_reminder(path: &std::ffi::OsStr, chat: &str, id: &str, at: u64) {
    write_synthetic_outbound(path, &json!({"type":"urgent_notification", "chat":chat, "messageId":id, "at":at}));
}
