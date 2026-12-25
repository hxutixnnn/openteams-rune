use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::{esc, write_synthetic_outbound};
use crate::domain::Session;

const BASE: &str = "https://graph.microsoft.com/v1.0";

fn record(url: &str, token: &str) {
    if let Some(path) = std::env::var_os("OPENTEAMS_RUNE_SYNTHETIC_OUTBOUND") {
        let line = json!({
            "type": "graph",
            "method": "DELETE",
            "url": url,
            "authorization": format!("Bearer {token}"),
        });
        write_synthetic_outbound(&path, &line);
    }
}

fn synthetic_delay() {
    if let Some(ms) = std::env::var("OPENTEAMS_RUNE_SYNTHETIC_GRAPH_DELAY_MS").ok().and_then(|value| value.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn fixture(dir: &Path, name: &str) -> Result<Value, String> {
    let body = std::fs::read(dir.join(name)).map_err(|_| format!("Missing {name}"))?;
    serde_json::from_slice(&body).map_err(|_| format!("Invalid {name}"))
}

pub fn delete_chat(session: &Session, chat_id: &str, synthetic: Option<&Path>) -> Result<(), String> {
    if session.graph_token.is_empty() {
        return Err("no graph token".to_string());
    }
    if chat_id.is_empty() || chat_id.len() > 512 || chat_id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Select a chat first.".to_string());
    }
    let url = format!("{BASE}/chats/{}", esc(chat_id));
    if let Some(dir) = synthetic {
        record(&url, &session.graph_token);
        synthetic_delay();
        let page = fixture(dir, "graph-delete-chat.json")?;
        let status = page["status"].as_u64().unwrap_or(204);
        if !(200..300).contains(&status) {
            return Err(format!("Teams HTTP {status}"));
        }
        return Ok(());
    }
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build());
    let response = agent.delete(&url)
        .header("Authorization", format!("Bearer {}", session.graph_token))
        .header("Accept", "application/json")
        .call()
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("Teams HTTP {code}"),
            other => other.to_string(),
        })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Teams HTTP {status}"));
    }
    Ok(())
}
