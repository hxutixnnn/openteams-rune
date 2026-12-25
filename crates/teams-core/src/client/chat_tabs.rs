use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{esc, write_synthetic_outbound};
use crate::domain::Session;

const BASE: &str = "https://graph.microsoft.com/v1.0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTab {
    pub id: String,
    pub display_name: String,
    pub web_url: String,
    pub app_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatApp {
    pub id: String,
    pub display_name: String,
}

fn valid_chat_id(chat_id: &str) -> bool {
    chat_id.starts_with("19:") && chat_id.len() <= 256 && !chat_id.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn valid_app_id(app_id: &str) -> bool {
    !app_id.is_empty()
        && app_id.len() <= 128
        && app_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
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

fn graph_request(session: &Session, method: &str, url: &str, body: Option<&Value>, synthetic: Option<&Path>, file: &str) -> Result<(u64, Value), String> {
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
        "GET" => agent.get(url).header("Authorization", &auth).header("Accept", "application/json").call(),
        "POST" => agent.post(url).header("Authorization", &auth).header("Content-Type", "application/json")
            .header("Accept", "application/json").send_json(body.cloned().unwrap_or(Value::Null)),
        _ => return Err("Invalid method".to_string()),
    }
    .map_err(|error| match error {
        ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
        other => other.to_string(),
    })?;
    let status = u64::from(response.status().as_u16());
    let text = response.body_mut().with_config().limit(2_000_000).read_to_string().map_err(|e| e.to_string())?;
    let value = if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).map_err(|_| "Invalid Graph response".to_string())? };
    Ok((status, value))
}

fn parse_tab(value: &Value) -> Option<ChatTab> {
    let id = value["id"].as_str().filter(|id| !id.is_empty())?;
    let display_name = value["displayName"].as_str().map(str::trim).filter(|name| !name.is_empty())?;
    let web_url = value["webUrl"].as_str().unwrap_or("").to_string();
    let app_name = value["teamsApp"]["displayName"].as_str().unwrap_or("").to_string();
    Some(ChatTab { id: id.to_string(), display_name: display_name.to_string(), web_url, app_name })
}

pub fn list_tabs(session: &Session, chat_id: &str, synthetic: Option<&Path>) -> Result<Vec<ChatTab>, String> {
    if !valid_chat_id(chat_id) {
        return Err("Select a chat first.".to_string());
    }
    let url = format!("{BASE}/chats/{}/tabs?$expand=teamsApp", esc(chat_id));
    let (status, body) = graph_request(session, "GET", &url, None, synthetic, "graph-chat-tabs.json")?;
    if !(200..300).contains(&status) {
        return Err(format!("Teams HTTP {status}"));
    }
    let items = body["value"].as_array().ok_or("Invalid chat tabs response")?;
    Ok(items.iter().filter_map(parse_tab).take(100).collect())
}

pub fn installed_apps(session: &Session, chat_id: &str, synthetic: Option<&Path>) -> Result<Vec<ChatApp>, String> {
    if !valid_chat_id(chat_id) {
        return Err("Select a chat first.".to_string());
    }
    let url = format!("{BASE}/chats/{}/installedApps?$expand=teamsAppDefinition", esc(chat_id));
    let (status, body) = graph_request(session, "GET", &url, None, synthetic, "graph-chat-installed-apps.json")?;
    if !(200..300).contains(&status) {
        return Err(format!("Teams HTTP {status}"));
    }
    let items = body["value"].as_array().ok_or("Invalid installed apps response")?;
    let mut out: Vec<ChatApp> = Vec::new();
    for item in items {
        let definition = &item["teamsAppDefinition"];
        let Some(id) = definition["teamsAppId"].as_str().filter(|id| valid_app_id(id)) else { continue };
        let display_name = definition["displayName"].as_str().map(str::trim).filter(|name| !name.is_empty()).unwrap_or(id);
        if out.iter().any(|app| app.id == id) {
            continue;
        }
        out.push(ChatApp { id: id.to_string(), display_name: display_name.to_string() });
        if out.len() >= 100 {
            break;
        }
    }
    Ok(out)
}

pub fn add_tab(session: &Session, chat_id: &str, app_id: &str, synthetic: Option<&Path>) -> Result<ChatTab, String> {
    if !valid_chat_id(chat_id) {
        return Err("Select a chat first.".to_string());
    }
    if !valid_app_id(app_id) {
        return Err("Choose an installed app.".to_string());
    }
    let url = format!("{BASE}/chats/{}/tabs", esc(chat_id));
    let body = json!({
        "teamsApp@odata.bind": format!("{BASE}/appCatalogs/teamsApps/{app_id}"),
    });
    let (status, value) = graph_request(session, "POST", &url, Some(&body), synthetic, "graph-chat-tab-add.json")?;
    if status != 201 {
        return Err(format!("Teams HTTP {status}"));
    }
    parse_tab(&value).ok_or_else(|| "Invalid tab response".to_string())
}
