use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{esc, write_synthetic_outbound};
use crate::domain::Session;

const BASE: &str = "https://graph.microsoft.com/beta/teamwork/messaging/customEmojis";
const CHATS: &str = "https://graph.microsoft.com/beta/chats/";
pub const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomEmoji {
    pub id: String,
    pub display_name: String,
    pub content_type: String,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn mime_for(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

fn valid_image(content_type: &str, bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= MAX_BYTES
        && mime_for(bytes).is_some_and(|actual| actual == content_type)
}

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn record(method: &str, url: &str, body: Option<&Value>, token: &str) {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let mut line = json!({
            "type": "graph",
            "method": method,
            "url": url,
            "authorization": format!("Bearer {token}"),
        });
        if let Some(body) = body {
            line["body"] = body.clone();
        }
        write_synthetic_outbound(&path, &line);
    }
}

fn fixture(dir: &Path, name: &str) -> Result<Value, String> {
    let body = std::fs::read(dir.join(name)).map_err(|_| format!("Missing {name}"))?;
    serde_json::from_slice(&body).map_err(|_| format!("Invalid {name}"))
}

fn status_ok(status: u64) -> bool {
    (200..300).contains(&status)
}

fn graph_json(session: &Session, method: &str, url: &str, body: Option<&Value>, synthetic: Option<&Path>, file: &str) -> Result<(u64, Value), String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        record(method, url, body, &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, file)?;
        let status = page["status"].as_u64().unwrap_or(200);
        return Ok((status, page["body"].clone()));
    }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
    let auth = format!("Bearer {}", session.graph_token);
    let mut response = match method {
        "POST" => agent.post(url).header("Authorization", &auth).header("Content-Type", "application/json")
            .header("Accept", "application/json").send_json(body.cloned().unwrap_or(Value::Null)),
        _ => return Err("Invalid method".to_string()),
    }
    .map_err(|error| match error {
        ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
        other => other.to_string(),
    })?;
    let status = response.status().as_u16() as u64;
    let text = response.body_mut().with_config().limit(2_000_000).read_to_string().map_err(|e| e.to_string())?;
    let value = if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).map_err(|_| "Invalid Graph response".to_string())? };
    Ok((status, value))
}

fn parse_emoji(value: &Value) -> Option<CustomEmoji> {
    let id = value["id"].as_str().filter(|id| !id.is_empty())?;
    let display_name = value["displayName"].as_str().filter(|name| valid_name(name))?;
    let content_type = value["contentType"].as_str().filter(|kind| matches!(*kind, "image/png" | "image/gif"))?;
    Some(CustomEmoji { id: id.to_string(), display_name: display_name.to_string(), content_type: content_type.to_string() })
}

pub fn list(session: &Session, synthetic: Option<&Path>) -> Result<Vec<CustomEmoji>, String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if let Some(dir) = synthetic {
        let first = dir.join("graph-custom-emojis.json");
        if !first.exists() {
            return Ok(Vec::new());
        }
    }
    let mut url = BASE.to_string();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for page in 0..10 {
        let file = if page == 0 { "graph-custom-emojis.json".to_string() } else { format!("graph-custom-emojis-{page}.json") };
        let (status, body) = if let Some(dir) = synthetic {
            record("GET", &url, None, &session.graph_token);
            synthetic_delay();
            let data = fixture(dir, &file)?;
            (data["status"].as_u64().unwrap_or(200), data["body"].clone())
        } else {
            let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
            let mut response = agent.get(&url)
                .header("Authorization", format!("Bearer {}", session.graph_token))
                .header("Accept", "application/json")
                .call()
                .map_err(|error| match error {
                    ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
                    other => other.to_string(),
                })?;
            let status = response.status().as_u16() as u64;
            let body = response.body_mut().with_config().limit(4_000_000).read_json::<Value>()
                .map_err(|_| "Invalid Graph response".to_string())?;
            (status, body)
        };
        if !status_ok(status) {
            return Err(format!("Teams HTTP {status}"));
        }
        let items = body["value"].as_array().ok_or("Invalid custom emoji response")?;
        for item in items {
            if let Some(emoji) = parse_emoji(item)
                && !out.iter().any(|existing: &CustomEmoji| existing.id == emoji.id)
            {
                out.push(emoji);
            }
        }
        let Some(next) = body["@odata.nextLink"].as_str().filter(|link| !link.is_empty()) else {
            return Ok(out);
        };
        if !next.starts_with(BASE) || !seen.insert(next.to_string()) {
            return Err("Invalid custom emoji page link".to_string());
        }
        url = next.to_string();
    }
    Err("Too many custom emoji pages".to_string())
}

