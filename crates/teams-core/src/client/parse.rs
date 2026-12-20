#[allow(unused_imports)]
use super::*;

pub(super) fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

pub(super) fn parse_person(v: &Value) -> Person {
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

pub(super) fn props_json(v: &Value) -> Option<Value> {
    match v {
        Value::String(text) => serde_json::from_str(text).ok(),
        Value::Array(_) | Value::Object(_) => Some(v.clone()),
        _ => None,
    }
}

pub(super) fn parse_mentions(props: &Value) -> Vec<Mention> {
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

pub(super) fn parse_reply(props: &Value) -> Option<ReplyRef> {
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

pub(crate) fn parse_attachments(props: &Value) -> Vec<Attachment> {
    let Some(list) = props.get("files").and_then(props_json).and_then(|v| v.as_array().cloned()) else {
        return Vec::new();
    };
    let mut out: Vec<Attachment> = Vec::new();
    for entry in &list {
        let url = s(&entry["fileInfo"], "shareUrl").filter(|url| url.starts_with("https://"))
            .or_else(|| s(&entry["fileInfo"], "fileUrl").filter(|url| url.starts_with("https://")))
            .or_else(|| s(entry, "objectUrl").filter(|url| url.starts_with("https://")))
            .or_else(|| s(entry, "webUrl"))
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

pub(super) fn format_size(bytes: f64) -> String {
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