pub fn create(session: &Session, name: &str, bytes: &[u8], content_type: &str, synthetic: Option<&Path>) -> Result<CustomEmoji, String> {
    if !valid_name(name) {
        return Err("Use letters, numbers, dots, dashes or underscores for the emoji name.".into());
    }
    if !valid_image(content_type, bytes) {
        return Err("Choose a PNG or GIF image up to 1 MB.".into());
    }
    let body = json!({
        "displayName": name,
        "contentBytes": base64::engine::general_purpose::STANDARD.encode(bytes),
        "contentType": content_type,
    });
    let (status, value) = graph_json(session, "POST", BASE, Some(&body), synthetic, "graph-custom-emoji-create.json")?;
    if status != 201 {
        return Err(format!("Teams HTTP {status}"));
    }
    parse_emoji(&value).ok_or_else(|| "Invalid custom emoji response".into())
}

pub fn fetch_value(session: &Session, display_name: &str, synthetic: Option<&Path>) -> Result<Vec<u8>, String> {
    if !valid_name(display_name) || session.graph_token.is_empty() {
        return Err("Missing custom emoji or Graph session".into());
    }
    let url = format!("{BASE}/{}/$value", esc(display_name));
    if let Some(dir) = synthetic {
        record("GET", &url, None, &session.graph_token);
        synthetic_delay();
        let data = fixture(dir, "graph-custom-emoji-value.json")?;
        let status = data["status"].as_u64().unwrap_or(200);
        if !status_ok(status) {
            return Err(format!("Teams HTTP {status}"));
        }
        let content_type = data["contentType"].as_str().ok_or("Missing custom emoji content type")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data["base64"].as_str().unwrap_or_default())
            .map_err(|_| "Invalid custom emoji bytes".to_string())?;
        return valid_image(content_type, &bytes).then_some(bytes).ok_or_else(|| "Invalid custom emoji image".into());
    }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
    let mut response = agent.get(&url)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Accept", "image/png, image/gif")
        .call()
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16() as u64;
    if !status_ok(status) {
        return Err(format!("Teams HTTP {status}"));
    }
    let content_type = response.headers().get("content-type").and_then(|v| v.to_str().ok())
        .and_then(|value| value.split(';').next()).unwrap_or("").trim().to_ascii_lowercase();
    let bytes = response.body_mut().with_config().limit(MAX_BYTES as u64).read_to_vec().map_err(|_| "Custom emoji too large".to_string())?;
    valid_image(&content_type, &bytes).then_some(bytes).ok_or_else(|| "Invalid custom emoji image".into())
}

pub fn set_reaction(session: &Session, chat_id: &str, message_id: &str, emoji: &CustomEmoji, add: bool, synthetic: Option<&Path>) -> Result<(), String> {
    if chat_id.is_empty() || message_id.is_empty() || !valid_name(&emoji.display_name) {
        return Err("Invalid custom reaction".into());
    }
    let action = if add { "setReaction" } else { "unsetReaction" };
    let url = format!("{CHATS}{}/messages/{}/{action}", esc(chat_id), esc(message_id));
    let body = json!({
        "reactionType": "custom",
        "displayName": emoji.display_name,
        "reactionId": emoji.id,
    });
    let (status, _) = graph_json(session, "POST", &url, Some(&body), synthetic, "graph-custom-reaction.json")?;
    if status_ok(status) { Ok(()) } else { Err(format!("Teams HTTP {status}")) }
}
